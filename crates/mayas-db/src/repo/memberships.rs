//! Assinaturas recorrentes de clientes (PC-04): planos, assinaturas, faturas
//! mensais e uso das sessões incluídas.

use mayas_domain::membership::PlanItem;
use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Plan {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub price_cents: i64,
    #[schema(value_type = Vec<Object>)]
    pub items: Json<Vec<PlanItem>>,
    pub service_discount_bp: i32,
    pub product_discount_bp: i32,
    pub active: bool,
    /// Assinaturas vivas (não canceladas).
    pub members: i64,
    pub version: i64,
}

pub async fn plans(tx: &mut TenantTx, active_only: bool) -> DbResult<Vec<Plan>> {
    Ok(sqlx::query_as!(
        Plan,
        r#"SELECT p.id, p.name, p.description, p.price_cents, p.items AS "items: Json<Vec<PlanItem>>",
                  p.service_discount_bp, p.product_discount_bp, p.active,
                  (SELECT count(*) FROM memberships m WHERE m.plan_id = p.id AND m.status <> 'cancelled') AS "members!",
                  p.version
           FROM membership_plans p
           WHERE ($1 = false OR p.active)
           ORDER BY p.active DESC, p.name"#,
        active_only
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn plan(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Plan>> {
    Ok(sqlx::query_as!(
        Plan,
        r#"SELECT p.id, p.name, p.description, p.price_cents, p.items AS "items: Json<Vec<PlanItem>>",
                  p.service_discount_bp, p.product_discount_bp, p.active,
                  (SELECT count(*) FROM memberships m WHERE m.plan_id = p.id AND m.status <> 'cancelled') AS "members!",
                  p.version
           FROM membership_plans p WHERE p.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub struct PlanFields<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub price_cents: i64,
    pub items: &'a [PlanItem],
    pub service_discount_bp: i32,
    pub product_discount_bp: i32,
    pub active: bool,
}

pub async fn insert_plan(tx: &mut TenantTx, id: Uuid, f: &PlanFields<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO membership_plans (tenant_id, id, name, description, price_cents, items,
                service_discount_bp, product_discount_bp, active)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        tenant,
        id,
        f.name,
        f.description,
        f.price_cents,
        Json(f.items) as Json<&[PlanItem]>,
        f.service_discount_bp,
        f.product_discount_bp,
        f.active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Atualiza com controle de versão; `false` se outra pessoa mudou antes.
pub async fn update_plan(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    f: &PlanFields<'_>,
) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE membership_plans SET name = $3, description = $4, price_cents = $5, items = $6,
                service_discount_bp = $7, product_discount_bp = $8, active = $9
         WHERE id = $1 AND version = $2",
        id,
        version,
        f.name,
        f.description,
        f.price_cents,
        Json(f.items) as Json<&[PlanItem]>,
        f.service_discount_bp,
        f.product_discount_bp,
        f.active
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Membership {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub client_phone: Option<String>,
    pub plan_id: Uuid,
    pub name: String,
    pub price_cents: i64,
    #[schema(value_type = Vec<Object>)]
    pub items: Json<Vec<PlanItem>>,
    pub service_discount_bp: i32,
    pub product_discount_bp: i32,
    /// pending, active, past_due ou cancelled.
    pub status: String,
    /// pix ou card.
    pub method: String,
    #[serde(skip)]
    pub card_token: Option<String>,
    pub card_last4: Option<String>,
    pub anchor_day: i32,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub period_from: Option<Date>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub period_to: Option<Date>,
    pub cancel_at_period_end: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Membership>> {
    Ok(
        sqlx::query_as!(Membership, r#"SELECT m.id, m.client_id, c.full_name AS client_name, c.phone AS client_phone, m.plan_id, m.name,
                      m.price_cents, m.items AS "items: Json<Vec<PlanItem>>", m.service_discount_bp,
                      m.product_discount_bp, m.status, m.method, m.card_token, m.card_last4, m.anchor_day,
                      m.period_from, m.period_to, m.cancel_at_period_end, m.cancelled_at, m.cancel_reason,
                      m.created_at, m.version
               FROM memberships m JOIN clients c ON c.id = m.client_id WHERE m.id = $1"#, id)
            .fetch_optional(tx.conn())
            .await?,
    )
}

/// Trava a assinatura para mudar status ou período.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!("SELECT id FROM memberships WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(tx.conn())
        .await?;
    Ok(())
}

pub async fn of_client(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<Membership>> {
    Ok(sqlx::query_as!(
        Membership,
        r#"SELECT m.id, m.client_id, c.full_name AS client_name, c.phone AS client_phone, m.plan_id, m.name,
                      m.price_cents, m.items AS "items: Json<Vec<PlanItem>>", m.service_discount_bp,
                      m.product_discount_bp, m.status, m.method, m.card_token, m.card_last4, m.anchor_day,
                      m.period_from, m.period_to, m.cancel_at_period_end, m.cancelled_at, m.cancel_reason,
                      m.created_at, m.version
               FROM memberships m JOIN clients c ON c.id = m.client_id WHERE m.client_id = $1 ORDER BY (m.status = 'cancelled'), m.created_at DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn list(tx: &mut TenantTx, status: Option<&str>) -> DbResult<Vec<Membership>> {
    Ok(sqlx::query_as!(
        Membership,
        r#"SELECT m.id, m.client_id, c.full_name AS client_name, c.phone AS client_phone, m.plan_id, m.name,
                      m.price_cents, m.items AS "items: Json<Vec<PlanItem>>", m.service_discount_bp,
                      m.product_discount_bp, m.status, m.method, m.card_token, m.card_last4, m.anchor_day,
                      m.period_from, m.period_to, m.cancel_at_period_end, m.cancelled_at, m.cancel_reason,
                      m.created_at, m.version
               FROM memberships m JOIN clients c ON c.id = m.client_id WHERE ($1::text IS NULL OR m.status = $1) ORDER BY (m.status = 'cancelled'), c.full_name"#,
        status
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct NewMembership<'a> {
    pub id: Uuid,
    pub client_id: Uuid,
    pub plan: &'a Plan,
    pub method: &'a str,
    pub anchor_day: i32,
    pub seller_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
}

pub async fn insert(tx: &mut TenantTx, m: &NewMembership<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO memberships (tenant_id, id, client_id, plan_id, name, price_cents, items,
                service_discount_bp, product_discount_bp, method, anchor_day, seller_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        tenant,
        m.id,
        m.client_id,
        m.plan.id,
        m.plan.name,
        m.plan.price_cents,
        Json(&m.plan.items.0) as Json<&Vec<PlanItem>>,
        m.plan.service_discount_bp,
        m.plan.product_discount_bp,
        m.method,
        m.anchor_day,
        m.seller_id,
        m.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn set_card(tx: &mut TenantTx, id: Uuid, token: &str, last4: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET method = 'card', card_token = $2, card_last4 = $3 WHERE id = $1",
        id,
        token,
        last4
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_method(tx: &mut TenantTx, id: Uuid, method: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET method = $2 WHERE id = $1",
        id,
        method
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_period(tx: &mut TenantTx, id: Uuid, from: Date, to: Date) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET period_from = $2, period_to = $3 WHERE id = $1",
        id,
        from,
        to
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_status(tx: &mut TenantTx, id: Uuid, status: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET status = $2 WHERE id = $1",
        id,
        status
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_cancel_at_end(tx: &mut TenantTx, id: Uuid, on: bool) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET cancel_at_period_end = $2 WHERE id = $1",
        id,
        on
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE memberships SET status = 'cancelled', cancelled_at = now(), cancel_reason = $2
         WHERE id = $1 AND status <> 'cancelled'",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE membership_invoices SET status = 'void', next_attempt_at = NULL
         WHERE membership_id = $1 AND status = 'pending'",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Assinaturas vivas cujo período acabou antes de `today` (renovar).
pub async fn due_renewals(tx: &mut TenantTx, today: Date) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM memberships WHERE status IN ('active', 'past_due') AND period_to < $1",
        today
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Faturas ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Invoice {
    pub id: Uuid,
    pub membership_id: Uuid,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_from: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub period_to: Date,
    pub amount_cents: i64,
    pub method: String,
    /// pending, paid ou void.
    pub status: String,
    pub attempts: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub next_attempt_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub pix_charge_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub paid_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn invoices(tx: &mut TenantTx, membership: Uuid) -> DbResult<Vec<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        "SELECT id, membership_id, period_from, period_to, amount_cents, method, status, attempts,
                next_attempt_at, last_error, pix_charge_id, paid_at, created_at
         FROM membership_invoices WHERE membership_id = $1 ORDER BY period_from DESC",
        membership
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn invoice(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        "SELECT id, membership_id, period_from, period_to, amount_cents, method, status, attempts,
                next_attempt_at, last_error, pix_charge_id, paid_at, created_at
         FROM membership_invoices WHERE id = $1",
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn invoice_by_charge(tx: &mut TenantTx, charge: Uuid) -> DbResult<Option<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        "SELECT id, membership_id, period_from, period_to, amount_cents, method, status, attempts,
                next_attempt_at, last_error, pix_charge_id, paid_at, created_at
         FROM membership_invoices WHERE pix_charge_id = $1",
        charge
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Fatura em aberto mais antiga da assinatura.
pub async fn open_invoice(tx: &mut TenantTx, membership: Uuid) -> DbResult<Option<Invoice>> {
    Ok(sqlx::query_as!(
        Invoice,
        "SELECT id, membership_id, period_from, period_to, amount_cents, method, status, attempts,
                next_attempt_at, last_error, pix_charge_id, paid_at, created_at
         FROM membership_invoices WHERE membership_id = $1 AND status = 'pending'
         ORDER BY period_from LIMIT 1",
        membership
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Cria a fatura do período (uma só por período). `false` se já existia.
pub async fn insert_invoice(
    tx: &mut TenantTx,
    id: Uuid,
    membership: Uuid,
    from: Date,
    to: Date,
    amount_cents: i64,
    method: &str,
) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    let n = sqlx::query!(
        "INSERT INTO membership_invoices (tenant_id, id, membership_id, period_from, period_to,
                amount_cents, method, next_attempt_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, now())
         ON CONFLICT (tenant_id, membership_id, period_from) DO NOTHING",
        tenant,
        id,
        membership,
        from,
        to,
        amount_cents,
        method
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Faturas de cartão com tentativa vencida.
pub async fn card_attempts_due(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT i.id FROM membership_invoices i JOIN memberships m ON m.id = i.membership_id
         WHERE i.status = 'pending' AND i.method = 'card' AND i.next_attempt_at <= now()
           AND m.status <> 'cancelled' AND m.card_token IS NOT NULL"
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Faturas em aberto com os dias de atraso (desde o início do período).
pub async fn overdue(tx: &mut TenantTx, today: Date) -> DbResult<Vec<(Uuid, Uuid, i64)>> {
    Ok(sqlx::query!(
        r#"SELECT i.id, i.membership_id, ($1::date - i.period_from)::bigint AS "days!"
           FROM membership_invoices i JOIN memberships m ON m.id = i.membership_id
           WHERE i.status = 'pending' AND m.status <> 'cancelled' AND i.period_from < $1"#,
        today
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.membership_id, r.days))
    .collect())
}

pub async fn record_failure(
    tx: &mut TenantTx,
    id: Uuid,
    error: &str,
    next: Option<OffsetDateTime>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE membership_invoices SET attempts = attempts + 1, last_error = $2, next_attempt_at = $3
         WHERE id = $1",
        id,
        error,
        next
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_pix(tx: &mut TenantTx, id: Uuid, charge: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE membership_invoices SET pix_charge_id = $2, method = 'pix', next_attempt_at = NULL WHERE id = $1",
        id,
        charge
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Marca paga (só se pendente). `false` se já estava paga ou anulada.
pub async fn mark_paid(
    tx: &mut TenantTx,
    id: Uuid,
    method: &str,
    provider_ref: Option<&str>,
    transaction: Uuid,
) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE membership_invoices SET status = 'paid', paid_at = now(), method = $2, provider_ref = $3,
                transaction_id = $4, next_attempt_at = NULL, attempts = attempts + 1
         WHERE id = $1 AND status = 'pending'",
        id,
        method,
        provider_ref,
        transaction
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

// ---- Uso ----

/// Sessões já usadas no período, por serviço.
pub async fn used(
    tx: &mut TenantTx,
    membership: Uuid,
    period_from: Date,
) -> DbResult<Vec<(Uuid, i64)>> {
    Ok(sqlx::query!(
        r#"SELECT u.service_id, coalesce(sum(u.qty), 0)::bigint AS "n!"
           FROM membership_uses u
           JOIN order_items oi ON oi.id = u.order_item_id
           JOIN orders o ON o.id = oi.order_id
           WHERE u.membership_id = $1 AND u.period_from = $2 AND o.status <> 'cancelled'
           GROUP BY u.service_id"#,
        membership,
        period_from
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.service_id, r.n))
    .collect())
}

pub async fn insert_use(
    tx: &mut TenantTx,
    membership: Uuid,
    order_item: Uuid,
    service: Uuid,
    period_from: Date,
    qty: i32,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO membership_uses (tenant_id, id, membership_id, order_item_id, service_id, period_from, qty)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (tenant_id, order_item_id) DO UPDATE SET qty = EXCLUDED.qty, service_id = EXCLUDED.service_id",
        tenant,
        Uuid::now_v7(),
        membership,
        order_item,
        service,
        period_from,
        qty
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn delete_use(tx: &mut TenantTx, order_item: Uuid) -> DbResult<()> {
    sqlx::query!(
        "DELETE FROM membership_uses WHERE order_item_id = $1",
        order_item
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Assinatura usada por uma linha de comanda.
pub async fn use_of_item(tx: &mut TenantTx, order_item: Uuid) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT membership_id FROM membership_uses WHERE order_item_id = $1",
        order_item
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Números do programa para a tela.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Numbers {
    pub active: i64,
    pub past_due: i64,
    /// Receita recorrente mensal das ativas.
    pub mrr_cents: i64,
    /// Recebido no mês corrente.
    pub paid_month_cents: i64,
}

pub async fn numbers(tx: &mut TenantTx, month_start: Date) -> DbResult<Numbers> {
    let r = sqlx::query!(
        r#"SELECT count(*) FILTER (WHERE status = 'active') AS "active!",
                  count(*) FILTER (WHERE status = 'past_due') AS "past_due!",
                  coalesce(sum(price_cents) FILTER (WHERE status = 'active'), 0)::bigint AS "mrr!",
                  (SELECT coalesce(sum(amount_cents), 0)::bigint FROM membership_invoices
                    WHERE status = 'paid' AND paid_at >= $1::date) AS "paid!"
           FROM memberships"#,
        month_start
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(Numbers {
        active: r.active,
        past_due: r.past_due,
        mrr_cents: r.mrr,
        paid_month_cents: r.paid,
    })
}
