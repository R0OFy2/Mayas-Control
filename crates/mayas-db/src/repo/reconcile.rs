//! Conciliação de extrato e da maquininha (FN-08).

use serde::Serialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[allow(clippy::too_many_arguments)]
pub async fn insert_import(
    tx: &mut TenantTx,
    id: Uuid,
    account: Uuid,
    kind: &str,
    format: &str,
    file_name: &str,
    first: Option<Date>,
    last: Option<Date>,
    by: Option<Uuid>,
) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO statement_imports (tenant_id, id, account_id, kind, format, file_name, first_on, last_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        t,
        id,
        account,
        kind,
        format,
        file_name,
        first,
        last,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub struct NewLine<'a> {
    pub id: Uuid,
    pub import_id: Uuid,
    pub account_id: Uuid,
    pub kind: &'a str,
    pub posted_on: Date,
    pub amount_cents: i64,
    pub description: &'a str,
    pub reference: &'a str,
    pub gross_cents: Option<i64>,
    pub fee_cents: Option<i64>,
    pub brand: &'a str,
    pub installment: Option<i32>,
    pub installments: Option<i32>,
}

/// Grava a linha; devolve `false` se o banco já tinha mandado a mesma
/// (mesmo identificador na mesma conta).
pub async fn insert_line(tx: &mut TenantTx, l: &NewLine<'_>) -> DbResult<bool> {
    let t = tx.tenant().into_uuid();
    let n = sqlx::query!(
        r#"INSERT INTO statement_lines (tenant_id, id, import_id, account_id, kind, posted_on, amount_cents, description,
               ref, gross_cents, fee_cents, brand, installment, installments)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
           ON CONFLICT (tenant_id, account_id, kind, ref) WHERE ref <> '' DO NOTHING"#,
        t,
        l.id,
        l.import_id,
        l.account_id,
        l.kind,
        l.posted_on,
        l.amount_cents,
        l.description,
        l.reference,
        l.gross_cents,
        l.fee_cents,
        l.brand,
        l.installment,
        l.installments
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Import {
    pub id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub kind: String,
    pub format: String,
    pub file_name: String,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub first_on: Option<Date>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub last_on: Option<Date>,
    pub lines: i64,
    pub pending: i64,
    pub matched: i64,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn imports(tx: &mut TenantTx, id: Option<Uuid>) -> DbResult<Vec<Import>> {
    Ok(sqlx::query_as!(
        Import,
        r#"SELECT i.id, i.account_id, a.name AS account_name, i.kind, i.format, i.file_name, i.first_on, i.last_on,
                  (SELECT count(*) FROM statement_lines l WHERE l.import_id = i.id) AS "lines!",
                  (SELECT count(*) FROM statement_lines l WHERE l.import_id = i.id AND l.status = 'pending') AS "pending!",
                  (SELECT count(*) FROM statement_lines l WHERE l.import_id = i.id AND l.status IN ('matched', 'created')) AS "matched!",
                  u.full_name AS "created_by_name?", i.created_at
           FROM statement_imports i
           JOIN finance_accounts a ON a.id = i.account_id
           LEFT JOIN users u ON u.id = i.created_by
           WHERE ($1::uuid IS NULL OR i.id = $1)
           ORDER BY i.created_at DESC LIMIT 100"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Line {
    pub id: Uuid,
    pub import_id: Uuid,
    pub account_id: Uuid,
    pub kind: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub posted_on: Date,
    pub amount_cents: i64,
    pub description: String,
    pub reference: String,
    pub gross_cents: Option<i64>,
    pub fee_cents: Option<i64>,
    pub brand: String,
    pub installment: Option<i32>,
    pub installments: Option<i32>,
    /// `pending`, `matched`, `ignored` ou `created`.
    pub status: String,
    pub transaction_id: Option<Uuid>,
    pub expected_fee_cents: Option<i64>,
    pub tx_description: Option<String>,
    pub tx_direction: Option<String>,
    pub tx_gross_cents: Option<i64>,
    pub tx_net_cents: Option<i64>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub tx_due_on: Option<Date>,
    pub tx_order_number: Option<i64>,
    pub matched_by_name: Option<String>,
    pub version: i64,
}

pub async fn lines(
    tx: &mut TenantTx,
    import: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<Line>> {
    Ok(sqlx::query_as!(
        Line,
        r#"SELECT l.id, l.import_id, l.account_id, l.kind, l.posted_on, l.amount_cents, l.description,
                  l.ref AS reference, l.gross_cents, l.fee_cents, l.brand, l.installment, l.installments, l.status,
                  l.transaction_id, l.expected_fee_cents,
                  t.description AS "tx_description?", t.direction AS "tx_direction?", t.gross_cents AS "tx_gross_cents?",
                  t.net_cents AS "tx_net_cents?", t.due_on AS "tx_due_on?", o.number::bigint AS "tx_order_number?",
                  u.full_name AS "matched_by_name?", l.version
           FROM statement_lines l
           LEFT JOIN transactions t ON t.id = l.transaction_id
           LEFT JOIN orders o ON o.id = t.order_id
           LEFT JOIN users u ON u.id = l.matched_by
           WHERE ($1::uuid IS NULL OR l.import_id = $1) AND ($2::uuid IS NULL OR l.id = $2)
           ORDER BY l.posted_on, l.amount_cents DESC
           LIMIT 5000"#,
        import,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Lançamento ainda sem par no extrato, candidato à conciliação.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Open {
    pub id: Uuid,
    pub direction: String,
    pub status: String,
    pub description: String,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    pub installment: i32,
    pub installments: i32,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: Date,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub settled_on: Option<Date>,
    pub method_kind: Option<String>,
    pub method_name: Option<String>,
    pub order_number: Option<i64>,
}

/// Lançamentos da conta (abertos ou baixados) entre as datas, ainda sem
/// linha de extrato. `cards` = só vendas no cartão (maquininha).
pub async fn open_items(
    tx: &mut TenantTx,
    account: Uuid,
    from: Date,
    to: Date,
    cards: bool,
) -> DbResult<Vec<Open>> {
    Ok(sqlx::query_as!(
        Open,
        r#"SELECT t.id, t.direction, t.status, t.description, t.gross_cents, t.fee_cents, t.net_cents, t.installment,
                  t.installments, t.due_on, t.settled_on, m.kind AS "method_kind?", m.name AS "method_name?",
                  o.number::bigint AS "order_number?"
           FROM transactions t
           LEFT JOIN payment_methods m ON m.id = t.method_id
           LEFT JOIN orders o ON o.id = t.order_id
           WHERE t.account_id = $1 AND t.status <> 'cancelled'
             AND coalesce(t.settled_on, t.due_on) BETWEEN $2 AND $3
             AND (NOT $4 OR m.kind IN ('debit', 'credit'))
             AND NOT EXISTS (SELECT 1 FROM statement_lines l WHERE l.transaction_id = t.id)
           ORDER BY coalesce(t.settled_on, t.due_on), t.created_at
           LIMIT 5000"#,
        account,
        from,
        to,
        cards
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn lock_line(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<(String, Option<Uuid>)>> {
    Ok(sqlx::query!(
        "SELECT status, transaction_id FROM statement_lines WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.status, r.transaction_id)))
}

pub async fn set_line(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    transaction: Option<Uuid>,
    expected_fee: Option<i64>,
    by: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE statement_lines SET status = $2, transaction_id = $3, expected_fee_cents = $4,
                matched_by = CASE WHEN $2 = 'pending' THEN NULL ELSE $5::uuid END,
                matched_at = CASE WHEN $2 = 'pending' THEN NULL ELSE now() END
         WHERE id = $1",
        id,
        status,
        transaction,
        expected_fee,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_reconciled(tx: &mut TenantTx, transaction: Uuid, on: bool) -> DbResult<()> {
    sqlx::query!(
        "UPDATE transactions SET reconciled_at = CASE WHEN $2 THEN now() END WHERE id = $1",
        transaction,
        on
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Divergence {
    pub line_id: Uuid,
    pub account_name: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub posted_on: Date,
    pub brand: String,
    pub installment: Option<i32>,
    pub installments: Option<i32>,
    pub method_name: Option<String>,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub expected_fee_cents: i64,
    pub diff_cents: i64,
    pub order_number: Option<i64>,
    pub reference: String,
}

/// Linhas da maquininha casadas cuja taxa cobrada difere da cadastrada.
pub async fn divergences(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<Divergence>> {
    Ok(sqlx::query_as!(
        Divergence,
        r#"SELECT l.id AS line_id, a.name AS account_name, l.posted_on, l.brand, l.installment, l.installments,
                  m.name AS "method_name?", coalesce(l.gross_cents, 0) AS "gross_cents!", coalesce(l.fee_cents, 0) AS "fee_cents!",
                  coalesce(l.expected_fee_cents, 0) AS "expected_fee_cents!",
                  (coalesce(l.fee_cents, 0) - coalesce(l.expected_fee_cents, 0)) AS "diff_cents!",
                  o.number::bigint AS "order_number?", l.ref AS reference
           FROM statement_lines l
           JOIN finance_accounts a ON a.id = l.account_id
           JOIN transactions t ON t.id = l.transaction_id
           LEFT JOIN payment_methods m ON m.id = t.method_id
           LEFT JOIN orders o ON o.id = t.order_id
           WHERE l.kind = 'acquirer' AND l.status = 'matched' AND l.posted_on BETWEEN $1 AND $2
             AND coalesce(l.fee_cents, 0) <> coalesce(l.expected_fee_cents, 0)
           ORDER BY l.posted_on, l.id"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}
