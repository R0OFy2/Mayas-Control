//! Notas fiscais (FN-11) e exportação contábil (FN-10).

use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};
use mayas_domain::fiscal::FiscalSettings;

pub async fn settings(tx: &mut TenantTx) -> DbResult<FiscalSettings> {
    let v = sqlx::query_scalar!(
        r#"SELECT fiscal_settings AS "s: Json<FiscalSettings>" FROM tenants WHERE id = $1"#,
        tx.tenant().into_uuid()
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(v.0)
}

pub async fn set_settings(tx: &mut TenantTx, s: &FiscalSettings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET fiscal_settings = $2 WHERE id = $1",
        tx.tenant().into_uuid(),
        Json(s) as _
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Próximo número da série, com trava para duas emissões ao mesmo tempo.
pub async fn next_number(tx: &mut TenantTx, kind: &str, series: &str, env: &str) -> DbResult<i32> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::text || $2 || $3 || $4, 0))",
        t.to_string(),
        kind,
        series,
        env
    )
    .execute(tx.conn())
    .await?;
    Ok(sqlx::query_scalar!(
        r#"SELECT (coalesce(max(number), 0) + 1)::int AS "n!" FROM fiscal_documents
           WHERE kind = $1 AND series = $2 AND environment = $3"#,
        kind,
        series,
        env
    )
    .fetch_one(tx.conn())
    .await?)
}

pub struct NewDoc<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub order_id: Option<Uuid>,
    pub series: &'a str,
    pub amount_cents: i64,
    pub tax_cents: i64,
    pub payload: &'a serde_json::Value,
    pub reissue_of: Option<Uuid>,
    pub environment: &'a str,
    pub created_by: Option<Uuid>,
}

pub async fn insert_doc(tx: &mut TenantTx, d: &NewDoc<'_>) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO fiscal_documents (tenant_id, id, kind, order_id, series, amount_cents, tax_cents, payload,
             reissue_of, environment, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        t,
        d.id,
        d.kind,
        d.order_id,
        d.series,
        d.amount_cents,
        d.tax_cents,
        d.payload,
        d.reissue_of,
        d.environment,
        d.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Doc {
    pub id: Uuid,
    /// `nfse`, `nfce` ou `nfe`.
    pub kind: String,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    pub series: String,
    pub number: Option<i32>,
    /// `processing`, `authorized`, `rejected` ou `cancelled`.
    pub status: String,
    pub amount_cents: i64,
    pub tax_cents: i64,
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
    pub access_key: Option<String>,
    pub protocol: Option<String>,
    pub verify_code: Option<String>,
    pub error: Option<String>,
    pub cancel_reason: Option<String>,
    pub reissue_of: Option<Uuid>,
    pub environment: String,
    pub attempts: i32,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub issued_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cancelled_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Default)]
pub struct DocFilter {
    pub id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub status: Option<String>,
    pub kind: Option<String>,
    pub from: Option<Date>,
    pub to: Option<Date>,
}

pub async fn docs(tx: &mut TenantTx, f: &DocFilter) -> DbResult<Vec<Doc>> {
    Ok(sqlx::query_as!(
        Doc,
        r#"SELECT d.id, d.kind, d.order_id, o.number::bigint AS "order_number?", d.series, d.number, d.status,
                  d.amount_cents, d.tax_cents, d.payload, d.access_key, d.protocol, d.verify_code, d.error,
                  d.cancel_reason, d.reissue_of, d.environment, d.attempts, u.full_name AS "created_by_name?",
                  d.issued_at, d.cancelled_at, d.created_at, d.version
           FROM fiscal_documents d
           LEFT JOIN orders o ON o.id = d.order_id
           LEFT JOIN users u ON u.id = d.created_by
           WHERE ($1::uuid IS NULL OR d.id = $1) AND ($2::uuid IS NULL OR d.order_id = $2)
             AND ($3::text IS NULL OR d.status = $3) AND ($4::text IS NULL OR d.kind = $4)
             AND ($5::date IS NULL OR d.created_at >= $5::date)
             AND ($6::date IS NULL OR d.created_at < $6::date + 1)
           ORDER BY d.created_at DESC
           LIMIT 1000"#,
        f.id,
        f.order_id,
        f.status,
        f.kind,
        f.from,
        f.to
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn lock_doc(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT status FROM fiscal_documents WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn xml(
    tx: &mut TenantTx,
    id: Uuid,
) -> DbResult<Option<(String, Option<i32>, Option<String>)>> {
    Ok(sqlx::query!(
        "SELECT kind, number, xml FROM fiscal_documents WHERE id = $1",
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.kind, r.number, r.xml)))
}

pub struct Authorized<'a> {
    pub number: i32,
    pub access_key: Option<&'a str>,
    pub protocol: &'a str,
    pub verify_code: &'a str,
    pub xml: &'a str,
}

pub async fn set_authorized(tx: &mut TenantTx, id: Uuid, a: &Authorized<'_>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE fiscal_documents SET status = 'authorized', number = $2, access_key = $3, protocol = $4,
                verify_code = $5, xml = $6, error = NULL, issued_at = now(), attempts = attempts + 1
         WHERE id = $1",
        id,
        a.number,
        a.access_key,
        a.protocol,
        a.verify_code,
        a.xml
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_failed(tx: &mut TenantTx, id: Uuid, rejected: bool, error: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE fiscal_documents SET status = CASE WHEN $2 THEN 'rejected' ELSE status END, error = $3,
                attempts = attempts + 1
         WHERE id = $1",
        id,
        rejected,
        error
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_cancelled(
    tx: &mut TenantTx,
    id: Uuid,
    reason: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE fiscal_documents SET status = 'cancelled', cancel_reason = $2, cancelled_at = now(), cancelled_by = $3
         WHERE id = $1",
        id,
        reason,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Notas ainda em processamento (para a rotina tentar de novo).
pub async fn processing(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM fiscal_documents WHERE status = 'processing' AND attempts < 10 ORDER BY created_at LIMIT 50"
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone)]
pub struct OrderLine {
    pub kind: String,
    pub description: String,
    pub qty_milli: i64,
    pub net_cents: i64,
}

#[derive(Debug, Clone)]
pub struct OrderFiscal {
    pub status: String,
    pub client_name: Option<String>,
    pub client_document: Option<String>,
    pub lines: Vec<OrderLine>,
}

pub async fn order_fiscal(tx: &mut TenantTx, order: Uuid) -> DbResult<Option<OrderFiscal>> {
    let Some(o) = sqlx::query!(
        r#"SELECT o.status, c.full_name AS "client_name?", c.document AS "client_document?"
           FROM orders o LEFT JOIN clients c ON c.id = o.client_id WHERE o.id = $1"#,
        order
    )
    .fetch_optional(tx.conn())
    .await?
    else {
        return Ok(None);
    };
    let lines = sqlx::query_as!(
        OrderLine,
        "SELECT kind, description, qty_milli, net_cents FROM order_items
         WHERE order_id = $1 AND net_cents > 0 ORDER BY sort_order, created_at",
        order
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(Some(OrderFiscal {
        status: o.status,
        client_name: o.client_name,
        client_document: o.client_document,
        lines,
    }))
}

// ---- Exportação contábil (FN-10) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LedgerRow {
    pub id: Uuid,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub settled_on: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub competence_on: Date,
    pub direction: String,
    pub kind: String,
    pub description: String,
    pub document: String,
    pub counterparty: String,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    pub account_name: Option<String>,
    pub account_code: Option<String>,
    pub category_name: Option<String>,
    pub category_code: Option<String>,
    pub method_name: Option<String>,
    pub order_number: Option<i64>,
}

/// Lançamentos baixados no período (regime de caixa), com os códigos do
/// plano de contas.
pub async fn ledger(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<LedgerRow>> {
    Ok(sqlx::query_as!(
        LedgerRow,
        r#"SELECT t.id, t.settled_on AS "settled_on!", t.competence_on, t.direction, t.kind, t.description,
                  t.document, t.counterparty, t.gross_cents, t.fee_cents, t.net_cents,
                  a.name AS "account_name?", a.ledger_code AS "account_code?", c.name AS "category_name?",
                  c.ledger_code AS "category_code?", m.name AS "method_name?", o.number::bigint AS "order_number?"
           FROM transactions t
           LEFT JOIN finance_accounts a ON a.id = t.account_id
           LEFT JOIN finance_categories c ON c.id = t.category_id
           LEFT JOIN payment_methods m ON m.id = t.method_id
           LEFT JOIN orders o ON o.id = t.order_id
           WHERE t.status = 'settled' AND t.settled_on BETWEEN $1 AND $2
           ORDER BY t.settled_on, t.created_at"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}
