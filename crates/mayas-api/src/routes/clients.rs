//! Clientes (CL-01 a CL-07) e arquivos.

use axum::body::Body;
use axum::extract::Multipart;
use axum::http::{StatusCode, header};
use axum::response::Response;
use mayas_db::repo::clients::{self as repo, Client, ClientFields, ClientFilter};
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::br;
use mayas_domain::clients::{ClientMetrics, ConsentPurpose, client_metrics};
use mayas_domain::people::Email;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::storage::{self, Storage};
use crate::{ApiError, ApiResult};

const GENDERS: [&str; 4] = ["female", "male", "other", "unspecified"];

/// Valida e normaliza o cadastro (telefone em E.164, CPF, e-mail, etiquetas).
pub(crate) fn clean(mut f: ClientFields) -> ApiResult<ClientFields> {
    let name = f.full_name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > 160 {
        return Err(ApiError::invalid("full_name", "Informe o nome do cliente."));
    }
    f.full_name = name;
    let opt = |s: Option<String>| s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    f.nickname = opt(f.nickname);
    f.phone = match opt(f.phone) {
        Some(p) => Some(
            br::normalize_phone(&p)
                .ok_or_else(|| ApiError::invalid("phone", "Celular inválido: use DDD + número."))?,
        ),
        None => None,
    };
    f.phone2 = match opt(f.phone2) {
        Some(p) => Some(
            br::normalize_phone(&p)
                .ok_or_else(|| ApiError::invalid("phone2", "Telefone inválido."))?,
        ),
        None => None,
    };
    f.email = match opt(f.email) {
        Some(e) => Some(
            Email::parse(&e)
                .map_err(|_| ApiError::invalid("email", "E-mail inválido."))?
                .as_str()
                .to_owned(),
        ),
        None => None,
    };
    f.document = match opt(f.document) {
        Some(d) if br::valid_cpf(&d) => Some(br::only_digits(&d)),
        Some(_) => return Err(ApiError::invalid("document", "CPF inválido.")),
        None => None,
    };
    if let Some(g) = &f.gender
        && !GENDERS.contains(&g.as_str())
    {
        return Err(ApiError::invalid("gender", "Gênero inválido."));
    }
    if !(0..=10_000).contains(&f.default_discount_bp) {
        return Err(ApiError::invalid(
            "default_discount_bp",
            "Desconto entre 0% e 100%.",
        ));
    }
    if f.address.is_null() {
        f.address = serde_json::json!({});
    }
    if !f.address.is_object() {
        return Err(ApiError::invalid("address", "Endereço inválido."));
    }
    let mut tags: Vec<String> = f
        .tags
        .iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty() && t.chars().count() <= 40)
        .collect();
    tags.sort();
    tags.dedup();
    f.tags = tags;
    f.instagram = opt(f.instagram).map(|s| s.trim_start_matches('@').to_owned());
    f.facebook = opt(f.facebook);
    f.profession = opt(f.profession);
    f.rg = opt(f.rg);
    Ok(f)
}

/// Filtro de escopo "somente os seus": clientes que a pessoa cadastrou ou
/// já atendeu.
fn own_filter(ctx: &Ctx) -> (Option<Uuid>, Option<Uuid>) {
    match ctx.scope(Module::Clients) {
        Scope::All => (None, None),
        Scope::Own => (
            Some(ctx.user.id.into_uuid()),
            Some(
                ctx.professional_id
                    .map_or_else(Uuid::nil, |p| p.into_uuid()),
            ),
        ),
    }
}

pub(crate) async fn load_visible(ctx: &mut Ctx, id: Uuid) -> ApiResult<Client> {
    let client = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if ctx.scope(Module::Clients) == Scope::Own {
        let (u, p) = own_filter(ctx);
        let f = ClientFilter {
            q: None,
            limit: Some(500),
            ..ClientFilter::default()
        };
        let visible = repo::list(&mut ctx.tx, &f, u, p).await?;
        if !visible.iter().any(|c| c.id == id) {
            return Err(ApiError::NotFound);
        }
    }
    Ok(client)
}

#[utoipa::path(get, path = "/api/clients", tag = "clients", params(ClientFilter),
    responses((status = 200, body = [Client])))]
pub async fn list(mut ctx: Ctx, Query(f): Query<ClientFilter>) -> ApiResult<Json<Vec<Client>>> {
    ctx.require(Module::Clients, Action::Access)?;
    let (u, p) = own_filter(&ctx);
    Ok(Json(repo::list(&mut ctx.tx, &f, u, p).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ClientInput {
    pub id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: ClientFields,
    pub version: Option<i64>,
    /// Consentimentos já colhidos no cadastro (finalidade -> concedido).
    #[serde(default)]
    pub consents: Vec<ConsentInput>,
}

#[utoipa::path(post, path = "/api/clients", tag = "clients", request_body = ClientInput,
    responses((status = 201, body = Client), (status = 400), (status = 403)))]
pub async fn create(
    mut ctx: Ctx,
    Json(input): Json<ClientInput>,
) -> ApiResult<(StatusCode, Json<Client>)> {
    ctx.require(Module::Clients, Action::Create)?;
    let f = clean(input.fields)?;
    let id = input.id.unwrap_or_else(Uuid::now_v7);
    let uid = ctx.user.id.into_uuid();
    let c = repo::create(&mut ctx.tx, id, &f, Some(uid)).await?;
    for cs in &input.consents {
        record_consent_inner(&mut ctx, id, cs).await?;
    }
    ctx.audit("client.created", "client", Some(id), NONE, Some(&c))
        .await?;
    mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "clients").await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClientDetail {
    #[serde(flatten)]
    pub client: Client,
    pub balances: repo::Balances,
    #[schema(value_type = Object)]
    pub metrics: ClientMetrics,
    pub dependents: Vec<Client>,
    pub guardian: Option<Client>,
    pub referred_by: Option<Client>,
    /// Ficha técnica mais recente, para exibir no próximo atendimento (CL-05).
    pub last_sheet: Option<repo::TechnicalSheet>,
    pub pinned_notes: Vec<repo::Note>,
    pub consents: Vec<ConsentState>,
    /// Segmento RFM (só para quem vê todas as clientes).
    pub rfm: Option<RfmView>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RfmView {
    #[serde(flatten)]
    pub score: mayas_db::repo::rfm::ClientRfm,
    pub label: String,
    pub advice: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConsentState {
    pub purpose: String,
    pub label: String,
    pub granted: bool,
}

pub(crate) async fn detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<ClientDetail> {
    let client = load_visible(ctx, id).await?;
    let balances = repo::balances(&mut ctx.tx, id).await?;
    let facts = repo::visit_facts(&mut ctx.tx, id).await?;
    let metrics = client_metrics(
        &facts.visit_days,
        facts.revenue_cents,
        facts.orders,
        facts.appointments,
        facts.cancelled,
        repo::today_epoch_day(),
        60,
    );
    let dependents = repo::list(
        &mut ctx.tx,
        &ClientFilter {
            guardian_id: Some(id),
            ..ClientFilter::default()
        },
        None,
        None,
    )
    .await?;
    let guardian = match client.guardian_id {
        Some(g) => repo::get(&mut ctx.tx, g).await?,
        None => None,
    };
    let referred_by = match client.referred_by_id {
        Some(g) => repo::get(&mut ctx.tx, g).await?,
        None => None,
    };
    let last_sheet = repo::sheets(&mut ctx.tx, id).await?.into_iter().next();
    let pinned_notes = repo::notes(&mut ctx.tx, id)
        .await?
        .into_iter()
        .filter(|n| n.pinned)
        .collect();
    let mut consents = Vec::new();
    for p in ConsentPurpose::ALL {
        consents.push(ConsentState {
            purpose: p.as_str().into(),
            label: p.label().into(),
            granted: repo::has_consent(&mut ctx.tx, id, p.as_str()).await?,
        });
    }
    let rfm = if ctx.scope(Module::Clients) == Scope::Own {
        None
    } else {
        mayas_db::repo::rfm::get(&mut ctx.tx, id)
            .await?
            .map(|score| {
                let seg = mayas_domain::clients::Segment::parse(&score.segment);
                RfmView {
                    label: seg.map(|s| s.label().to_owned()).unwrap_or_default(),
                    advice: seg.map(|s| s.advice().to_owned()).unwrap_or_default(),
                    score,
                }
            })
    };
    Ok(ClientDetail {
        rfm,
        client,
        balances,
        metrics,
        dependents,
        guardian,
        referred_by,
        last_sheet,
        pinned_notes,
        consents,
    })
}

/// Painel do cliente: saldos, métricas, dependentes, ficha técnica (CL-02, AG-07).
#[utoipa::path(get, path = "/api/clients/{id}", tag = "clients",
    responses((status = 200, body = ClientDetail), (status = 404)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ClientDetail>> {
    ctx.require(Module::Clients, Action::Access)?;
    Ok(Json(detail(&mut ctx, id).await?))
}

#[utoipa::path(put, path = "/api/clients/{id}", tag = "clients", request_body = ClientInput,
    responses((status = 200, body = Client), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(input): Json<ClientInput>,
) -> ApiResult<Json<Client>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let before = load_visible(&mut ctx, id).await?;
    if before.anonymized_at.is_some() {
        return Err(ApiError::rule("Cadastro anonimizado não pode ser editado."));
    }
    let f = clean(input.fields)?;
    if f.guardian_id == Some(id) || f.referred_by_id == Some(id) {
        return Err(ApiError::invalid(
            "guardian_id",
            "O cliente não pode apontar para ele mesmo.",
        ));
    }
    let after = repo::update(&mut ctx.tx, id, &f, input.version.unwrap_or(before.version)).await?;
    ctx.audit(
        "client.updated",
        "client",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(delete, path = "/api/clients/{id}", tag = "clients", responses((status = 204)))]
pub async fn delete(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Clients, Action::Delete)?;
    let before = load_visible(&mut ctx, id).await?;
    repo::soft_delete(&mut ctx.tx, id).await?;
    ctx.audit("client.deleted", "client", Some(id), Some(&before), NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TagCount {
    pub tag: String,
    pub count: i64,
}

#[utoipa::path(get, path = "/api/clients/tags", tag = "clients", responses((status = 200, body = [TagCount])))]
pub async fn tags(mut ctx: Ctx) -> ApiResult<Json<Vec<TagCount>>> {
    ctx.require(Module::Clients, Action::Access)?;
    Ok(Json(
        repo::tags(&mut ctx.tx)
            .await?
            .into_iter()
            .map(|(tag, count)| TagCount { tag, count })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BulkTagInput {
    pub ids: Vec<Uuid>,
    pub tag: String,
    pub add: bool,
}

/// Ação em massa: aplicar ou remover etiqueta.
#[utoipa::path(post, path = "/api/clients/bulk-tag", tag = "clients", request_body = BulkTagInput,
    responses((status = 200, body = u64)))]
pub async fn bulk_tag(mut ctx: Ctx, Json(i): Json<BulkTagInput>) -> ApiResult<Json<u64>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let tag = i.tag.trim();
    if tag.is_empty() || i.ids.len() > 1000 {
        return Err(ApiError::invalid(
            "tag",
            "Informe a etiqueta (até 1000 clientes por vez).",
        ));
    }
    let n = repo::bulk_tag(&mut ctx.tx, &i.ids, tag, i.add).await?;
    ctx.audit(
        "client.bulk_tag",
        "client",
        None,
        NONE,
        Some(&serde_json::json!({"tag": tag, "add": i.add, "ids": i.ids})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(n))
}

// ---- Duplicados (CL-06) ----

#[utoipa::path(get, path = "/api/clients/duplicates", tag = "clients",
    responses((status = 200, body = [repo::DuplicatePair])))]
pub async fn duplicates(mut ctx: Ctx) -> ApiResult<Json<Vec<repo::DuplicatePair>>> {
    ctx.require(Module::Clients, Action::Special)?;
    Ok(Json(repo::duplicates(&mut ctx.tx, 100).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MergeInput {
    /// Cadastro que fica; o da rota é absorvido por ele.
    pub into: Uuid,
}

/// Mescla o cliente da rota em `into`: move histórico, anotações, arquivos e saldos.
#[utoipa::path(post, path = "/api/clients/{id}/merge", tag = "clients", request_body = MergeInput,
    responses((status = 200, body = Client)))]
pub async fn merge(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<MergeInput>,
) -> ApiResult<Json<Client>> {
    ctx.require(Module::Clients, Action::Special)?;
    if id == i.into {
        return Err(ApiError::invalid("into", "Escolha outro cadastro."));
    }
    let source = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let target = repo::get(&mut ctx.tx, i.into)
        .await?
        .ok_or(ApiError::NotFound)?;
    let actor = Some(ctx.user.id.into_uuid());
    repo::merge(&mut ctx.tx, id, i.into, actor).await?;
    ctx.audit(
        "client.merged",
        "client",
        Some(i.into),
        Some(&source),
        Some(&target),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(target))
}

// ---- LGPD (CL-07) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConsentInput {
    pub purpose: String,
    pub granted: bool,
    #[serde(default = "reception")]
    pub channel: String,
}
fn reception() -> String {
    "reception".into()
}

async fn record_consent_inner(ctx: &mut Ctx, id: Uuid, i: &ConsentInput) -> ApiResult<()> {
    let p = ConsentPurpose::parse(&i.purpose)
        .ok_or_else(|| ApiError::invalid("purpose", "Finalidade desconhecida."))?;
    if p == ConsentPurpose::Image && i.granted {
        return Err(ApiError::rule(
            "O uso de imagem só vale com o termo assinado pela cliente. Peça a assinatura na galeria.",
        ));
    }
    let uid = Some(ctx.user.id.into_uuid());
    repo::record_consent(&mut ctx.tx, id, p.as_str(), i.granted, &i.channel, uid).await?;
    Ok(())
}

#[utoipa::path(get, path = "/api/clients/{id}/consents", tag = "clients",
    responses((status = 200, body = [repo::Consent])))]
pub async fn consents(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<repo::Consent>>> {
    ctx.require(Module::Clients, Action::Access)?;
    load_visible(&mut ctx, id).await?;
    Ok(Json(repo::consents(&mut ctx.tx, id).await?))
}

/// Registra concessão ou revogação de consentimento (histórico preservado).
#[utoipa::path(post, path = "/api/clients/{id}/consents", tag = "clients", request_body = ConsentInput,
    responses((status = 204)))]
pub async fn record_consent(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ConsentInput>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    record_consent_inner(&mut ctx, id, &i).await?;
    ctx.audit(
        "client.consent",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"purpose": i.purpose, "granted": i.granted})),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Exportação dos dados do titular (portabilidade, LGPD art. 18).
#[utoipa::path(get, path = "/api/clients/{id}/export", tag = "clients",
    responses((status = 200, description = "JSON com todos os dados do cliente")))]
pub async fn export(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Response> {
    ctx.require(Module::Clients, Action::Special)?;
    let d = detail(&mut ctx, id).await?;
    let notes = repo::notes(&mut ctx.tx, id).await?;
    let sheets = repo::sheets(&mut ctx.tx, id).await?;
    let consents = repo::consents(&mut ctx.tx, id).await?;
    let ledger = repo::ledger(&mut ctx.tx, id, None).await?;
    let files = repo::files(&mut ctx.tx, "client", id).await?;
    let body = serde_json::json!({
        "cliente": d.client, "saldos": d.balances, "anotacoes": notes, "fichas_tecnicas": sheets,
        "consentimentos": consents, "movimentos_de_carteira": ledger, "arquivos": files,
        "metricas": d.metrics,
    });
    ctx.audit("client.exported", "client", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"cliente-{id}.json\""),
        )
        .body(Body::from(
            serde_json::to_vec_pretty(&body).map_err(|_| ApiError::Internal)?,
        ))
        .map_err(|_| ApiError::Internal)
}

/// Anonimiza a pedido do titular. Valores financeiros ficam, sem identificação.
#[utoipa::path(post, path = "/api/clients/{id}/anonymize", tag = "clients", responses((status = 204)))]
pub async fn anonymize(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Clients, Action::Special)?;
    repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::anonymize(&mut ctx.tx, id).await?;
    // O log guarda só o fato, não os dados pessoais apagados.
    ctx.audit("client.anonymized", "client", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Anotações ----

#[utoipa::path(get, path = "/api/clients/{id}/notes", tag = "clients", responses((status = 200, body = [repo::Note])))]
pub async fn notes(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<repo::Note>>> {
    ctx.require(Module::Clients, Action::Access)?;
    load_visible(&mut ctx, id).await?;
    Ok(Json(repo::notes(&mut ctx.tx, id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NoteInput {
    pub body: String,
    #[serde(default)]
    pub pinned: bool,
}

#[utoipa::path(post, path = "/api/clients/{id}/notes", tag = "clients", request_body = NoteInput,
    responses((status = 201, body = [repo::Note])))]
pub async fn add_note(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<NoteInput>,
) -> ApiResult<(StatusCode, Json<Vec<repo::Note>>)> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    let body = i.body.trim();
    if body.is_empty() || body.chars().count() > 5000 {
        return Err(ApiError::invalid(
            "body",
            "Escreva a anotação (até 5000 caracteres).",
        ));
    }
    let author = Some(ctx.user.id.into_uuid());
    let nid = repo::add_note(&mut ctx.tx, id, body, i.pinned, author).await?;
    ctx.audit(
        "client.note_added",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"note": nid})),
    )
    .await?;
    let list = repo::notes(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(delete, path = "/api/clients/{id}/notes/{note}", tag = "clients", responses((status = 204)))]
pub async fn delete_note(
    mut ctx: Ctx,
    Path((id, note)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    repo::delete_note(&mut ctx.tx, id, note).await?;
    ctx.audit(
        "client.note_deleted",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"note": note})),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Ficha técnica (CL-05) ----

#[utoipa::path(get, path = "/api/clients/{id}/sheets", tag = "clients",
    responses((status = 200, body = [repo::TechnicalSheet])))]
pub async fn sheets(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<repo::TechnicalSheet>>> {
    ctx.require(Module::Clients, Action::Access)?;
    load_visible(&mut ctx, id).await?;
    Ok(Json(repo::sheets(&mut ctx.tx, id).await?))
}

fn check_sheet(f: &repo::SheetFields) -> ApiResult<()> {
    if f.title.trim().is_empty() {
        return Err(ApiError::invalid(
            "title",
            "Dê um título (ex.: Coloração raiz).",
        ));
    }
    if !f.products.is_array() {
        return Err(ApiError::invalid("products", "Lista de produtos inválida."));
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/clients/{id}/sheets", tag = "clients", request_body = repo::SheetFields,
    responses((status = 201, body = [repo::TechnicalSheet])))]
pub async fn add_sheet(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(f): Json<repo::SheetFields>,
) -> ApiResult<(StatusCode, Json<Vec<repo::TechnicalSheet>>)> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    check_sheet(&f)?;
    let mut f = f;
    if f.professional_id.is_none() {
        f.professional_id = ctx.professional_id.map(|p| p.into_uuid());
    }
    let sid = repo::save_sheet(&mut ctx.tx, id, None, &f).await?;
    ctx.audit(
        "client.sheet_added",
        "technical_sheet",
        Some(sid),
        NONE,
        Some(&serde_json::json!({"client": id, "title": f.title})),
    )
    .await?;
    let list = repo::sheets(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(put, path = "/api/clients/{id}/sheets/{sheet}", tag = "clients", request_body = repo::SheetFields,
    responses((status = 200, body = [repo::TechnicalSheet])))]
pub async fn update_sheet(
    mut ctx: Ctx,
    Path((id, sheet)): Path<(Uuid, Uuid)>,
    Json(f): Json<repo::SheetFields>,
) -> ApiResult<Json<Vec<repo::TechnicalSheet>>> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    check_sheet(&f)?;
    repo::save_sheet(&mut ctx.tx, id, Some(sheet), &f).await?;
    ctx.audit(
        "client.sheet_updated",
        "technical_sheet",
        Some(sheet),
        NONE,
        Some(&serde_json::json!({"client": id})),
    )
    .await?;
    let list = repo::sheets(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

// ---- Carteiras ----

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LedgerQuery {
    pub wallet: Option<String>,
}

#[utoipa::path(get, path = "/api/clients/{id}/ledger", tag = "clients", params(LedgerQuery),
    responses((status = 200, body = [repo::LedgerRow])))]
pub async fn ledger(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Query(q): Query<LedgerQuery>,
) -> ApiResult<Json<Vec<repo::LedgerRow>>> {
    ctx.require(Module::Clients, Action::Access)?;
    load_visible(&mut ctx, id).await?;
    Ok(Json(
        repo::ledger(&mut ctx.tx, id, q.wallet.as_deref()).await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LedgerInput {
    pub wallet: String,
    pub amount_cents: i64,
    pub reason: String,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub expires_on: Option<time::Date>,
}

/// Ajuste manual de saldo (crédito, cashback ou débito), com motivo.
#[utoipa::path(post, path = "/api/clients/{id}/ledger", tag = "clients", request_body = LedgerInput,
    responses((status = 201, body = repo::Balances)))]
pub async fn adjust_ledger(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<LedgerInput>,
) -> ApiResult<(StatusCode, Json<repo::Balances>)> {
    ctx.require(Module::Clients, Action::Special)?;
    load_visible(&mut ctx, id).await?;
    let wallet = mayas_domain::clients::Wallet::parse(&i.wallet)
        .ok_or_else(|| ApiError::invalid("wallet", "Carteira inválida."))?;
    if i.amount_cents == 0 {
        return Err(ApiError::invalid("amount_cents", "Informe um valor."));
    }
    if i.reason.trim().is_empty() {
        return Err(ApiError::invalid("reason", "Informe o motivo do ajuste."));
    }
    repo::lock_wallet(&mut ctx.tx, id).await?;
    let before = repo::balances(&mut ctx.tx, id).await?;
    let current = match wallet {
        mayas_domain::clients::Wallet::Credit => before.credit_cents,
        mayas_domain::clients::Wallet::Cashback => before.cashback_cents,
        mayas_domain::clients::Wallet::Debt => before.debt_cents,
    };
    if current + i.amount_cents < 0 && wallet != mayas_domain::clients::Wallet::Debt {
        return Err(ApiError::rule("O saldo não pode ficar negativo."));
    }
    let by = Some(ctx.user.id.into_uuid());
    repo::ledger_add(
        &mut ctx.tx,
        id,
        wallet.as_str(),
        i.amount_cents,
        i.expires_on,
        i.reason.trim(),
        Some(("manual", id)),
        by,
    )
    .await?;
    let after = repo::balances(&mut ctx.tx, id).await?;
    ctx.audit(
        "client.ledger_adjusted",
        "client",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(after)))
}

// ---- Arquivos ----

#[utoipa::path(get, path = "/api/clients/{id}/files", tag = "clients", responses((status = 200, body = [repo::FileRow])))]
pub async fn files(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<repo::FileRow>>> {
    ctx.require(Module::Clients, Action::Access)?;
    load_visible(&mut ctx, id).await?;
    Ok(Json(repo::files(&mut ctx.tx, "client", id).await?))
}

/// Envio de arquivo (multipart: campo `file`, opcional `kind`).
#[utoipa::path(post, path = "/api/clients/{id}/files", tag = "clients",
    responses((status = 201, body = [repo::FileRow])))]
pub async fn upload(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    mut mp: Multipart,
) -> ApiResult<(StatusCode, Json<Vec<repo::FileRow>>)> {
    ctx.require(Module::Clients, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    let mut kind = "document".to_owned();
    let mut pair: Option<Uuid> = None;
    let mut caption = String::new();
    let mut saved = false;
    while let Some(field) = mp
        .next_field()
        .await
        .map_err(|_| ApiError::bad("Envio inválido."))?
    {
        match field.name() {
            Some("kind") => {
                kind = field
                    .text()
                    .await
                    .map_err(|_| ApiError::bad("Envio inválido."))?
            }
            Some("pair_id") => {
                let t = field
                    .text()
                    .await
                    .map_err(|_| ApiError::bad("Envio inválido."))?;
                pair = Some(
                    t.trim()
                        .parse()
                        .map_err(|_| ApiError::invalid("pair_id", "Par inválido."))?,
                );
            }
            Some("caption") => {
                caption = field
                    .text()
                    .await
                    .map_err(|_| ApiError::bad("Envio inválido."))?
                    .trim()
                    .chars()
                    .take(160)
                    .collect();
            }
            Some("file") => {
                let name = field
                    .file_name()
                    .unwrap_or("arquivo")
                    .chars()
                    .take(200)
                    .collect::<String>();
                let ct = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                if !storage::allowed_content_type(&ct) {
                    return Err(ApiError::invalid(
                        "file",
                        "Tipo de arquivo não aceito (use imagem, PDF ou texto).",
                    ));
                }
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|_| ApiError::invalid("file", "Arquivo grande demais (até 15 MB)."))?;
                if bytes.len() > storage::MAX_UPLOAD {
                    return Err(ApiError::invalid(
                        "file",
                        "Arquivo grande demais (até 15 MB).",
                    ));
                }
                if !["document", "photo", "before", "after", "signature"].contains(&kind.as_str()) {
                    return Err(ApiError::invalid("kind", "Tipo inválido."));
                }
                let photo = matches!(kind.as_str(), "before" | "after");
                if photo
                    && mayas_db::repo::gallery::active_term(&mut ctx.tx, id)
                        .await?
                        .is_none()
                {
                    return Err(ApiError::rule(
                        "Fotos de antes e depois exigem o termo de uso de imagem assinado.",
                    ));
                }
                let fid = Uuid::now_v7();
                let key = Storage::new_key(ctx.tenant().into_uuid(), fid);
                ctx.state.storage.put(&key, &bytes).await?;
                let by = Some(ctx.user.id.into_uuid());
                let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
                repo::add_file(
                    &mut ctx.tx,
                    fid,
                    "client",
                    id,
                    &kind,
                    &name,
                    &ct,
                    size,
                    &key,
                    by,
                )
                .await?;
                if photo {
                    if let Some(pid) = pair {
                        let taken = mayas_db::repo::gallery::photos(&mut ctx.tx, id)
                            .await?
                            .iter()
                            .any(|p| p.pair_id == Some(pid) && p.kind == kind);
                        if taken {
                            return Err(ApiError::rule(
                                "Esse par já tem foto desse tipo. Escolha outro par.",
                            ));
                        }
                    }
                    mayas_db::repo::gallery::set_photo(&mut ctx.tx, fid, pair, &caption).await?;
                }
                ctx.audit(
                    "file.uploaded",
                    "client",
                    Some(id),
                    NONE,
                    Some(&serde_json::json!({"file": fid, "name": name})),
                )
                .await?;
                saved = true;
            }
            _ => {}
        }
    }
    if !saved {
        return Err(ApiError::invalid("file", "Escolha um arquivo."));
    }
    let list = repo::files(&mut ctx.tx, "client", id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

fn owner_module(owner_type: &str) -> Module {
    match owner_type {
        "product" | "service" => Module::Catalog,
        "transaction" => Module::Finance,
        "salon" => Module::Marketing,
        _ => Module::Clients,
    }
}

#[utoipa::path(get, path = "/api/files/{id}", tag = "clients", responses((status = 200, description = "Conteúdo do arquivo")))]
pub async fn download(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let (f, owner_type, owner_id) = repo::file(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.require(owner_module(&owner_type), Action::Access)?;
    if owner_type == "client" {
        load_visible(&mut ctx, owner_id).await?;
    }
    let bytes = ctx.state.storage.get(&f.storage_key).await?;
    let safe_name: String = f
        .name
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n'))
        .collect();
    Response::builder()
        .header(header::CONTENT_TYPE, f.content_type)
        .header(
            header::CONTENT_DISPOSITION,
            format!("inline; filename=\"{safe_name}\""),
        )
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(bytes))
        .map_err(|_| ApiError::Internal)
}

#[utoipa::path(delete, path = "/api/files/{id}", tag = "clients", responses((status = 204)))]
pub async fn delete_file(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let (f, owner_type, owner_id) = repo::file(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.require(owner_module(&owner_type), Action::Edit)?;
    if owner_type == "client" {
        load_visible(&mut ctx, owner_id).await?;
    }
    repo::delete_file(&mut ctx.tx, id).await?;
    ctx.audit(
        "file.deleted",
        &owner_type,
        Some(owner_id),
        Some(&serde_json::json!({"file": id, "name": f.name})),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Importação (CF-06) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportRow {
    pub full_name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub birthday: Option<String>,
    pub document: Option<String>,
    pub gender: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub notes: Option<String>,
    /// Saldo de crédito trazido do sistema anterior, em centavos.
    pub credit_cents: Option<i64>,
    /// Débito em aberto trazido do sistema anterior, em centavos.
    pub debt_cents: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportInput {
    pub rows: Vec<ImportRow>,
    /// Só valida e conta, sem gravar.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportError {
    pub row: usize,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportReport {
    pub created: usize,
    pub skipped_duplicates: usize,
    pub errors: Vec<ImportError>,
}

/// Aceita datas `AAAA-MM-DD` ou `DD/MM/AAAA`.
pub(crate) fn parse_date_br(s: &str) -> Option<time::Date> {
    let s = s.trim();
    let (y, m, d) = if let Some((d, rest)) = s.split_once('/') {
        let (m, y) = rest.split_once('/')?;
        (
            y.parse::<i32>().ok()?,
            m.parse::<u8>().ok()?,
            d.parse::<u8>().ok()?,
        )
    } else {
        let mut it = s.split('-');
        (
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
        )
    };
    let y = if y < 100 { y + 1900 } else { y };
    time::Date::from_calendar_date(y, time::Month::try_from(m).ok()?, d).ok()
}

/// Importa clientes de planilha de outro sistema; pula quem já existe pelo
/// telefone ou CPF.
#[utoipa::path(post, path = "/api/clients/import", tag = "clients", request_body = ImportInput,
    responses((status = 200, body = ImportReport)))]
pub async fn import(mut ctx: Ctx, Json(i): Json<ImportInput>) -> ApiResult<Json<ImportReport>> {
    ctx.require(Module::Clients, Action::Create)?;
    if i.rows.len() > 20_000 {
        return Err(ApiError::bad("Até 20 mil linhas por importação."));
    }
    let mut report = ImportReport {
        created: 0,
        skipped_duplicates: 0,
        errors: vec![],
    };
    let existing = sqlx::query!("SELECT phone, document FROM clients WHERE deleted_at IS NULL")
        .fetch_all(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut phones: std::collections::HashSet<String> =
        existing.iter().filter_map(|r| r.phone.clone()).collect();
    let mut docs: std::collections::HashSet<String> =
        existing.iter().filter_map(|r| r.document.clone()).collect();
    let uid = Some(ctx.user.id.into_uuid());
    for (n, row) in i.rows.into_iter().enumerate() {
        let line = n + 2; // linha 1 é o cabeçalho
        let birthday = match row.birthday.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(b) => match parse_date_br(b) {
                Some(d) => Some(d),
                None => {
                    report.errors.push(ImportError {
                        row: line,
                        message: format!("Data de nascimento inválida: {b}"),
                    });
                    continue;
                }
            },
            None => None,
        };
        let gender = row
            .gender
            .as_deref()
            .map(|g| match g.trim().to_lowercase().chars().next() {
                Some('f') => "female",
                Some('m') => "male",
                _ => "unspecified",
            });
        let fields = ClientFields {
            full_name: row.full_name,
            phone: row.phone,
            email: row.email,
            birthday,
            document: row.document,
            gender: gender.map(str::to_owned),
            tags: row.tags,
            notes: row.notes.unwrap_or_default(),
            origin: Some("import".into()),
            ..ClientFields::default()
        };
        let f = match clean(fields) {
            Ok(f) => f,
            Err(ApiError::Invalid { message, .. }) => {
                report.errors.push(ImportError {
                    row: line,
                    message: message.into_owned(),
                });
                continue;
            }
            Err(e) => return Err(e),
        };
        let dup = f.phone.as_ref().is_some_and(|p| phones.contains(p))
            || f.document.as_ref().is_some_and(|d| docs.contains(d));
        if dup {
            report.skipped_duplicates += 1;
            continue;
        }
        if let Some(p) = &f.phone {
            phones.insert(p.clone());
        }
        if let Some(d) = &f.document {
            docs.insert(d.clone());
        }
        if !i.dry_run {
            let id = Uuid::now_v7();
            repo::create(&mut ctx.tx, id, &f, uid).await?;
            if let Some(c) = row.credit_cents.filter(|c| *c > 0) {
                repo::ledger_add(
                    &mut ctx.tx,
                    id,
                    "credit",
                    c,
                    None,
                    "Saldo importado",
                    Some(("import", id)),
                    uid,
                )
                .await?;
            }
            if let Some(d) = row.debt_cents.filter(|d| *d > 0) {
                repo::ledger_add(
                    &mut ctx.tx,
                    id,
                    "debt",
                    d,
                    None,
                    "Débito importado",
                    Some(("import", id)),
                    uid,
                )
                .await?;
            }
        }
        report.created += 1;
    }
    if !i.dry_run {
        ctx.audit("client.imported", "client", None, NONE, Some(&serde_json::json!({"created": report.created, "skipped": report.skipped_duplicates})))
            .await?;
        mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "clients").await?;
        ctx.commit().await?;
    }
    Ok(Json(report))
}
