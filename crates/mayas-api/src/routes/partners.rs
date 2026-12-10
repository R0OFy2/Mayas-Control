//! Contrato de parceria (CO-09, Lei 13.352/2016): rascunho com os dados
//! da parceira, envio com o texto congelado e hash, assinatura pelo link
//! (ou no app) e controle de vigência, rescisão e renovação.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::goals as goals_repo;
use mayas_db::repo::partners::{self as repo, Contract, Signature};
use mayas_db::repo::{notifications, professionals, tenants, users};
use mayas_domain::access::{Action, Module};
use mayas_domain::partnership::{self as dom, ContractData, State as CState};
use mayas_domain::settings::{Channel, NotificationEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Date, Duration};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::routes::commissions::{SignInput, check_signature, client_meta};
use crate::{ApiError, ApiResult, AppState};

const TOKEN_KIND: &str = "partner_contract";

async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

fn derr(e: dom::ContractError) -> ApiError {
    ApiError::invalid(e.field, e.message)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContractView {
    #[serde(flatten)]
    pub contract: Contract,
    /// draft, sent, scheduled, active, expiring, expired, terminated.
    #[schema(value_type = String)]
    pub state: CState,
}

fn view(c: Contract, today: Date) -> ContractView {
    let end = c.terminated_on.or(c.ends_on);
    ContractView {
        state: dom::state(&c.status, c.starts_on, end, today),
        contract: c,
    }
}

/// Quem vê: equipe com "ver todos" ou a própria parceira.
fn can_see(ctx: &Ctx, pro: Uuid) -> bool {
    ctx.can(Module::Team, Action::ViewAll)
        || ctx.professional_id.map(|p| p.into_uuid()) == Some(pro)
}

async fn load(ctx: &mut Ctx, id: Uuid) -> ApiResult<Contract> {
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !can_see(ctx, c.professional_id) {
        return Err(ApiError::NotFound);
    }
    Ok(c)
}

/// Dados do salão como estão em Dados da empresa.
pub(crate) async fn salon(tx: &mut TenantTx) -> ApiResult<(String, String, String, String)> {
    let c = tenants::company(tx).await?.settings;
    let a = &c.address.0;
    let g = |k: &str| {
        a.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let mut addr = [g("street"), g("number")]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    for extra in [g("complement"), g("district")] {
        if !extra.is_empty() {
            addr.push_str(&format!(", {extra}"));
        }
    }
    let city = g("city");
    let uf = g("state");
    if !city.is_empty() {
        addr.push_str(&format!(
            " – {city}{}",
            if uf.is_empty() {
                String::new()
            } else {
                format!("/{uf}")
            }
        ));
    }
    if !g("cep").is_empty() {
        addr.push_str(&format!(", CEP {}", g("cep")));
    }
    let name = c
        .legal_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(c.name);
    Ok((
        name,
        c.document.unwrap_or_default(),
        addr.trim_matches([',', ' ']).to_owned(),
        city,
    ))
}

async fn with_salon(tx: &mut TenantTx, mut d: ContractData) -> ApiResult<ContractData> {
    let (name, doc, addr, city) = salon(tx).await?;
    d.salon_name = name;
    d.salon_document = doc;
    d.salon_address = addr;
    d.city = city;
    Ok(d)
}

/// Rascunho: confere o básico; o resto é conferido no envio.
fn check_draft(d: &ContractData) -> ApiResult<()> {
    if d.starts_on.is_none() {
        return Err(ApiError::invalid(
            "starts_on",
            "Informe o início da parceria.",
        ));
    }
    if !(100..=9_900).contains(&d.salon_share_bp) {
        return Err(ApiError::invalid(
            "salon_share_bp",
            "A cota-parte do salão fica entre 1% e 99%.",
        ));
    }
    if let (Some(s), Some(e)) = (d.starts_on, d.ends_on)
        && e <= s
    {
        return Err(ApiError::invalid(
            "ends_on",
            "O fim precisa ser depois do início.",
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub professional_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/partner-contracts", tag = "team", params(ListQuery),
    responses((status = 200, body = [ContractView])))]
pub async fn list(mut ctx: Ctx, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<ContractView>>> {
    let pro = if ctx.can(Module::Team, Action::ViewAll) {
        q.professional_id
    } else {
        let me = ctx
            .professional_id
            .map(|p| p.into_uuid())
            .ok_or(ApiError::Forbidden)?;
        if q.professional_id.is_some_and(|p| p != me) {
            return Err(ApiError::Forbidden);
        }
        Some(me)
    };
    let today = today(&mut ctx.tx).await?;
    let list = repo::list(&mut ctx.tx, pro, None).await?;
    Ok(Json(list.into_iter().map(|c| view(c, today)).collect()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SuggestQuery {
    pub professional_id: Uuid,
}

/// Dados sugeridos para um contrato novo (cadastro da profissional e da empresa).
#[utoipa::path(get, path = "/api/partner-contracts/suggest", tag = "team", params(SuggestQuery),
    responses((status = 200, body = Object)))]
pub async fn suggest(mut ctx: Ctx, Query(q): Query<SuggestQuery>) -> ApiResult<Json<ContractData>> {
    ctx.require(Module::Team, Action::Edit)?;
    let p = professionals::get(&mut ctx.tx, q.professional_id.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = today(&mut ctx.tx).await?;
    let last = repo::list(&mut ctx.tx, Some(q.professional_id), None)
        .await?
        .into_iter()
        .next();
    let base = last.map(|c| c.data.0).unwrap_or_else(|| ContractData {
        salon_share_bp: 4_000,
        payment_day: 5,
        notice_days: 30,
        activities: p.agenda_group.clone().unwrap_or_default(),
        ..ContractData::default()
    });
    let d = ContractData {
        professional_name: p.display_name.clone(),
        professional_document: p
            .document
            .clone()
            .unwrap_or(base.professional_document.clone()),
        starts_on: Some(today),
        ends_on: Some(today + Duration::days(364)),
        ..base
    };
    Ok(Json(with_salon(&mut ctx.tx, d).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateInput {
    pub professional_id: Uuid,
    #[schema(value_type = Object)]
    pub data: ContractData,
}

#[utoipa::path(post, path = "/api/partner-contracts", tag = "team", request_body = CreateInput,
    responses((status = 201, body = ContractView)))]
pub async fn create(
    mut ctx: Ctx,
    Json(i): Json<CreateInput>,
) -> ApiResult<(StatusCode, Json<ContractView>)> {
    ctx.require(Module::Team, Action::Edit)?;
    professionals::get(&mut ctx.tx, i.professional_id.into())
        .await?
        .ok_or_else(|| ApiError::invalid("professional_id", "Profissional não encontrada."))?;
    check_draft(&i.data)?;
    let id = Uuid::now_v7();
    repo::insert(
        &mut ctx.tx,
        id,
        i.professional_id,
        &i.data,
        None,
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "partner_contract.created",
        "partner_contract",
        Some(id),
        NONE,
        Some(&c),
    )
    .await?;
    let today = today(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(view(c, today))))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateInput {
    #[schema(value_type = Object)]
    pub data: ContractData,
    pub version: i64,
}

#[utoipa::path(put, path = "/api/partner-contracts/{id}", tag = "team", request_body = UpdateInput,
    responses((status = 200, body = ContractView), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<UpdateInput>,
) -> ApiResult<Json<ContractView>> {
    ctx.require(Module::Team, Action::Edit)?;
    let old = load(&mut ctx, id).await?;
    if old.status != "draft" {
        return Err(ApiError::rule(
            "Contrato enviado não muda. Rescinda e faça outro, se precisar.",
        ));
    }
    check_draft(&i.data)?;
    if !repo::update_draft(&mut ctx.tx, id, i.version, &i.data).await? {
        return Err(ApiError::Conflict);
    }
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "partner_contract.updated",
        "partner_contract",
        Some(id),
        Some(&old),
        Some(&c),
    )
    .await?;
    let today = today(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(view(c, today)))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Detail {
    pub contract: ContractView,
    /// Texto: o congelado (enviado) ou a prévia do rascunho.
    pub body: String,
    /// No rascunho, o primeiro dado que falta para enviar.
    pub problem: Option<Problem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Problem {
    pub field: &'static str,
    pub message: String,
}

async fn detail(tx: &mut TenantTx, c: Contract) -> ApiResult<Detail> {
    let today = today(tx).await?;
    let (body, problem) = match &c.body {
        Some(b) => (b.clone(), None),
        None => {
            let d = with_salon(tx, c.data.0.clone()).await?;
            match d.clone().normalized() {
                Ok(n) => (dom::render(&n, c.number, today), None),
                Err(e) => (
                    dom::render(&d, c.number, today),
                    Some(Problem {
                        field: e.field,
                        message: e.message,
                    }),
                ),
            }
        }
    };
    Ok(Detail {
        contract: view(c, today),
        body,
        problem,
    })
}

#[utoipa::path(get, path = "/api/partner-contracts/{id}", tag = "team", responses((status = 200, body = Detail)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Detail>> {
    let c = load(&mut ctx, id).await?;
    Ok(Json(detail(&mut ctx.tx, c).await?))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SendResult {
    pub contract: ContractView,
    pub url: String,
    /// Foi para o WhatsApp da profissional.
    pub queued: bool,
}

async fn new_link(ctx: &mut Ctx, c: &Contract) -> ApiResult<(String, bool)> {
    let token = crate::auth::new_token()?;
    let expires = time::OffsetDateTime::now_utc() + Duration::days(30);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        TOKEN_KIND,
        c.id,
        expires,
    )
    .await?;
    let url = format!(
        "https://{}/contrato/{token}",
        ctx.state.config.public_domain
    );
    let queued = if let Some(phone) = c.professional_phone.as_deref() {
        let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
        let first = c.professional_name.split_whitespace().next().unwrap_or("");
        let body = format!(
            "Oi, {first}! O contrato de parceria nº {} do {salon} está pronto para você ler e assinar: {url}",
            c.number
        );
        agenda_repo::enqueue_message(
            &mut ctx.tx,
            "whatsapp",
            phone,
            None,
            "partner_contract",
            &body,
            Some(("partner_contract", c.id)),
        )
        .await?;
        true
    } else {
        false
    };
    Ok((url, queued))
}

#[utoipa::path(post, path = "/api/partner-contracts/{id}/send", tag = "team",
    responses((status = 200, body = SendResult), (status = 400), (status = 409)))]
pub async fn send(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<SendResult>> {
    ctx.require(Module::Team, Action::Edit)?;
    repo::lock(&mut ctx.tx, id).await?;
    let c = load(&mut ctx, id).await?;
    if c.status != "draft" {
        return Err(ApiError::rule("Este contrato já foi enviado."));
    }
    let d = with_salon(&mut ctx.tx, c.data.0.clone())
        .await?
        .normalized()
        .map_err(derr)?;
    let start = d.starts_on.unwrap_or(c.starts_on);
    for (_, n, s, e) in repo::others_in_force(&mut ctx.tx, c.professional_id, id).await? {
        if dom::overlaps((start, d.ends_on), (s, e)) {
            return Err(ApiError::rule(format!(
                "Já há o contrato nº {n} valendo nesse período. Rescinda ou ajuste as datas."
            )));
        }
    }
    let today = today(&mut ctx.tx).await?;
    let body = dom::render(&d, c.number, today);
    let hash = hex::encode(Sha256::digest(body.as_bytes()));
    if !repo::send(&mut ctx.tx, id, &d, &body, &hash, ctx.user.id.into_uuid()).await? {
        return Err(ApiError::rule("Este contrato já foi enviado."));
    }
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let (url, queued) = new_link(&mut ctx, &c).await?;
    ctx.audit(
        "partner_contract.sent",
        "partner_contract",
        Some(id),
        NONE,
        Some(&serde_json::json!({"hash": hash, "queued": queued})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(SendResult {
        contract: view(c, today),
        url,
        queued,
    }))
}

/// Novo link para quem ainda não assinou (o anterior continua até vencer).
#[utoipa::path(post, path = "/api/partner-contracts/{id}/link", tag = "team",
    responses((status = 200, body = SendResult)))]
pub async fn link(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<SendResult>> {
    ctx.require(Module::Team, Action::Edit)?;
    let c = load(&mut ctx, id).await?;
    if c.status != "sent" {
        return Err(ApiError::rule(
            "Só contrato enviado e ainda não assinado recebe novo link.",
        ));
    }
    let (url, queued) = new_link(&mut ctx, &c).await?;
    ctx.audit(
        "partner_contract.link_sent",
        "partner_contract",
        Some(id),
        NONE,
        Some(&serde_json::json!({"queued": queued})),
    )
    .await?;
    let today = today(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(SendResult {
        contract: view(c, today),
        url,
        queued,
    }))
}

async fn sign_tx(tx: &mut TenantTx, id: Uuid, i: &SignInput, h: &HeaderMap) -> ApiResult<Contract> {
    let (name, svg) = check_signature(i)?;
    repo::lock(tx, id).await?;
    let c = repo::get(tx, id).await?.ok_or(ApiError::NotFound)?;
    match c.status.as_str() {
        "sent" => {}
        "signed" => return Err(ApiError::rule("Este contrato já foi assinado.")),
        _ => return Err(ApiError::NotFound),
    }
    let (ip, agent) = client_meta(h);
    if !repo::sign(
        tx,
        id,
        &Signature {
            name: &name,
            svg: &svg,
            ip: ip.as_deref(),
            agent: agent.as_deref(),
        },
    )
    .await?
    {
        return Err(ApiError::rule("Este contrato já foi assinado."));
    }
    repo::set_partner_flag(tx, c.professional_id, true).await?;
    mayas_db::repo::audit::log(
        tx,
        None,
        "partner_contract.signed",
        "partner_contract",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name, "ip": ip, "hash": c.body_hash})),
    )
    .await?;
    // Avisa quem enviou e a gerência.
    let mut to = goals_repo::managers(tx).await?;
    if let Some(by) = sqlx::query_scalar!("SELECT sent_by FROM partner_contracts WHERE id = $1", id)
        .fetch_one(tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?
    {
        to.push(by);
    }
    to.sort();
    to.dedup();
    for uid in to {
        notifications::push(
            tx,
            uid,
            "partner_contract_signed",
            &format!(
                "{} assinou o contrato de parceria nº {}",
                c.professional_name, c.number
            ),
            "Leve à homologação no sindicato com duas testemunhas.",
            Some(&format!("/equipe?contrato={id}")),
        )
        .await?;
    }
    repo::get(tx, id).await?.ok_or(ApiError::NotFound)
}

/// A própria parceira assina pelo app.
#[utoipa::path(post, path = "/api/partner-contracts/{id}/sign", tag = "team", request_body = SignInput,
    responses((status = 200, body = Detail)))]
pub async fn sign(
    mut ctx: Ctx,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(i): Json<SignInput>,
) -> ApiResult<Json<Detail>> {
    let c = load(&mut ctx, id).await?;
    if ctx.professional_id.map(|p| p.into_uuid()) != Some(c.professional_id) {
        return Err(ApiError::Forbidden);
    }
    let c = sign_tx(&mut ctx.tx, id, &i, &headers).await?;
    let d = detail(&mut ctx.tx, c).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TerminateInput {
    /// Último dia da parceria (respeitado o aviso prévio combinado).
    #[schema(value_type = String, format = Date)]
    #[serde(with = "mayas_db::fmt::date")]
    pub on: Date,
    pub reason: String,
}

#[utoipa::path(post, path = "/api/partner-contracts/{id}/terminate", tag = "team", request_body = TerminateInput,
    responses((status = 200, body = ContractView)))]
pub async fn terminate(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<TerminateInput>,
) -> ApiResult<Json<ContractView>> {
    ctx.require(Module::Team, Action::Delete)?;
    repo::lock(&mut ctx.tx, id).await?;
    let c = load(&mut ctx, id).await?;
    if c.status == "terminated" {
        return Err(ApiError::rule("Este contrato já foi encerrado."));
    }
    let reason = i.reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if reason.chars().count() < 10 || reason.chars().count() > 300 {
        return Err(ApiError::invalid(
            "reason",
            "Explique o motivo (10 a 300 letras).",
        ));
    }
    let today = today(&mut ctx.tx).await?;
    if c.status == "signed" {
        if i.on < c.starts_on.max(today - Duration::days(1)) {
            return Err(ApiError::invalid(
                "on",
                "A data de encerramento não pode ficar no passado.",
            ));
        }
        if c.ends_on.is_some_and(|e| i.on > e) {
            return Err(ApiError::invalid(
                "on",
                "Depois do fim do contrato, ele já acaba sozinho.",
            ));
        }
    }
    if !repo::terminate(&mut ctx.tx, id, i.on, &reason, ctx.user.id.into_uuid()).await? {
        return Err(ApiError::rule("Este contrato já foi encerrado."));
    }
    if c.status == "signed" && i.on <= today {
        repo::set_partner_flag(&mut ctx.tx, c.professional_id, false).await?;
    }
    let n = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let notice = c.data.0.notice_days;
    let short = c.status == "signed" && (i.on - today).whole_days() < i64::from(notice);
    ctx.audit(
        "partner_contract.terminated",
        "partner_contract",
        Some(id),
        Some(&serde_json::json!({"status": c.status})),
        Some(&serde_json::json!({"on": i.on.to_string(), "reason": reason, "short_notice": short})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(view(n, today)))
}

/// Renovação: novo rascunho com os mesmos dados, começando no dia
/// seguinte ao fim do atual.
#[utoipa::path(post, path = "/api/partner-contracts/{id}/renew", tag = "team",
    responses((status = 201, body = ContractView)))]
pub async fn renew(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<(StatusCode, Json<ContractView>)> {
    ctx.require(Module::Team, Action::Edit)?;
    let c = load(&mut ctx, id).await?;
    if c.status != "signed" {
        return Err(ApiError::rule("Renove um contrato assinado."));
    }
    let Some(end) = c.ends_on else {
        return Err(ApiError::rule(
            "Contrato por prazo indeterminado não precisa de renovação.",
        ));
    };
    if c.renewed_by.is_some() {
        return Err(ApiError::rule("Este contrato já tem uma renovação."));
    }
    let len = end - c.starts_on;
    let mut d = c.data.0.clone();
    d.starts_on = Some(end + Duration::days(1));
    d.ends_on = Some(end + Duration::days(1) + len);
    let nid = Uuid::now_v7();
    repo::insert(
        &mut ctx.tx,
        nid,
        c.professional_id,
        &d,
        Some(id),
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    let n = repo::get(&mut ctx.tx, nid)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "partner_contract.renewed",
        "partner_contract",
        Some(nid),
        NONE,
        Some(&serde_json::json!({"from": id})),
    )
    .await?;
    let today = today(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(view(n, today))))
}

// ---- Página pública de assinatura ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicContract {
    pub salon: String,
    pub number: i32,
    pub professional_name: String,
    pub status: String,
    pub body: String,
    pub body_hash: String,
    pub signed_at: Option<String>,
    pub signer_name: Option<String>,
    pub signature: Option<String>,
}

fn public_view(salon: String, c: Contract) -> PublicContract {
    PublicContract {
        salon,
        number: c.number,
        professional_name: c.professional_name,
        status: c.status,
        body: c.body.unwrap_or_default(),
        body_hash: c.body_hash.unwrap_or_default(),
        signed_at: c.signed_at.and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        }),
        signer_name: c.signer_name,
        signature: c.signature_svg,
    }
}

async fn public_tx(state: &AppState, token: &str) -> ApiResult<(TenantTx, Uuid)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, TOKEN_KIND)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((TenantTx::begin(&state.pool, tenant.into()).await?, id))
}

#[utoipa::path(get, path = "/api/public/partner-contract/{token}", tag = "public",
    responses((status = 200, body = PublicContract)))]
pub async fn public_get(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicContract>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let c = repo::get(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    if c.status == "draft" || (c.status == "terminated" && c.signed_at.is_none()) {
        return Err(ApiError::NotFound);
    }
    let salon = agenda_repo::salon_name(&mut tx).await?;
    Ok(Json(public_view(salon, c)))
}

#[utoipa::path(post, path = "/api/public/partner-contract/{token}/sign", tag = "public", request_body = SignInput,
    responses((status = 200, body = PublicContract)))]
pub async fn public_sign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(i): Json<SignInput>,
) -> ApiResult<Json<PublicContract>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let c = sign_tx(&mut tx, id, &i, &headers).await?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(public_view(salon, c)))
}

// ---- Rotina: aviso de vencimento ----

pub async fn warn_expiring(tx: &mut TenantTx) -> ApiResult<usize> {
    let today = today(tx).await?;
    let list = repo::expiring(tx, today + Duration::days(dom::WARN_DAYS)).await?;
    if list.is_empty() {
        return Ok(0);
    }
    let managers = goals_repo::managers(tx).await?;
    for (id, number, name, ends) in &list {
        let days = (*ends - today).whole_days();
        let when = match days {
            d if d < 0 => "venceu".to_owned(),
            0 => "vence hoje".to_owned(),
            1 => "vence amanhã".to_owned(),
            d => format!("vence em {d} dias"),
        };
        for uid in &managers {
            let Some(u) = users::get(tx, (*uid).into()).await? else {
                continue;
            };
            if u.notification_prefs
                .wants(NotificationEvent::ContractExpiring, Channel::Web)
            {
                notifications::push(
                    tx,
                    *uid,
                    NotificationEvent::ContractExpiring.as_str(),
                    &format!("Contrato de parceria de {name} {when}"),
                    &format!(
                        "Contrato nº {number}. Renove para gerar o próximo com os mesmos dados."
                    ),
                    Some(&format!("/equipe?contrato={id}")),
                )
                .await?;
            }
        }
        repo::mark_warned(tx, *id).await?;
    }
    Ok(list.len())
}

pub async fn warn_expiring_all(pool: &mayas_db::PgPool) -> Result<usize, ApiError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += warn_expiring(&mut tx).await?;
        tx.commit().await?;
    }
    Ok(n)
}
