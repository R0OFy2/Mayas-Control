//! Planos de assinatura recorrente para clientes (PC-04).
//!
//! A recepção vende o plano; a cliente recebe um link para pagar por Pix ou
//! cadastrar o cartão. Cada mês a rotina gera a fatura: no cartão cobra
//! sozinho (tentativas no dia 0, 3 e 7), no Pix manda o link. Atrasou mais de
//! 3 dias, as sessões ficam suspensas; 15 dias, a assinatura é cancelada.
//! As sessões incluídas saem na comanda sem cobrança, e a comissão é sobre o
//! valor da sessão (mensalidade ÷ sessões do mês).

use axum::extract::State;
use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::finance::{self as finance_repo, NewTransaction};
use mayas_db::repo::memberships::{self as repo, Invoice, Membership, Numbers, Plan, PlanFields};
use mayas_db::repo::{audit, notifications, pix, reviews};
use mayas_db::{DbError, TenantTx};
use mayas_domain::access::{Action, Module};
use mayas_domain::catalog::brl;
use mayas_domain::membership::{self as dom, Dunning, PlanInput, PlanItem};
use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

const TOKEN_KIND: &str = "membership";
/// O link do Pix de cada mês vale 3 dias (a tolerância antes de suspender).
const PIX_SECS: i64 = 3 * 24 * 3600;

// ---- Planos ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct PlanInputBody {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub price_cents: i64,
    #[serde(default)]
    #[schema(value_type = Vec<Object>)]
    pub items: Vec<PlanItem>,
    #[serde(default)]
    pub service_discount_bp: i32,
    #[serde(default)]
    pub product_discount_bp: i32,
    #[serde(default = "yes")]
    pub active: bool,
    /// Obrigatória ao editar.
    pub version: Option<i64>,
}

fn yes() -> bool {
    true
}

async fn check_plan(ctx: &mut Ctx, b: &PlanInputBody) -> ApiResult<()> {
    dom::validate_plan(&PlanInput {
        name: &b.name,
        price_cents: b.price_cents,
        items: &b.items,
        service_discount_bp: b.service_discount_bp,
        product_discount_bp: b.product_discount_bp,
    })
    .map_err(|(f, m)| ApiError::invalid(f, m))?;
    if b.description.chars().count() > 500 {
        return Err(ApiError::invalid(
            "description",
            "Descrição de até 500 letras.",
        ));
    }
    for it in &b.items {
        mayas_db::repo::catalog::service(&mut ctx.tx, it.service_id)
            .await?
            .ok_or_else(|| ApiError::invalid("items", "Serviço não encontrado."))?;
    }
    Ok(())
}

fn fields(b: &PlanInputBody) -> PlanFields<'_> {
    PlanFields {
        name: b.name.trim(),
        description: b.description.trim(),
        price_cents: b.price_cents,
        items: &b.items,
        service_discount_bp: b.service_discount_bp,
        product_discount_bp: b.product_discount_bp,
        active: b.active,
    }
}

#[utoipa::path(get, path = "/api/membership-plans", tag = "memberships",
    responses((status = 200, body = [Plan])))]
pub async fn list_plans(mut ctx: Ctx) -> ApiResult<Json<Vec<Plan>>> {
    ctx.require(Module::Packages, Action::Access)?;
    Ok(Json(repo::plans(&mut ctx.tx, false).await?))
}

#[utoipa::path(post, path = "/api/membership-plans", tag = "memberships", request_body = PlanInputBody,
    responses((status = 201, body = Plan)))]
pub async fn create_plan(
    mut ctx: Ctx,
    Json(b): Json<PlanInputBody>,
) -> ApiResult<(StatusCode, Json<Plan>)> {
    ctx.require(Module::Packages, Action::Edit)?;
    check_plan(&mut ctx, &b).await?;
    let id = Uuid::now_v7();
    repo::insert_plan(&mut ctx.tx, id, &fields(&b)).await?;
    let p = repo::plan(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.audit(
        "membership_plan.created",
        "membership_plan",
        Some(id),
        NONE,
        Some(&p),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(put, path = "/api/membership-plans/{id}", tag = "memberships", request_body = PlanInputBody,
    params(("id" = Uuid, Path)), responses((status = 200, body = Plan), (status = 409)))]
pub async fn update_plan(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(b): Json<PlanInputBody>,
) -> ApiResult<Json<Plan>> {
    ctx.require(Module::Packages, Action::Edit)?;
    let before = repo::plan(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    check_plan(&mut ctx, &b).await?;
    let version = b
        .version
        .ok_or_else(|| ApiError::invalid("version", "Versão obrigatória."))?;
    if !repo::update_plan(&mut ctx.tx, id, version, &fields(&b)).await? {
        return Err(ApiError::Conflict);
    }
    let p = repo::plan(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.audit(
        "membership_plan.updated",
        "membership_plan",
        Some(id),
        Some(&before),
        Some(&p),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(p))
}

// ---- Assinaturas ----

#[derive(Debug, Serialize, ToSchema)]
pub struct Usage {
    pub service_id: Uuid,
    pub service_name: String,
    pub included: i32,
    pub used: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MembershipView {
    #[serde(flatten)]
    pub membership: Membership,
    pub usage: Vec<Usage>,
    pub open_invoice: Option<Invoice>,
}

async fn usage(tx: &mut TenantTx, m: &Membership) -> ApiResult<Vec<Usage>> {
    let used = match m.period_from {
        Some(from) => repo::used(tx, m.id, from).await?,
        None => Vec::new(),
    };
    let mut out = Vec::new();
    for it in &m.items.0 {
        let name = mayas_db::repo::catalog::service(tx, it.service_id)
            .await?
            .map_or_else(|| "Serviço".to_owned(), |s| s.name);
        out.push(Usage {
            service_id: it.service_id,
            service_name: name,
            included: it.qty,
            used: used
                .iter()
                .find(|u| u.0 == it.service_id)
                .map_or(0, |u| u.1),
        });
    }
    Ok(out)
}

async fn view(tx: &mut TenantTx, m: Membership) -> ApiResult<MembershipView> {
    let usage = usage(tx, &m).await?;
    let open_invoice = repo::open_invoice(tx, m.id).await?;
    Ok(MembershipView {
        membership: m,
        usage,
        open_invoice,
    })
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// pending, active, past_due ou cancelled.
    pub status: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MembershipList {
    pub items: Vec<Membership>,
    pub numbers: Numbers,
    pub plans: Vec<Plan>,
    /// Pix pronto e cartão recorrente simulado (para a tela avisar).
    pub pix_ready: bool,
    pub card_simulated: bool,
}

#[utoipa::path(get, path = "/api/memberships", tag = "memberships", params(ListQuery),
    responses((status = 200, body = MembershipList)))]
pub async fn list(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<MembershipList>> {
    ctx.require(Module::Packages, Action::Access)?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let month = today.replace_day(1).unwrap_or(today);
    Ok(Json(MembershipList {
        items: repo::list(&mut ctx.tx, q.status.as_deref().filter(|s| !s.is_empty())).await?,
        numbers: repo::numbers(&mut ctx.tx, month).await?,
        plans: repo::plans(&mut ctx.tx, false).await?,
        pix_ready: crate::routes::booking::pix_method(&mut ctx.tx)
            .await?
            .is_some(),
        card_simulated: state.recurring.simulated(),
    }))
}

#[utoipa::path(get, path = "/api/clients/{id}/memberships", tag = "memberships",
    params(("id" = Uuid, Path)), responses((status = 200, body = [MembershipView])))]
pub async fn of_client(
    mut ctx: Ctx,
    Path(client): Path<Uuid>,
) -> ApiResult<Json<Vec<MembershipView>>> {
    if !ctx.can(Module::Packages, Action::Access) && !ctx.can(Module::Sales, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    let mut out = Vec::new();
    for m in repo::of_client(&mut ctx.tx, client).await? {
        out.push(view(&mut ctx.tx, m).await?);
    }
    Ok(Json(out))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MembershipDetail {
    #[serde(flatten)]
    pub view: MembershipView,
    pub invoices: Vec<Invoice>,
}

#[utoipa::path(get, path = "/api/memberships/{id}", tag = "memberships",
    params(("id" = Uuid, Path)), responses((status = 200, body = MembershipDetail)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<MembershipDetail>> {
    ctx.require(Module::Packages, Action::Access)?;
    Ok(Json(detail(&mut ctx.tx, id).await?))
}

async fn detail(tx: &mut TenantTx, id: Uuid) -> ApiResult<MembershipDetail> {
    let m = repo::get(tx, id).await?.ok_or(ApiError::NotFound)?;
    let invoices = repo::invoices(tx, id).await?;
    Ok(MembershipDetail {
        view: view(tx, m).await?,
        invoices,
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SellInput {
    pub client_id: Uuid,
    pub plan_id: Uuid,
    /// pix ou card.
    pub method: String,
    pub seller_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Sold {
    #[serde(flatten)]
    pub detail: MembershipDetail,
    /// Link enviado à cliente (pagar, cadastrar cartão, acompanhar).
    pub link: String,
}

async fn today(tx: &mut TenantTx) -> Result<Date, DbError> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

/// Novo link público da assinatura.
async fn new_link(state: &AppState, tx: &mut TenantTx, id: Uuid) -> ApiResult<String> {
    let token = crate::auth::new_token()?;
    agenda_repo::create_public_token(
        tx,
        &hex::encode(crate::auth::token_hash(&token)),
        TOKEN_KIND,
        id,
        OffsetDateTime::now_utc() + Duration::days(5 * 365),
    )
    .await?;
    Ok(format!(
        "https://{}/assinatura/{token}",
        state.config.public_domain
    ))
}

async fn message(tx: &mut TenantTx, m: &Membership, body: &str) -> Result<(), DbError> {
    if let Some(phone) = m.client_phone.as_deref().filter(|p| !p.is_empty()) {
        agenda_repo::enqueue_message(
            tx,
            "whatsapp",
            phone,
            Some(m.client_id),
            "membership",
            body,
            Some(("membership", m.id)),
        )
        .await?;
    }
    Ok(())
}

fn first(m: &Membership) -> &str {
    m.client_name.split_whitespace().next().unwrap_or("")
}

#[utoipa::path(post, path = "/api/memberships", tag = "memberships", request_body = SellInput,
    responses((status = 201, body = Sold), (status = 409)))]
pub async fn sell(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<SellInput>,
) -> ApiResult<(StatusCode, Json<Sold>)> {
    ctx.require(Module::Packages, Action::Create)?;
    let method = match i.method.as_str() {
        "pix" => {
            if crate::routes::booking::pix_method(&mut ctx.tx)
                .await?
                .is_none()
            {
                return Err(ApiError::rule(
                    "Cadastre a chave Pix e ative a forma Pix no Financeiro para cobrar assinaturas.",
                ));
            }
            "pix"
        }
        "card" => "card",
        _ => return Err(ApiError::invalid("method", "Escolha Pix ou cartão.")),
    };
    let client = mayas_db::repo::clients::get(&mut ctx.tx, i.client_id)
        .await?
        .filter(|c| c.anonymized_at.is_none())
        .ok_or_else(|| ApiError::invalid("client_id", "Cliente não encontrado."))?;
    if client.phone.as_deref().is_none_or(str::is_empty) {
        return Err(ApiError::invalid(
            "client_id",
            "Cadastre o celular da cliente: o link de pagamento vai pelo WhatsApp.",
        ));
    }
    let plan = repo::plan(&mut ctx.tx, i.plan_id)
        .await?
        .filter(|p| p.active)
        .ok_or_else(|| ApiError::invalid("plan_id", "Plano inativo ou inexistente."))?;
    let today = today(&mut ctx.tx).await?;
    let id = Uuid::now_v7();
    let by = Some(ctx.user.id.into_uuid());
    repo::insert(
        &mut ctx.tx,
        &repo::NewMembership {
            id,
            client_id: i.client_id,
            plan: &plan,
            method,
            anchor_day: i32::from(today.day()),
            seller_id: i.seller_id,
            created_by: by,
        },
    )
    .await
    .map_err(|e| match e {
        DbError::Conflict => ApiError::rule("A cliente já tem este plano ativo."),
        other => other.into(),
    })?;
    let (from, to) = dom::period(today, today.day());
    repo::insert_invoice(
        &mut ctx.tx,
        Uuid::now_v7(),
        id,
        from,
        to,
        plan.price_cents,
        method,
    )
    .await?;
    let link = new_link(&state, &mut ctx.tx, id).await?;
    let m = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    let inv = repo::open_invoice(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    if method == "pix" {
        ensure_pix(&state, &mut ctx.tx, &inv).await?;
    }
    let what = if method == "pix" {
        format!(
            "Pague a 1ª mensalidade de {} por Pix",
            brl(plan.price_cents)
        )
    } else {
        "Cadastre o cartão para ativar".to_owned()
    };
    let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
    message(
        &mut ctx.tx,
        &m,
        &format!(
            "Oi, {}! Sua assinatura {} no {salon} está quase pronta. {what}: {link}",
            first(&m),
            m.name,
        ),
    )
    .await?;
    ctx.audit(
        "membership.sold",
        "membership",
        Some(id),
        NONE,
        Some(&serde_json::json!({"client_id": i.client_id, "plan": plan.name, "price_cents": plan.price_cents, "method": method})),
    )
    .await?;
    let detail = detail(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(Sold { detail, link })))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInput {
    pub reason: String,
    /// true = continua até o fim do período já pago.
    #[serde(default = "yes")]
    pub at_period_end: bool,
}

#[utoipa::path(post, path = "/api/memberships/{id}/cancel", tag = "memberships", request_body = CancelInput,
    params(("id" = Uuid, Path)), responses((status = 200, body = MembershipDetail)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CancelInput>,
) -> ApiResult<Json<MembershipDetail>> {
    ctx.require(Module::Packages, Action::Edit)?;
    let reason = i.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::invalid("reason", "Informe o motivo."));
    }
    repo::lock(&mut ctx.tx, id).await?;
    let m = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if m.status == "cancelled" {
        return Err(ApiError::rule("A assinatura já está cancelada."));
    }
    // Sem período pago (ou com atraso), cancela na hora.
    let immediate = !i.at_period_end || m.status != "active";
    if immediate {
        repo::cancel(&mut ctx.tx, id, reason).await?;
    } else {
        repo::set_cancel_at_end(&mut ctx.tx, id, true).await?;
    }
    ctx.audit(
        "membership.cancelled",
        "membership",
        Some(id),
        Some(&serde_json::json!({"status": m.status})),
        Some(&serde_json::json!({"reason": reason, "at_period_end": !immediate})),
    )
    .await?;
    let d = detail(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/memberships/{id}/resume", tag = "memberships",
    params(("id" = Uuid, Path)), responses((status = 200, body = MembershipDetail)))]
pub async fn resume(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<MembershipDetail>> {
    ctx.require(Module::Packages, Action::Edit)?;
    let m = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if m.status == "cancelled" || !m.cancel_at_period_end {
        return Err(ApiError::rule(
            "Não há cancelamento agendado para desfazer.",
        ));
    }
    repo::set_cancel_at_end(&mut ctx.tx, id, false).await?;
    ctx.audit("membership.resumed", "membership", Some(id), NONE, NONE)
        .await?;
    let d = detail(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Resent {
    pub link: String,
    /// Cobrança feita agora no cartão (ok) ou motivo da recusa.
    pub charged: Option<bool>,
    pub error: Option<String>,
}

/// Cobra de novo no cartão ou reenvia o link (Pix ou cadastro do cartão).
#[utoipa::path(post, path = "/api/memberships/{id}/charge", tag = "memberships",
    params(("id" = Uuid, Path)), responses((status = 200, body = Resent)))]
pub async fn charge_now(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Resent>> {
    ctx.require(Module::Packages, Action::Edit)?;
    let m = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let inv = repo::open_invoice(&mut ctx.tx, id)
        .await?
        .ok_or_else(|| ApiError::rule("Nenhuma mensalidade em aberto."))?;
    let link = new_link(&state, &mut ctx.tx, id).await?;
    let (mut charged, mut error) = (None, None);
    if m.method == "card" && m.card_token.is_some() {
        match charge_card(&state, &mut ctx.tx, &m, &inv).await? {
            Ok(()) => charged = Some(true),
            Err(e) => {
                charged = Some(false);
                error = Some(e);
            }
        }
    } else {
        if m.method == "pix" {
            ensure_pix(&state, &mut ctx.tx, &inv).await?;
        }
        message(
            &mut ctx.tx,
            &m,
            &format!(
                "Oi, {}! Sua mensalidade {} de {} está em aberto. Para pagar: {link}",
                first(&m),
                m.name,
                brl(inv.amount_cents)
            ),
        )
        .await?;
    }
    ctx.audit(
        "membership.charge_requested",
        "membership",
        Some(id),
        NONE,
        Some(&serde_json::json!({"invoice": inv.id, "charged": charged, "error": error})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(Resent {
        link,
        charged,
        error,
    }))
}

// ---- Cobrança ----

/// Garante uma cobrança Pix válida para a fatura.
async fn ensure_pix(state: &AppState, tx: &mut TenantTx, inv: &Invoice) -> ApiResult<Uuid> {
    if let Some(c) = inv.pix_charge_id
        && let Some(ch) = pix::get(tx, c).await?
        && ch.status == "pending"
    {
        return Ok(c);
    }
    let (cid, _, _) =
        crate::routes::booking::new_pix_charge(state, tx, inv.amount_cents, PIX_SECS, "MA").await?;
    repo::set_pix(tx, inv.id, cid).await?;
    Ok(cid)
}

/// Tenta o cartão salvo. Ok(Err) = recusado (já registrado).
async fn charge_card(
    state: &AppState,
    tx: &mut TenantTx,
    m: &Membership,
    inv: &Invoice,
) -> ApiResult<Result<(), String>> {
    let token = m.card_token.as_deref().unwrap_or_default();
    match state
        .recurring
        .charge(token, inv.amount_cents, &inv.id.to_string())
        .await
    {
        Ok(reference) => {
            settle(tx, inv, "card", Some(&reference)).await?;
            Ok(Ok(()))
        }
        Err(e) => {
            let next = dom::retry_after(inv.attempts + 1)
                .map(|d| OffsetDateTime::now_utc() + Duration::days(d));
            repo::record_failure(tx, inv.id, &e, next).await?;
            audit::log(
                tx,
                None,
                "membership.charge_failed",
                "membership",
                Some(m.id),
                NONE,
                Some(&serde_json::json!({"invoice": inv.id, "attempt": inv.attempts + 1, "error": e})),
            )
            .await?;
            if inv.attempts == 0 {
                let link = new_link(state, tx, m.id).await?;
                message(
                    tx,
                    m,
                    &format!(
                        "Oi, {}! Não conseguimos cobrar a mensalidade {} no cartão final {}. Atualize o cartão ou pague por Pix: {link}",
                        first(m),
                        m.name,
                        m.card_last4.as_deref().unwrap_or("")
                    ),
                )
                .await?;
                notify_team(
                    tx,
                    m,
                    "membership.charge_failed",
                    &format!("Cartão recusado: {}", m.client_name),
                    &format!(
                        "Mensalidade {} de {}. Tentamos de novo em 3 dias.",
                        m.name,
                        brl(inv.amount_cents)
                    ),
                )
                .await?;
            }
            Ok(Err(e))
        }
    }
}

async fn notify_team(
    tx: &mut TenantTx,
    m: &Membership,
    event: &str,
    title: &str,
    body: &str,
) -> Result<(), DbError> {
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            event,
            title,
            body,
            Some(&format!("/pacotes?visao=assinaturas&id={}", m.id)),
        )
        .await?;
    }
    Ok(())
}

async fn category(tx: &mut TenantTx) -> Result<Uuid, DbError> {
    if let Some(id) = finance_repo::category_by_key(tx, "memberships").await? {
        return Ok(id);
    }
    let id = Uuid::now_v7();
    let tenant = tx.tenant().into_uuid();
    sqlx::query(
        "INSERT INTO finance_categories (tenant_id, id, direction, name, system_key)
         VALUES ($1, $2, 'in', 'Assinaturas de clientes', 'memberships')",
    )
    .bind(tenant)
    .bind(id)
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Mensalidade paga: entrada no financeiro, ativa a assinatura e abre o
/// período. Idempotente.
async fn settle(
    tx: &mut TenantTx,
    inv: &Invoice,
    method: &str,
    provider_ref: Option<&str>,
) -> Result<bool, DbError> {
    if inv.status != "pending" {
        return Ok(false);
    }
    repo::lock(tx, inv.membership_id).await?;
    let Some(m) = repo::get(tx, inv.membership_id).await? else {
        return Ok(false);
    };
    let today = today(tx).await?;
    let pm = match method {
        "pix" => match inv.pix_charge_id {
            Some(c) => match pix::get(tx, c).await? {
                Some(ch) => finance_repo::payment_method(tx, ch.method_id).await?,
                None => None,
            },
            None => None,
        },
        _ => finance_repo::payment_methods(tx, true)
            .await?
            .into_iter()
            .find(|x| x.kind == "credit"),
    };
    let (due_on, settled_on) = match &pm {
        Some(p) if p.kind == "credit" => (
            today
                .checked_add(Duration::days(i64::from(p.settle_days)))
                .unwrap_or(today),
            None,
        ),
        _ => (today, Some(today)),
    };
    let cat = category(tx).await?;
    let unit = agenda_repo::default_unit(tx).await?;
    let tid = Uuid::now_v7();
    let description = format!("Assinatura {} · {}", m.name, m.client_name);
    finance_repo::insert_transaction(
        tx,
        &NewTransaction {
            id: tid,
            unit_id: unit,
            direction: "in",
            description: &description,
            category_id: Some(cat),
            account_id: pm.as_ref().and_then(|p| p.account_id),
            method_id: pm.as_ref().map(|p| p.id),
            gross_cents: inv.amount_cents,
            fee_cents: 0,
            due_on,
            competence_on: inv.period_from,
            settled_on,
            order_id: None,
            payment_id: None,
            installment: 1,
            installments: 1,
            client_id: Some(m.client_id),
            professional_id: None,
            created_by: None,
            kind: "entry",
            counterparty: "",
            notes: "",
            document: "",
            recurrence_id: None,
            transfer_id: None,
            cash_session_id: None,
        },
    )
    .await?;
    if !repo::mark_paid(tx, inv.id, method, provider_ref, tid).await? {
        return Ok(false);
    }
    if m.status != "cancelled" {
        if m.period_from.is_none() || m.period_to.is_some_and(|t| t < inv.period_from) {
            repo::set_period(tx, m.id, inv.period_from, inv.period_to).await?;
        }
        // Só volta a ativa se não houver outra mensalidade atrasada.
        if repo::open_invoice(tx, m.id).await?.is_none() {
            repo::set_status(tx, m.id, "active").await?;
        }
    }
    audit::log(
        tx,
        None,
        "membership.invoice_paid",
        "membership",
        Some(m.id),
        NONE,
        Some(&serde_json::json!({"invoice": inv.id, "amount_cents": inv.amount_cents, "method": method,
            "period_from": inv.period_from.to_string()})),
    )
    .await?;
    message(
        tx,
        &m,
        &format!(
            "Pagamento de {} da assinatura {} recebido. Obrigado, {}!",
            brl(inv.amount_cents),
            m.name,
            first(&m)
        ),
    )
    .await?;
    Ok(true)
}

/// Pix pago (webhook ou simulação): se for mensalidade, liquida.
pub(crate) async fn settle_pix(tx: &mut TenantTx, charge: Uuid) -> Result<bool, DbError> {
    let Some(inv) = repo::invoice_by_charge(tx, charge).await? else {
        return Ok(false);
    };
    let ok = settle(tx, &inv, "pix", None).await?;
    if ok {
        pix::mark_used(tx, charge).await.ok();
    }
    Ok(ok)
}

// ---- Rotina (a cada 15 min) ----

/// Renova, cobra e aplica a régua de atraso em todos os salões.
pub async fn run_all(state: &AppState) -> Result<u64, DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(&state.pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(&state.pool, t.into()).await?;
        match run(state, &mut tx).await {
            Ok(k) => {
                tx.commit().await?;
                n += k;
            }
            Err(e) => {
                tracing::warn!(error = ?e, "falha na rotina de assinaturas");
            }
        }
    }
    Ok(n)
}

pub async fn run(state: &AppState, tx: &mut TenantTx) -> ApiResult<u64> {
    let today = today(tx).await?;
    let mut n = 0;
    // 1. Renovação: período acabou, abre o próximo e gera a fatura.
    for id in repo::due_renewals(tx, today).await? {
        repo::lock(tx, id).await?;
        let Some(m) = repo::get(tx, id).await? else {
            continue;
        };
        let Some(to) = m.period_to else { continue };
        if m.cancel_at_period_end {
            repo::cancel(tx, id, "Cancelada no fim do período").await?;
            audit::log(
                tx,
                None,
                "membership.ended",
                "membership",
                Some(id),
                NONE,
                NONE,
            )
            .await?;
            message(
                tx,
                &m,
                &format!(
                    "Oi, {}! Sua assinatura {} terminou. Quando quiser voltar, é só falar com a gente.",
                    first(&m),
                    m.name
                ),
            )
            .await?;
            n += 1;
            continue;
        }
        let from = to.next_day().unwrap_or(to);
        let anchor = u8::try_from(m.anchor_day).unwrap_or(1);
        let (pf, pt) = dom::period(from, anchor);
        let created =
            repo::insert_invoice(tx, Uuid::now_v7(), id, pf, pt, m.price_cents, &m.method).await?;
        // O período novo abre na hora; o uso fica liberado durante a tolerância.
        repo::set_period(tx, id, pf, pt).await?;
        if created && m.method == "pix" {
            let inv = repo::open_invoice(tx, id)
                .await?
                .ok_or(ApiError::Internal)?;
            ensure_pix(state, tx, &inv).await?;
            let link = new_link(state, tx, id).await?;
            message(
                tx,
                &m,
                &format!(
                    "Oi, {}! Chegou a mensalidade {} de {}. Pague por Pix até {:02}/{:02}: {link}",
                    first(&m),
                    m.name,
                    brl(m.price_cents),
                    (pf + Duration::days(dom::GRACE_DAYS)).day(),
                    u8::from((pf + Duration::days(dom::GRACE_DAYS)).month())
                ),
            )
            .await?;
        }
        n += 1;
    }
    // 2. Cartão: tentativas vencidas.
    for iid in repo::card_attempts_due(tx).await? {
        let Some(inv) = repo::invoice(tx, iid).await? else {
            continue;
        };
        let Some(m) = repo::get(tx, inv.membership_id).await? else {
            continue;
        };
        let _ = charge_card(state, tx, &m, &inv).await?;
        n += 1;
    }
    // 3. Régua de atraso.
    for (_, mid, days) in repo::overdue(tx, today).await? {
        let Some(m) = repo::get(tx, mid).await? else {
            continue;
        };
        match dom::dunning(days) {
            Dunning::Grace => {}
            Dunning::PastDue if m.status == "active" => {
                repo::set_status(tx, mid, "past_due").await?;
                audit::log(
                    tx,
                    None,
                    "membership.past_due",
                    "membership",
                    Some(mid),
                    NONE,
                    NONE,
                )
                .await?;
                notify_team(
                    tx,
                    &m,
                    "membership.past_due",
                    &format!("Assinatura em atraso: {}", m.client_name),
                    "As sessões ficam suspensas até o pagamento.",
                )
                .await?;
                n += 1;
            }
            Dunning::Cancel => {
                repo::cancel(tx, mid, "Cancelada por falta de pagamento").await?;
                audit::log(
                    tx,
                    None,
                    "membership.cancelled",
                    "membership",
                    Some(mid),
                    NONE,
                    Some(&serde_json::json!({"reason": "unpaid", "days": days})),
                )
                .await?;
                message(
                    tx,
                    &m,
                    &format!(
                        "Oi, {}! Como a mensalidade {} ficou em aberto por mais de {} dias, a assinatura foi cancelada. Fale com a gente para voltar.",
                        first(&m),
                        m.name,
                        dom::CANCEL_DAYS
                    ),
                )
                .await?;
                notify_team(
                    tx,
                    &m,
                    "membership.cancelled",
                    &format!("Assinatura cancelada: {}", m.client_name),
                    "Mensalidade em aberto há mais de 15 dias.",
                )
                .await?;
                n += 1;
            }
            Dunning::PastDue => {}
        }
    }
    Ok(n)
}

// ---- Página pública da assinatura ----

async fn public_tx(state: &AppState, token: &str) -> ApiResult<(TenantTx, Uuid)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, TOKEN_KIND)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, id))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicInvoice {
    pub amount_cents: i64,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_to: Date,
    pub method: String,
    pub last_error: Option<String>,
    pub pix_payload: Option<String>,
    pub qr_svg: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicMembership {
    pub salon: String,
    pub client_first_name: String,
    pub plan: String,
    pub price_cents: i64,
    pub status: String,
    pub method: String,
    pub card_last4: Option<String>,
    #[serde(with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub period_to: Option<Date>,
    pub cancel_at_period_end: bool,
    pub usage: Vec<Usage>,
    pub service_discount_bp: i32,
    pub product_discount_bp: i32,
    pub open_invoice: Option<PublicInvoice>,
    pub pix_simulated: bool,
    pub card_simulated: bool,
}

async fn public_view(state: &AppState, tx: &mut TenantTx, id: Uuid) -> ApiResult<PublicMembership> {
    let m = repo::get(tx, id).await?.ok_or(ApiError::NotFound)?;
    let usage = usage(tx, &m).await?;
    let open = match repo::open_invoice(tx, id).await? {
        Some(inv) => {
            let (payload, qr) = match inv.pix_charge_id {
                Some(c) => match pix::get(tx, c).await? {
                    Some(ch) if ch.status == "pending" => {
                        let v = crate::routes::finance::PixView::from(ch);
                        (Some(v.charge.payload.clone()), Some(v.qr_svg))
                    }
                    _ => (None, None),
                },
                None => (None, None),
            };
            Some(PublicInvoice {
                amount_cents: inv.amount_cents,
                period_from: inv.period_from,
                period_to: inv.period_to,
                method: inv.method,
                last_error: inv.last_error,
                pix_payload: payload,
                qr_svg: qr,
            })
        }
        None => None,
    };
    Ok(PublicMembership {
        salon: agenda_repo::salon_name(tx).await?,
        client_first_name: first(&m).to_owned(),
        plan: m.name.clone(),
        price_cents: m.price_cents,
        status: m.status.clone(),
        method: m.method.clone(),
        card_last4: m.card_last4.clone(),
        period_to: m.period_to,
        cancel_at_period_end: m.cancel_at_period_end,
        usage,
        service_discount_bp: m.service_discount_bp,
        product_discount_bp: m.product_discount_bp,
        open_invoice: open,
        pix_simulated: state.pix.simulated(),
        card_simulated: state.recurring.simulated(),
    })
}

#[utoipa::path(get, path = "/api/public/membership/{token}", tag = "public",
    responses((status = 200, body = PublicMembership), (status = 404)))]
pub async fn public_get(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicMembership>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let v = public_view(&state, &mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublicAction {
    /// card (cadastrar cartão), pix (pagar por Pix), simulate_pix, cancel.
    pub action: String,
    /// Cadastro simulado: true testa um cartão recusado.
    #[serde(default)]
    pub decline: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicResult {
    #[serde(flatten)]
    pub view: PublicMembership,
    /// Página do gateway para cadastrar o cartão (gateway real).
    pub redirect: Option<String>,
    pub message: Option<String>,
}

#[utoipa::path(post, path = "/api/public/membership/{token}", tag = "public", request_body = PublicAction,
    responses((status = 200, body = PublicResult), (status = 404), (status = 409)))]
pub async fn public_post(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(a): Json<PublicAction>,
) -> ApiResult<Json<PublicResult>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let m = repo::get(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    if m.status == "cancelled" && a.action != "view" {
        return Err(ApiError::rule("Esta assinatura está cancelada."));
    }
    let mut redirect = None;
    let mut msg = None;
    match a.action.as_str() {
        "card" => {
            if state.recurring.simulated() {
                let card = crate::integrations::recurring::simulated_card(a.decline);
                repo::set_card(&mut tx, id, &card.token, &card.last4).await?;
                audit::log(
                    &mut tx,
                    None,
                    "membership.card_saved",
                    "membership",
                    Some(id),
                    NONE,
                    Some(&serde_json::json!({"last4": card.last4})),
                )
                .await?;
                let m = repo::get(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
                if let Some(inv) = repo::open_invoice(&mut tx, id).await? {
                    // Troca de Pix para cartão: a cobrança do mês sai no cartão.
                    msg = Some(match charge_card(&state, &mut tx, &m, &inv).await? {
                        Ok(()) => "Cartão cadastrado e mensalidade paga.".to_owned(),
                        Err(e) => format!("Cartão cadastrado, mas a cobrança foi recusada: {e}"),
                    });
                } else {
                    msg = Some("Cartão cadastrado para as próximas mensalidades.".to_owned());
                }
            } else {
                let url = state
                    .recurring
                    .enroll_url(&crate::integrations::recurring::EnrollRequest {
                        reference: &id.to_string(),
                        return_url: &format!(
                            "https://{}/assinatura/{token}",
                            state.config.public_domain
                        ),
                    })
                    .await
                    .map_err(|e| {
                        ApiError::rule(format!("Não foi possível abrir o cadastro: {e}"))
                    })?;
                redirect = url;
            }
        }
        "pix" => {
            if crate::routes::booking::pix_method(&mut tx).await?.is_none() {
                return Err(ApiError::rule("O salão não aceita Pix no momento."));
            }
            let inv = repo::open_invoice(&mut tx, id)
                .await?
                .ok_or_else(|| ApiError::rule("Nenhuma mensalidade em aberto."))?;
            if m.method != "pix" && m.card_token.is_none() {
                repo::set_method(&mut tx, id, "pix").await?;
            }
            ensure_pix(&state, &mut tx, &inv).await?;
        }
        "simulate_pix" => {
            if !state.pix.simulated() {
                return Err(ApiError::NotFound);
            }
            let inv = repo::open_invoice(&mut tx, id)
                .await?
                .ok_or_else(|| ApiError::rule("Nenhuma mensalidade em aberto."))?;
            let cid = ensure_pix(&state, &mut tx, &inv).await?;
            let c = pix::get(&mut tx, cid).await?.ok_or(ApiError::NotFound)?;
            pix::mark_paid(
                &mut tx,
                &c.txid,
                c.amount_cents,
                &format!("E{}", Uuid::now_v7().simple()),
                Some("Pagamento simulado"),
                OffsetDateTime::now_utc(),
            )
            .await?;
            settle_pix(&mut tx, cid).await?;
            msg = Some("Pagamento recebido. Obrigado!".to_owned());
        }
        "cancel" => {
            if m.status == "active" {
                repo::set_cancel_at_end(&mut tx, id, true).await?;
            } else {
                repo::cancel(&mut tx, id, "Cancelada pela cliente").await?;
            }
            audit::log(
                &mut tx,
                None,
                "membership.cancelled",
                "membership",
                Some(id),
                NONE,
                Some(&serde_json::json!({"via": "link", "at_period_end": m.status == "active"})),
            )
            .await?;
            notify_team(
                &mut tx,
                &m,
                "membership.cancelled",
                &format!("{} cancelou a assinatura", m.client_name),
                if m.status == "active" {
                    "Ela continua usando até o fim do período já pago."
                } else {
                    "Cancelada na hora (não havia período pago)."
                },
            )
            .await?;
            msg = Some(if m.status == "active" {
                "Pronto: a assinatura vale até o fim do período pago e não renova.".to_owned()
            } else {
                "Assinatura cancelada.".to_owned()
            });
        }
        _ => return Err(ApiError::invalid("action", "Ação inválida.")),
    }
    let view = public_view(&state, &mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(PublicResult {
        view,
        redirect,
        message: msg,
    }))
}
