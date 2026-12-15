//! Assinatura do salão no Mayas Control (seção 4.5, CF-04, CF-05).

use serde::Serialize;
use time::{Date, OffsetDateTime, Time};
use uuid::Uuid;

use crate::{DbError, DbResult, PgPool, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Subscription {
    pub id: Uuid,
    pub plan: String,
    pub status: String,
    pub price_cents: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub current_period_start: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub current_period_end: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub grace_until: Option<OffsetDateTime>,
    pub billing_day: i16,
    pub pending_plan: Option<String>,
    pub adjustment_cents: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    pub refund_cents: i64,
    pub version: i64,
}

impl Subscription {
    #[must_use]
    pub fn start_date(&self) -> Date {
        self.current_period_start.date()
    }
    #[must_use]
    pub fn end_date(&self) -> Date {
        self.current_period_end.date()
    }
}

/// Meia-noite UTC do dia (períodos da assinatura são por data).
#[must_use]
pub fn at(d: Date) -> OffsetDateTime {
    d.with_time(Time::MIDNIGHT).assume_utc()
}

pub async fn create_trial(
    tx: &mut TenantTx,
    plan: &str,
    start: OffsetDateTime,
    end: OffsetDateTime,
) -> DbResult<Subscription> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    let day = i16::from(end.day().min(28));
    sqlx::query!(
        r#"INSERT INTO subscriptions (tenant_id, id, plan, status, price_cents, current_period_start, current_period_end, billing_day)
           VALUES ($1, $2, $3, 'trialing', 0, $4, $5, $6)"#,
        tenant,
        id,
        plan,
        start,
        end,
        day
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    current(tx).await?.ok_or(DbError::NotFound)
}

/// Nova assinatura (reativação depois de cancelar), já com o primeiro período.
pub async fn create(
    tx: &mut TenantTx,
    plan: &str,
    price: i64,
    start: Date,
    end: Date,
    day: i16,
) -> DbResult<Subscription> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO subscriptions (tenant_id, id, plan, status, price_cents, current_period_start, current_period_end, billing_day)
           VALUES ($1, $2, $3, 'past_due', $4, $5, $6, $7)"#,
        tenant,
        Uuid::now_v7(),
        plan,
        price,
        at(start),
        at(end),
        day
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    current(tx).await?.ok_or(DbError::NotFound)
}

/// Assinatura vigente (não cancelada).
pub async fn current(tx: &mut TenantTx) -> DbResult<Option<Subscription>> {
    Ok(sqlx::query_as!(
        Subscription,
        r#"SELECT id, plan, status, price_cents, current_period_start, current_period_end,
                  grace_until, billing_day, pending_plan, adjustment_cents, cancelled_at, cancel_reason,
                  refund_cents, version
           FROM subscriptions WHERE status <> 'cancelled'
           ORDER BY created_at DESC LIMIT 1"#
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// A mais recente, mesmo cancelada (para mostrar o cancelamento).
pub async fn latest(tx: &mut TenantTx) -> DbResult<Option<Subscription>> {
    Ok(sqlx::query_as!(
        Subscription,
        r#"SELECT id, plan, status, price_cents, current_period_start, current_period_end,
                  grace_until, billing_day, pending_plan, adjustment_cents, cancelled_at, cancel_reason,
                  refund_cents, version
           FROM subscriptions ORDER BY created_at DESC LIMIT 1"#
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn set_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    grace: Option<OffsetDateTime>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE subscriptions SET status = $2, grace_until = $3 WHERE id = $1",
        id,
        status,
        grace
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_billing_day(
    tx: &mut TenantTx,
    id: Uuid,
    day: i16,
    end: Date,
    adjust: i64,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE subscriptions SET billing_day = $2, current_period_end = $3,
                  adjustment_cents = adjustment_cents + $4 WHERE id = $1"#,
        id,
        day,
        at(end),
        adjust
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Troca imediata de plano (upgrade ou durante o teste).
pub async fn set_plan(tx: &mut TenantTx, id: Uuid, plan: &str, price: i64) -> DbResult<()> {
    sqlx::query!(
        "UPDATE subscriptions SET plan = $2, price_cents = $3, pending_plan = NULL WHERE id = $1",
        id,
        plan,
        price
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_pending_plan(tx: &mut TenantTx, id: Uuid, plan: Option<&str>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE subscriptions SET pending_plan = $2 WHERE id = $1",
        id,
        plan
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Fatura de renovação paga: o período avança, o rebaixamento pendente entra.
pub async fn advance(
    tx: &mut TenantTx,
    id: Uuid,
    start: Date,
    end: Date,
    plan: &str,
    price: i64,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE subscriptions SET status = 'active', grace_until = NULL, current_period_start = $2,
                  current_period_end = $3, plan = $4, price_cents = $5, pending_plan = NULL, adjustment_cents = 0
           WHERE id = $1"#,
        id,
        at(start),
        at(end),
        plan,
        price
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str, refund: i64) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE subscriptions SET status = 'cancelled', cancelled_at = now(), cancel_reason = $2,
                  refund_cents = $3, grace_until = NULL WHERE id = $1"#,
        id,
        reason,
        refund
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Faturas ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Invoice {
    pub id: Uuid,
    pub kind: String,
    pub plan: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_start: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_end: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: Date,
    pub amount_cents: i64,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub paid_at: Option<OffsetDateTime>,
    pub method: Option<String>,
    pub pay_url: Option<String>,
    pub pix_payload: Option<String>,
    pub refunded_cents: i64,
    #[serde(skip)]
    pub provider_ref: Option<String>,
    #[serde(skip)]
    pub notices: Vec<String>,
    #[serde(skip)]
    pub subscription_id: Uuid,
}

pub async fn invoices(tx: &mut TenantTx) -> DbResult<Vec<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        r#"SELECT id, kind, plan, period_start, period_end, due_on, amount_cents, status, paid_at, method,
                  pay_url, pix_payload, refunded_cents, provider_ref, notices, subscription_id
           FROM subscription_invoices ORDER BY due_on DESC, created_at DESC LIMIT 60"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn invoice(tx: &mut TenantTx, id: Uuid) -> DbResult<Invoice> {
    sqlx::query_as!(
        Invoice,
        r#"SELECT id, kind, plan, period_start, period_end, due_on, amount_cents, status, paid_at, method,
                  pay_url, pix_payload, refunded_cents, provider_ref, notices, subscription_id
           FROM subscription_invoices WHERE id = $1 FOR UPDATE"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

/// Faturas em aberto, da mais antiga para a mais nova.
pub async fn open_invoices(tx: &mut TenantTx) -> DbResult<Vec<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        r#"SELECT id, kind, plan, period_start, period_end, due_on, amount_cents, status, paid_at, method,
                  pay_url, pix_payload, refunded_cents, provider_ref, notices, subscription_id
           FROM subscription_invoices WHERE status = 'open' ORDER BY due_on, created_at"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Última fatura paga do período vigente (base do reembolso).
pub async fn paid_for_period(tx: &mut TenantTx, sub: Uuid, start: Date) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(sum(amount_cents - refunded_cents), 0)::bigint AS "s!" FROM subscription_invoices
           WHERE subscription_id = $1 AND status = 'paid' AND period_start <= $2 AND period_end > $2"#,
        sub,
        start
    )
    .fetch_one(tx.conn())
    .await?)
}

pub struct NewInvoice<'a> {
    pub subscription_id: Uuid,
    pub kind: &'a str,
    pub plan: &'a str,
    pub period_start: Date,
    pub period_end: Date,
    pub due_on: Date,
    pub amount_cents: i64,
}

/// Cria a fatura; devolve `None` se a renovação do período já existe.
pub async fn insert_invoice(tx: &mut TenantTx, n: &NewInvoice<'_>) -> DbResult<Option<Uuid>> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    let r = sqlx::query!(
        r#"INSERT INTO subscription_invoices (tenant_id, id, subscription_id, kind, plan, period_start, period_end, due_on, amount_cents)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT DO NOTHING"#,
        tenant,
        id,
        n.subscription_id,
        n.kind,
        n.plan,
        n.period_start,
        n.period_end,
        n.due_on,
        n.amount_cents
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok((r.rows_affected() > 0).then_some(id))
}

pub async fn set_charge(
    tx: &mut TenantTx,
    id: Uuid,
    provider_ref: &str,
    pay_url: Option<&str>,
    pix_payload: Option<&str>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "UPDATE subscription_invoices SET provider_ref = $2, pay_url = $3, pix_payload = $4 WHERE id = $1",
        id,
        provider_ref,
        pay_url,
        pix_payload
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "INSERT INTO billing_directory (provider_ref, tenant_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        provider_ref,
        tenant
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn mark_paid(tx: &mut TenantTx, id: Uuid, method: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE subscription_invoices SET status = 'paid', paid_at = now(), method = $2 WHERE id = $1 AND status = 'open'",
        id,
        method
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn void_open(tx: &mut TenantTx, sub: Uuid) -> DbResult<u64> {
    Ok(sqlx::query!(
        "UPDATE subscription_invoices SET status = 'void' WHERE subscription_id = $1 AND status = 'open'",
        sub
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

/// Registra o reembolso nas faturas pagas do período, da mais nova para a mais antiga.
pub async fn refund_period(
    tx: &mut TenantTx,
    sub: Uuid,
    start: Date,
    mut cents: i64,
) -> DbResult<()> {
    let rows = sqlx::query!(
        r#"SELECT id, amount_cents - refunded_cents AS "left!" FROM subscription_invoices
           WHERE subscription_id = $1 AND status = 'paid' AND period_start <= $2 AND period_end > $2
           ORDER BY created_at DESC"#,
        sub,
        start
    )
    .fetch_all(tx.conn())
    .await?;
    for r in rows {
        if cents <= 0 {
            break;
        }
        let take = cents.min(r.left);
        sqlx::query!(
            r#"UPDATE subscription_invoices SET refunded_cents = refunded_cents + $2,
                      status = CASE WHEN refunded_cents + $2 >= amount_cents THEN 'refunded' ELSE status END
               WHERE id = $1"#,
            r.id,
            take
        )
        .execute(tx.conn())
        .await?;
        cents -= take;
    }
    Ok(())
}

pub async fn add_notice(tx: &mut TenantTx, id: Uuid, notice: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE subscription_invoices SET notices = array_append(notices, $2) WHERE id = $1",
        id,
        notice
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Salão de uma cobrança pela referência do gateway (fora de transação de tenant).
pub async fn tenant_by_ref(pool: &PgPool, provider_ref: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT tenant_id FROM billing_directory WHERE provider_ref = $1",
        provider_ref
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn invoice_by_ref(tx: &mut TenantTx, provider_ref: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM subscription_invoices WHERE provider_ref = $1",
        provider_ref
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Donos ativos do salão (recebem os avisos de cobrança).
pub async fn owners(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM users WHERE role = 'owner' AND deleted_at IS NULL")
            .fetch_all(tx.conn())
            .await?,
    )
}

/// Fim do teste gravado no salão.
pub async fn trial_ends_at(tx: &mut TenantTx) -> DbResult<Option<OffsetDateTime>> {
    Ok(sqlx::query_scalar!("SELECT trial_ends_at FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}
