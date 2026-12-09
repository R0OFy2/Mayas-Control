//! Financeiro: contas, formas de pagamento, categorias e transações.

use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PaymentMethod {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    /// Faixas `[parcelas, pontos-base]`.
    #[schema(value_type = Vec<Vec<i32>>)]
    pub fees: Json<Vec<(u8, i32)>>,
    pub settle_days: i32,
    pub max_installments: i32,
    pub auto_settle: bool,
    pub account_id: Option<Uuid>,
    pub active: bool,
    pub sort_order: i32,
    pub version: i64,
}

pub async fn payment_methods(tx: &mut TenantTx, active_only: bool) -> DbResult<Vec<PaymentMethod>> {
    Ok(sqlx::query_as!(
        PaymentMethod,
        r#"SELECT id, name, kind, fees AS "fees: Json<Vec<(u8, i32)>>", settle_days, max_installments, auto_settle,
                  account_id, active, sort_order, version
           FROM payment_methods WHERE deleted_at IS NULL AND (NOT $1 OR active)
           ORDER BY sort_order, lower(name)"#,
        active_only
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn payment_method(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<PaymentMethod>> {
    Ok(sqlx::query_as!(
        PaymentMethod,
        r#"SELECT id, name, kind, fees AS "fees: Json<Vec<(u8, i32)>>", settle_days, max_installments, auto_settle,
                  account_id, active, sort_order, version
           FROM payment_methods WHERE id = $1 AND deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Categoria usada pelo sistema (`sales`, `tips`, `commissions`...).
pub async fn category_by_key(tx: &mut TenantTx, key: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM finance_categories WHERE system_key = $1 AND deleted_at IS NULL",
        key
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Cria os cadastros financeiros padrão (idempotente).
pub async fn seed(tx: &mut TenantTx) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!("SELECT mayas_seed_finance($1)", t)
        .execute(tx.conn())
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewTransaction<'a> {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub direction: &'a str,
    pub description: &'a str,
    pub category_id: Option<Uuid>,
    pub account_id: Option<Uuid>,
    pub method_id: Option<Uuid>,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub due_on: Date,
    pub competence_on: Date,
    pub settled_on: Option<Date>,
    pub order_id: Option<Uuid>,
    pub payment_id: Option<Uuid>,
    pub installment: i32,
    pub installments: i32,
    pub client_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
}

pub async fn insert_transaction(tx: &mut TenantTx, t: &NewTransaction<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO transactions (tenant_id, id, unit_id, direction, status, description, category_id, account_id,
               method_id, gross_cents, fee_cents, net_cents, due_on, competence_on, settled_on, order_id, payment_id,
               installment, installments, client_id, professional_id, created_by)
           VALUES ($1, $2, $3, $4, CASE WHEN $14::date IS NULL THEN 'open' ELSE 'settled' END, $5, $6, $7, $8, $9, $10,
                   $9::bigint - $10::bigint, $11, $12, $14, $13, $15, $16, $17, $18, $19, $20)"#,
        tenant,
        t.id,
        t.unit_id,
        t.direction,
        t.description,
        t.category_id,
        t.account_id,
        t.method_id,
        t.gross_cents,
        t.fee_cents,
        t.due_on,
        t.competence_on,
        t.order_id,
        t.settled_on,
        t.payment_id,
        t.installment,
        t.installments,
        t.client_id,
        t.professional_id,
        t.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Transaction {
    pub id: Uuid,
    pub direction: String,
    pub status: String,
    pub description: String,
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub account_id: Option<Uuid>,
    pub method_id: Option<Uuid>,
    pub method_name: Option<String>,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub competence_on: Date,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub settled_on: Option<Date>,
    pub order_id: Option<Uuid>,
    pub installment: i32,
    pub installments: i32,
    pub client_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn order_transactions(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<Transaction>> {
    Ok(sqlx::query_as!(
        Transaction,
        r#"SELECT t.id, t.direction, t.status, t.description, t.category_id, c.name AS "category_name?", t.account_id,
                  t.method_id, m.name AS "method_name?", t.gross_cents, t.fee_cents, t.net_cents, t.due_on,
                  t.competence_on, t.settled_on, t.order_id, t.installment, t.installments, t.client_id, t.created_at
           FROM transactions t
           LEFT JOIN finance_categories c ON c.id = t.category_id
           LEFT JOIN payment_methods m ON m.id = t.method_id
           WHERE t.order_id = $1 ORDER BY t.created_at, t.installment"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Cancela as transações de uma comanda reaberta (ficam no histórico).
pub async fn cancel_order_transactions(tx: &mut TenantTx, order: Uuid) -> DbResult<u64> {
    Ok(sqlx::query!(
        "UPDATE transactions SET status = 'cancelled', settled_on = NULL WHERE order_id = $1 AND status <> 'cancelled'",
        order
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}
