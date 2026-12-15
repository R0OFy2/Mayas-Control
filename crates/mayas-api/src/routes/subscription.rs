//! Minha assinatura (CF-04) e inadimplência (CF-05): plano, dia de
//! vencimento, faturas, troca de plano com pró-rata e cancelamento em dois
//! cliques com reembolso proporcional. Só o proprietário mexe aqui.

use axum::extract::State;
use axum::http::HeaderMap;
use mayas_db::repo::subscriptions::{self as repo, Invoice, NewInvoice, Subscription};
use mayas_db::repo::{agenda as agenda_repo, audit, notifications, professionals, tenants};
use mayas_db::{DbError, PgPool, TenantTx};
use mayas_domain::account::{Plan, TenantStatus};
use mayas_domain::billing::{self as dom, Prices};
use mayas_domain::catalog::brl;
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::integrations::billing::{BillingGateway, ChargeRequest};
use crate::{ApiError, ApiResult, AppState};

const PLAN_LABEL: [(&str, &str, &str); 4] = [
    ("solo", "Solo", "1 profissional autônomo"),
    ("equipe", "Equipe", "De 2 a 8 profissionais"),
    ("salao", "Salão", "De 9 a 25 profissionais"),
    ("rede", "Rede", "Várias unidades e franquias"),
];

fn plan(s: &str) -> ApiResult<Plan> {
    Plan::parse(s).ok_or_else(|| ApiError::invalid("plan", "Plano inválido."))
}

async fn today(tx: &mut TenantTx) -> Result<Date, DbError> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

const fn sub_status(s: TenantStatus) -> &'static str {
    match s {
        TenantStatus::Trial => "trialing",
        TenantStatus::Active => "active",
        TenantStatus::PastDue => "past_due",
        TenantStatus::ReadOnly => "read_only",
        TenantStatus::Cancelled => "cancelled",
    }
}

async fn notify_owners(
    tx: &mut TenantTx,
    event: &str,
    title: &str,
    body: &str,
) -> Result<(), DbError> {
    for u in repo::owners(tx).await? {
        notifications::push(tx, u, event, title, body, Some("/ajustes/assinatura")).await?;
    }
    Ok(())
}

/// Gera a cobrança no gateway para uma fatura nova.
async fn charge(
    tx: &mut TenantTx,
    gw: &dyn BillingGateway,
    id: Uuid,
    amount: i64,
    plan_label: &str,
) -> Result<(), DbError> {
    if amount <= 0 {
        // Nada a cobrar (ajuste cobriu o valor): já nasce paga.
        repo::mark_paid(tx, id, "credit").await?;
        return Ok(());
    }
    let reference = id.to_string();
    let description = format!("Mayas Control · plano {plan_label}");
    match gw
        .charge(&ChargeRequest {
            reference: &reference,
            amount_cents: amount,
            description: &description,
        })
        .await
    {
        Ok(c) => {
            repo::set_charge(
                tx,
                id,
                &c.provider_ref,
                c.pay_url.as_deref(),
                c.pix_payload.as_deref(),
            )
            .await?;
        }
        // Sem cobrança no gateway a fatura continua em aberto; a rotina tenta de novo.
        Err(e) => tracing::warn!(error = %e, "falha ao gerar cobrança da assinatura"),
    }
    Ok(())
}

fn label(p: &str) -> &'static str {
    PLAN_LABEL.iter().find(|x| x.0 == p).map_or("", |x| x.1)
}

/// Recalcula a situação do salão pelas faturas em aberto.
async fn refresh_status(
    tx: &mut TenantTx,
    sub: &Subscription,
    today: Date,
) -> Result<TenantStatus, DbError> {
    let open = repo::open_invoices(tx).await?;
    let oldest = open.first().map(|i| i.due_on);
    let status = dom::status_for(sub.status == "trialing", today, oldest);
    let grace = oldest
        .filter(|_| matches!(status, TenantStatus::PastDue | TenantStatus::ReadOnly))
        .map(|d| repo::at(d + Duration::days(dom::GRACE_DAYS + 1)));
    if sub.status != sub_status(status) || sub.grace_until != grace {
        repo::set_status(tx, sub.id, sub_status(status), grace).await?;
    }
    let cur = tenants::current(tx).await?.map(|t| t.status);
    if cur != Some(status) {
        tenants::set_status(tx, status).await?;
        audit::log(
            tx,
            None,
            "subscription.status",
            "subscription",
            Some(sub.id),
            Some(&serde_json::json!({"status": cur.map(TenantStatus::as_str)})),
            Some(&serde_json::json!({"status": status.as_str()})),
        )
        .await?;
    }
    Ok(status)
}

/// Rotina diária de um salão: cria a fatura da renovação, manda avisos e
/// aplica carência e modo leitura. Idempotente.
pub async fn run(
    tx: &mut TenantTx,
    prices: &Prices,
    gw: &dyn BillingGateway,
    today: Date,
) -> Result<(), DbError> {
    let Some(sub) = repo::current(tx).await? else {
        return Ok(());
    };
    let end = sub.end_date();
    if today + Duration::days(dom::INVOICE_AHEAD_DAYS) >= end {
        let next_plan = sub.pending_plan.clone().unwrap_or_else(|| sub.plan.clone());
        let p = Plan::parse(&next_plan).unwrap_or(Plan::Equipe);
        let amount = (prices.of(p) + sub.adjustment_cents).max(0);
        let day = u8::try_from(sub.billing_day).unwrap_or(10);
        if let Some(id) = repo::insert_invoice(
            tx,
            &NewInvoice {
                subscription_id: sub.id,
                kind: "renewal",
                plan: &next_plan,
                period_start: end,
                period_end: dom::next_due(end, day),
                due_on: end,
                amount_cents: amount,
            },
        )
        .await?
        {
            charge(tx, gw, id, amount, label(&next_plan)).await?;
            if amount > 0 {
                notify_owners(
                    tx,
                    "subscription.invoice",
                    "Fatura da assinatura disponível",
                    &format!("{} com vencimento em {}.", brl(amount), fmt_day(end)),
                )
                .await?;
            }
            // Fatura zerada nasce paga: o período já avança.
            if amount == 0 {
                settle_renewal(tx, prices, &sub, id).await?;
            }
        }
    }
    let sub = repo::current(tx).await?.unwrap_or(sub);
    refresh_status(tx, &sub, today).await?;
    for inv in repo::open_invoices(tx).await? {
        let Some(n) = dom::notice(today, inv.due_on) else {
            continue;
        };
        if inv.notices.iter().any(|x| x == n) {
            continue;
        }
        let (title, body) = match n {
            "before" => (
                "Sua fatura vence em 3 dias",
                format!("{} em {}.", brl(inv.amount_cents), fmt_day(inv.due_on)),
            ),
            "due" => (
                "Sua fatura vence hoje",
                format!("{} da assinatura do Mayas Control.", brl(inv.amount_cents)),
            ),
            "late" => (
                "Fatura em atraso",
                format!(
                    "A agenda continua funcionando por {} dias; depois o sistema fica só para consulta.",
                    dom::GRACE_DAYS
                ),
            ),
            "grace_ending" => (
                "Faltam 5 dias para o modo leitura",
                "Pague a fatura em aberto para continuar usando tudo.".to_owned(),
            ),
            _ => (
                "Sistema em modo leitura",
                "Seus dados estão guardados. Pague a fatura para voltar a usar tudo.".to_owned(),
            ),
        };
        notify_owners(tx, "subscription.notice", title, &body).await?;
        repo::add_notice(tx, inv.id, n).await?;
    }
    Ok(())
}

fn fmt_day(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

/// Todos os salões (loop do servidor).
pub async fn run_all(
    pool: &PgPool,
    prices: &Prices,
    gw: &dyn BillingGateway,
) -> Result<(), DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        let today = today(&mut tx).await?;
        run(&mut tx, prices, gw, today).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn settle_renewal(
    tx: &mut TenantTx,
    prices: &Prices,
    sub: &Subscription,
    invoice: Uuid,
) -> Result<(), DbError> {
    let inv = repo::invoice(tx, invoice).await?;
    if inv.kind == "renewal" && inv.period_start >= sub.start_date() {
        let p = Plan::parse(&inv.plan).unwrap_or(Plan::Equipe);
        repo::advance(
            tx,
            sub.id,
            inv.period_start,
            inv.period_end,
            &inv.plan,
            prices.of(p),
        )
        .await?;
    }
    Ok(())
}

/// Fatura paga (gateway ou simulado): avança o período e libera o sistema.
pub async fn settle(
    tx: &mut TenantTx,
    prices: &Prices,
    invoice: Uuid,
    method: &str,
) -> Result<bool, DbError> {
    let inv = repo::invoice(tx, invoice).await?;
    if inv.status != "open" {
        return Ok(false);
    }
    repo::mark_paid(tx, invoice, method).await?;
    let Some(sub) = repo::current(tx).await? else {
        return Ok(true);
    };
    settle_renewal(tx, prices, &sub, invoice).await?;
    let sub = repo::current(tx).await?.unwrap_or(sub);
    let today = today(tx).await?;
    // Pagou: deixa de ser teste.
    if sub.status == "trialing" {
        repo::set_status(tx, sub.id, "active", None).await?;
    }
    let sub = repo::current(tx).await?.unwrap_or(sub);
    refresh_status(tx, &sub, today).await?;
    audit::log(
        tx,
        None,
        "subscription.invoice_paid",
        "subscription_invoice",
        Some(invoice),
        NONE,
        Some(&serde_json::json!({"amount_cents": inv.amount_cents, "method": method})),
    )
    .await?;
    notify_owners(
        tx,
        "subscription.paid",
        "Pagamento recebido",
        &format!("Fatura de {} paga. Obrigado!", brl(inv.amount_cents)),
    )
    .await?;
    Ok(true)
}

// ---- Tela ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PlanOption {
    pub plan: &'static str,
    pub label: &'static str,
    pub audience: &'static str,
    pub price_cents: i64,
    pub max_professionals: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SubscriptionView {
    pub subscription: Option<Subscription>,
    pub tenant_status: String,
    pub plans: Vec<PlanOption>,
    pub invoices: Vec<Invoice>,
    /// Reembolso se cancelar hoje.
    pub refund_preview_cents: i64,
    pub active_professionals: i64,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
    pub simulated: bool,
    pub grace_days: i64,
}

async fn view(ctx: &mut Ctx) -> ApiResult<SubscriptionView> {
    let prices = ctx.state.config.plan_prices;
    let today = today(&mut ctx.tx).await?;
    let sub = repo::latest(&mut ctx.tx).await?;
    let refund = match &sub {
        Some(s) if s.status != "cancelled" && s.status != "trialing" => {
            let paid = repo::paid_for_period(&mut ctx.tx, s.id, today).await?;
            dom::refund(paid, s.start_date(), s.end_date(), today)
        }
        _ => 0,
    };
    let status = tenants::current(&mut ctx.tx)
        .await?
        .map_or("active", |t| t.status.as_str());
    Ok(SubscriptionView {
        plans: PLAN_LABEL
            .iter()
            .map(|(k, l, a)| {
                let p = Plan::parse(k).unwrap_or(Plan::Equipe);
                PlanOption {
                    plan: k,
                    label: l,
                    audience: a,
                    price_cents: prices.of(p),
                    max_professionals: p.max_professionals(),
                }
            })
            .collect(),
        invoices: repo::invoices(&mut ctx.tx).await?,
        refund_preview_cents: refund,
        active_professionals: professionals::count_active(&mut ctx.tx).await?,
        tenant_status: status.to_owned(),
        subscription: sub,
        today,
        simulated: ctx.state.billing.simulated(),
        grace_days: dom::GRACE_DAYS,
    })
}

#[utoipa::path(get, path = "/api/subscription", tag = "subscription",
    responses((status = 200, body = SubscriptionView), (status = 403)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

async fn current(ctx: &mut Ctx) -> ApiResult<Subscription> {
    repo::current(&mut ctx.tx)
        .await?
        .ok_or_else(|| ApiError::rule("A assinatura está cancelada. Reative para continuar."))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DayInput {
    pub billing_day: i16,
}

/// Troca o dia de vencimento: o período atual estica ou encurta até o novo
/// dia e a diferença entra na próxima fatura.
#[utoipa::path(put, path = "/api/subscription/billing-day", tag = "subscription", request_body = DayInput,
    responses((status = 200, body = SubscriptionView)))]
pub async fn set_day(mut ctx: Ctx, Json(i): Json<DayInput>) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    if !(1..=28).contains(&i.billing_day) {
        return Err(ApiError::invalid(
            "billing_day",
            "Escolha um dia de 1 a 28.",
        ));
    }
    let sub = current(&mut ctx).await?;
    if sub.billing_day == i.billing_day {
        let v = view(&mut ctx).await?;
        return Ok(Json(v));
    }
    if !repo::open_invoices(&mut ctx.tx).await?.is_empty() {
        return Err(ApiError::rule(
            "Pague a fatura em aberto antes de trocar o dia de vencimento.",
        ));
    }
    let today = today(&mut ctx.tx).await?;
    let day = u8::try_from(i.billing_day).unwrap_or(10);
    let old_end = sub.end_date();
    // Novo fim: o dia escolhido depois do fim atual menos um mês, nunca antes de amanhã.
    let base = old_end - Duration::days(28);
    let mut new_end = dom::next_due(base.max(today), day);
    if new_end <= today {
        new_end = dom::next_due(today, day);
    }
    let adjust = if sub.status == "trialing" {
        0
    } else {
        dom::day_change_adjust(sub.price_cents, old_end, new_end)
    };
    repo::set_billing_day(&mut ctx.tx, sub.id, i.billing_day, new_end, adjust).await?;
    ctx.audit(
        "subscription.billing_day",
        "subscription",
        Some(sub.id),
        Some(&serde_json::json!({"billing_day": sub.billing_day, "period_end": old_end.to_string()})),
        Some(&serde_json::json!({"billing_day": i.billing_day, "period_end": new_end.to_string(), "adjustment_cents": adjust})),
    )
    .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PlanInput {
    pub plan: String,
}

/// Upgrade imediato com pró-rata; rebaixamento na próxima renovação.
#[utoipa::path(put, path = "/api/subscription/plan", tag = "subscription", request_body = PlanInput,
    responses((status = 200, body = SubscriptionView), (status = 409)))]
pub async fn set_plan(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<PlanInput>,
) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    let new = plan(&i.plan)?;
    let sub = current(&mut ctx).await?;
    let old = Plan::parse(&sub.plan).unwrap_or(Plan::Equipe);
    let prices = state.config.plan_prices;
    if let Some(max) = new.max_professionals() {
        let n = professionals::count_active(&mut ctx.tx).await?;
        if n > i64::from(max) {
            return Err(ApiError::rule(format!(
                "O plano {} permite até {max} profissionais ativos e você tem {n}. Desative alguém em Equipe antes.",
                label(new.as_str())
            )));
        }
    }
    let today = today(&mut ctx.tx).await?;
    let mut charged = 0;
    if new == old {
        repo::set_pending_plan(&mut ctx.tx, sub.id, None).await?;
    } else if sub.status == "trialing" {
        repo::set_plan(&mut ctx.tx, sub.id, new.as_str(), prices.of(new)).await?;
    } else if prices.of(new) > prices.of(old) {
        charged = dom::upgrade_charge(
            prices.of(old),
            prices.of(new),
            sub.start_date(),
            sub.end_date(),
            today,
        );
        repo::set_plan(&mut ctx.tx, sub.id, new.as_str(), prices.of(new)).await?;
        if charged > 0
            && let Some(id) = repo::insert_invoice(
                &mut ctx.tx,
                &NewInvoice {
                    subscription_id: sub.id,
                    kind: "upgrade",
                    plan: new.as_str(),
                    period_start: today,
                    period_end: sub.end_date().max(today + Duration::days(1)),
                    due_on: today,
                    amount_cents: charged,
                },
            )
            .await?
        {
            charge(
                &mut ctx.tx,
                state.billing.as_ref(),
                id,
                charged,
                label(new.as_str()),
            )
            .await?;
        }
    } else {
        repo::set_pending_plan(&mut ctx.tx, sub.id, Some(new.as_str())).await?;
    }
    ctx.audit(
        "subscription.plan",
        "subscription",
        Some(sub.id),
        Some(&serde_json::json!({"plan": sub.plan, "pending_plan": sub.pending_plan})),
        Some(&serde_json::json!({"plan": new.as_str(), "prorated_cents": charged})),
    )
    .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInput {
    pub reason: String,
}

/// Cancelamento em dois cliques (o segundo é a confirmação na tela):
/// reembolsa os dias que faltam e deixa o sistema em modo leitura, com
/// todos os dados guardados e a exportação liberada.
#[utoipa::path(post, path = "/api/subscription/cancel", tag = "subscription", request_body = CancelInput,
    responses((status = 200, body = SubscriptionView)))]
pub async fn cancel(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<CancelInput>,
) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    let reason = i.reason.trim();
    if reason.chars().count() > 500 {
        return Err(ApiError::invalid("reason", "Use até 500 caracteres."));
    }
    let sub = current(&mut ctx).await?;
    let today = today(&mut ctx.tx).await?;
    let paid = if sub.status == "trialing" {
        0
    } else {
        repo::paid_for_period(&mut ctx.tx, sub.id, today).await?
    };
    let refund = dom::refund(paid, sub.start_date(), sub.end_date(), today);
    if refund > 0 {
        let reference = repo::invoices(&mut ctx.tx)
            .await?
            .into_iter()
            .find(|x| x.status == "paid" && x.period_start <= today && x.period_end > today)
            .and_then(|x| x.provider_ref)
            .unwrap_or_default();
        state
            .billing
            .refund(&reference, refund)
            .await
            .map_err(|_| {
                ApiError::rule("O gateway não confirmou o reembolso. Tente de novo em instantes.")
            })?;
        repo::refund_period(&mut ctx.tx, sub.id, today, refund).await?;
    }
    repo::void_open(&mut ctx.tx, sub.id).await?;
    repo::cancel(&mut ctx.tx, sub.id, reason, refund).await?;
    tenants::set_status(&mut ctx.tx, TenantStatus::Cancelled).await?;
    ctx.audit(
        "subscription.cancelled",
        "subscription",
        Some(sub.id),
        Some(&serde_json::json!({"plan": sub.plan, "status": sub.status})),
        Some(&serde_json::json!({"reason": reason, "refund_cents": refund})),
    )
    .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

/// Volta a assinar depois de cancelar: novo período a partir de hoje, com
/// a primeira fatura vencendo hoje.
#[utoipa::path(post, path = "/api/subscription/reactivate", tag = "subscription", request_body = PlanInput,
    responses((status = 200, body = SubscriptionView)))]
pub async fn reactivate(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<PlanInput>,
) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    if repo::current(&mut ctx.tx).await?.is_some() {
        return Err(ApiError::rule("A assinatura já está ativa."));
    }
    let p = plan(&i.plan)?;
    if let Some(max) = p.max_professionals() {
        let n = professionals::count_active(&mut ctx.tx).await?;
        if n > i64::from(max) {
            return Err(ApiError::rule(format!(
                "O plano {} permite até {max} profissionais ativos.",
                label(p.as_str())
            )));
        }
    }
    let prices = state.config.plan_prices;
    let today = today(&mut ctx.tx).await?;
    let day = repo::latest(&mut ctx.tx)
        .await?
        .map_or(10, |s| s.billing_day);
    let end = dom::next_due(today, u8::try_from(day).unwrap_or(10));
    let sub = repo::create(&mut ctx.tx, p.as_str(), prices.of(p), today, end, day).await?;
    if let Some(id) = repo::insert_invoice(
        &mut ctx.tx,
        &NewInvoice {
            subscription_id: sub.id,
            kind: "reactivation",
            plan: p.as_str(),
            period_start: today,
            period_end: end,
            due_on: today,
            amount_cents: prices.of(p),
        },
    )
    .await?
    {
        charge(
            &mut ctx.tx,
            state.billing.as_ref(),
            id,
            prices.of(p),
            label(p.as_str()),
        )
        .await?;
    }
    refresh_status(&mut ctx.tx, &sub, today).await?;
    ctx.audit(
        "subscription.reactivated",
        "subscription",
        Some(sub.id),
        NONE,
        Some(&serde_json::json!({"plan": p.as_str()})),
    )
    .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PayInput {
    /// pix, card ou boleto.
    pub method: String,
}

/// Pagamento simulado (sem gateway configurado).
#[utoipa::path(post, path = "/api/subscription/invoices/{id}/pay", tag = "subscription", request_body = PayInput,
    responses((status = 200, body = SubscriptionView), (status = 409)))]
pub async fn pay(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<PayInput>,
) -> ApiResult<Json<SubscriptionView>> {
    ctx.require_owner()?;
    if !state.billing.simulated() {
        return Err(ApiError::rule("Pague pelo link da fatura."));
    }
    if !["pix", "card", "boleto"].contains(&i.method.as_str()) {
        return Err(ApiError::invalid("method", "Forma de pagamento inválida."));
    }
    if !settle(&mut ctx.tx, &state.config.plan_prices, id, &i.method).await? {
        return Err(ApiError::rule("Esta fatura não está em aberto."));
    }
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BillingHook {
    pub provider_ref: String,
    /// "paid" confirma; outros valores são ignorados.
    pub status: String,
    #[serde(default)]
    pub method: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HookResult {
    pub confirmed: bool,
}

/// Retorno do gateway de cobrança (cabeçalho `x-webhook-token`).
#[utoipa::path(post, path = "/api/public/billing/webhook", tag = "public", request_body = BillingHook,
    responses((status = 200, body = HookResult), (status = 401)))]
pub async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(h): Json<BillingHook>,
) -> ApiResult<Json<HookResult>> {
    let Some(expected) = state.config.billing_webhook_token.as_deref() else {
        return Err(ApiError::NotFound);
    };
    let got = headers
        .get("x-webhook-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ok = got.len() == expected.len()
        && got
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if !ok {
        return Err(ApiError::Unauthorized);
    }
    if h.status != "paid" {
        return Ok(Json(HookResult { confirmed: false }));
    }
    let Some(tenant) = repo::tenant_by_ref(&state.pool, &h.provider_ref).await? else {
        return Ok(Json(HookResult { confirmed: false }));
    };
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let Some(id) = repo::invoice_by_ref(&mut tx, &h.provider_ref).await? else {
        return Ok(Json(HookResult { confirmed: false }));
    };
    let method = h
        .method
        .as_deref()
        .filter(|m| ["pix", "card", "boleto"].contains(m))
        .unwrap_or("pix");
    let confirmed = settle(&mut tx, &state.config.plan_prices, id, method).await?;
    tx.commit().await?;
    Ok(Json(HookResult { confirmed }))
}
