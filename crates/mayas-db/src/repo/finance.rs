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
    /// `sale`, `entry`, `advance`, `transfer`, `supply`, `bleed` ou `adjust`.
    pub kind: &'a str,
    pub counterparty: &'a str,
    pub notes: &'a str,
    pub document: &'a str,
    pub recurrence_id: Option<Uuid>,
    pub transfer_id: Option<Uuid>,
    pub cash_session_id: Option<Uuid>,
}

pub async fn insert_transaction(tx: &mut TenantTx, t: &NewTransaction<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO transactions (tenant_id, id, unit_id, direction, status, description, category_id, account_id,
               method_id, gross_cents, fee_cents, net_cents, due_on, competence_on, settled_on, order_id, payment_id,
               installment, installments, client_id, professional_id, created_by, kind, counterparty, notes, document,
               recurrence_id, transfer_id, cash_session_id)
           VALUES ($1, $2, $3, $4, CASE WHEN $14::date IS NULL THEN 'open' ELSE 'settled' END, $5, $6, $7, $8, $9, $10,
                   $9::bigint - $10::bigint, $11, $12, $14, $13, $15, $16, $17, $18, $19, $20,
                   $21, $22, $23, $24, $25, $26, $27)"#,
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
        t.created_by,
        t.kind,
        t.counterparty,
        t.notes,
        t.document,
        t.recurrence_id,
        t.transfer_id,
        t.cash_session_id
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

// ---- Contas (FN-02) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Account {
    pub id: Uuid,
    pub unit_id: Option<Uuid>,
    pub name: String,
    /// `cash`, `bank`, `acquirer` ou `other`.
    pub kind: String,
    pub opening_cents: i64,
    pub active: bool,
    /// Saldo inicial + lançamentos baixados nesta conta.
    pub balance_cents: i64,
    /// A receber/pagar ainda em aberto com destino nesta conta.
    pub forecast_cents: i64,
    pub ledger_code: String,
    pub version: i64,
}

pub async fn accounts(tx: &mut TenantTx) -> DbResult<Vec<Account>> {
    Ok(sqlx::query_as!(
        Account,
        r#"SELECT a.id, a.unit_id, a.name, a.kind, a.opening_cents, a.active,
                  (a.opening_cents + coalesce((SELECT sum(CASE WHEN t.direction = 'in' THEN t.net_cents ELSE -t.net_cents END)
                      FROM transactions t WHERE t.account_id = a.id AND t.status = 'settled'), 0))::bigint AS "balance_cents!",
                  coalesce((SELECT sum(CASE WHEN t.direction = 'in' THEN t.net_cents ELSE -t.net_cents END)
                      FROM transactions t WHERE t.account_id = a.id AND t.status = 'open'), 0)::bigint AS "forecast_cents!",
                  a.ledger_code, a.version
           FROM finance_accounts a WHERE a.deleted_at IS NULL ORDER BY a.kind <> 'cash', lower(a.name)"#
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct AccountFields {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub opening_cents: i64,
    #[serde(default = "yes")]
    pub active: bool,
    /// Código da conta no plano de contas do contador.
    pub ledger_code: Option<String>,
}

const fn yes() -> bool {
    true
}

pub async fn insert_account(tx: &mut TenantTx, id: Uuid, f: &AccountFields) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO finance_accounts (tenant_id, id, name, kind, opening_cents, active, ledger_code) VALUES ($1, $2, $3, $4, $5, $6, coalesce($7, ''))",
        t,
        id,
        f.name.trim(),
        f.kind,
        f.opening_cents,
        f.active,
        f.ledger_code.as_deref().map(str::trim)
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_account(tx: &mut TenantTx, id: Uuid, f: &AccountFields) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE finance_accounts SET name = $2, kind = $3, opening_cents = $4, active = $5, ledger_code = coalesce($6, ledger_code)
         WHERE id = $1 AND deleted_at IS NULL",
        id,
        f.name.trim(),
        f.kind,
        f.opening_cents,
        f.active,
        f.ledger_code.as_deref().map(str::trim)
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Quantos lançamentos, formas e caixas usam a conta.
pub async fn account_usage(tx: &mut TenantTx, id: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT ((SELECT count(*) FROM transactions WHERE account_id = $1 AND status <> 'cancelled')
                 + (SELECT count(*) FROM payment_methods WHERE account_id = $1 AND deleted_at IS NULL)
                 + (SELECT count(*) FROM cash_sessions WHERE account_id = $1 AND status = 'open')) AS "n!""#,
        id
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn delete_account(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE finance_accounts SET deleted_at = now(), active = false WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Formas de pagamento (FN-02) ----

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct MethodFields {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    #[schema(value_type = Vec<Vec<i32>>)]
    pub fees: Vec<(u8, i32)>,
    #[serde(default)]
    pub settle_days: i32,
    #[serde(default = "one")]
    pub max_installments: i32,
    #[serde(default = "yes")]
    pub auto_settle: bool,
    pub account_id: Option<Uuid>,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub sort_order: i32,
}

const fn one() -> i32 {
    1
}

pub async fn insert_method(tx: &mut TenantTx, id: Uuid, f: &MethodFields) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO payment_methods (tenant_id, id, name, kind, fees, settle_days, max_installments, auto_settle,
               account_id, active, sort_order)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
        t,
        id,
        f.name.trim(),
        f.kind,
        Json(&f.fees) as _,
        f.settle_days,
        f.max_installments,
        f.auto_settle,
        f.account_id,
        f.active,
        f.sort_order
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_method(tx: &mut TenantTx, id: Uuid, f: &MethodFields) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE payment_methods SET name = $2, kind = $3, fees = $4, settle_days = $5, max_installments = $6,
               auto_settle = $7, account_id = $8, active = $9, sort_order = $10
           WHERE id = $1 AND deleted_at IS NULL"#,
        id,
        f.name.trim(),
        f.kind,
        Json(&f.fees) as _,
        f.settle_days,
        f.max_installments,
        f.auto_settle,
        f.account_id,
        f.active,
        f.sort_order
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub async fn delete_method(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE payment_methods SET deleted_at = now(), active = false WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Categorias (FN-02) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Category {
    pub id: Uuid,
    pub direction: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub system_key: Option<String>,
    pub active: bool,
    pub uses: i64,
    /// Linha da DRE: `revenue`, `deduction`, `cost`, `expense`, `other_in`, `other_out` ou `none`.
    pub dre_group: String,
    /// Despesa fixa (entra no ponto de equilíbrio).
    pub fixed: bool,
    pub ledger_code: String,
    pub version: i64,
}

pub async fn categories(tx: &mut TenantTx) -> DbResult<Vec<Category>> {
    Ok(sqlx::query_as!(
        Category,
        r#"SELECT c.id, c.direction, c.name, c.parent_id, c.system_key, c.active,
                  (SELECT count(*) FROM transactions t WHERE t.category_id = c.id AND t.status <> 'cancelled') AS "uses!",
                  c.dre_group, c.fixed, c.ledger_code, c.version
           FROM finance_categories c WHERE c.deleted_at IS NULL ORDER BY c.direction, lower(c.name)"#
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CategoryFields {
    pub direction: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    #[serde(default = "yes")]
    pub active: bool,
    pub dre_group: Option<String>,
    pub fixed: Option<bool>,
    pub ledger_code: Option<String>,
}

pub async fn insert_category(tx: &mut TenantTx, id: Uuid, f: &CategoryFields) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO finance_categories (tenant_id, id, direction, name, parent_id, active, dre_group, fixed, ledger_code)
         VALUES ($1, $2, $3, $4, $5, $6, coalesce($7, 'expense'), coalesce($8, false), coalesce($9, ''))",
        t,
        id,
        f.direction,
        f.name.trim(),
        f.parent_id,
        f.active,
        f.dre_group,
        f.fixed,
        f.ledger_code.as_deref().map(str::trim)
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Atualiza nome e situação (a direção não muda depois de criada).
pub async fn update_category(tx: &mut TenantTx, id: Uuid, f: &CategoryFields) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE finance_categories SET name = $2, parent_id = $3, active = $4, dre_group = coalesce($5, dre_group),
                fixed = coalesce($6, fixed), ledger_code = coalesce($7, ledger_code)
         WHERE id = $1 AND deleted_at IS NULL",
        id,
        f.name.trim(),
        f.parent_id,
        f.active,
        f.dre_group,
        f.fixed,
        f.ledger_code.as_deref().map(str::trim)
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub async fn category(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Category>> {
    Ok(sqlx::query_as!(
        Category,
        r#"SELECT c.id, c.direction, c.name, c.parent_id, c.system_key, c.active, 0::bigint AS "uses!",
                  c.dre_group, c.fixed, c.ledger_code, c.version
           FROM finance_categories c WHERE c.id = $1 AND c.deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn delete_category(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE finance_categories SET deleted_at = now(), active = false WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Lançamentos (FN-01, FN-03) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Entry {
    pub id: Uuid,
    pub kind: String,
    pub direction: String,
    pub status: String,
    pub description: String,
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub account_id: Option<Uuid>,
    pub account_name: Option<String>,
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
    pub order_number: Option<i64>,
    pub installment: i32,
    pub installments: i32,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub professional_id: Option<Uuid>,
    pub professional_name: Option<String>,
    pub counterparty: String,
    pub notes: String,
    pub document: String,
    pub recurrence_id: Option<Uuid>,
    pub transfer_id: Option<Uuid>,
    pub cash_session_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EntryFilter {
    /// `in` ou `out`.
    pub direction: Option<String>,
    /// `open`, `settled`, `cancelled` ou `overdue` (aberto e vencido).
    pub status: Option<String>,
    pub kind: Option<String>,
    /// Data usada no período: `due` (padrão), `competence` ou `settled`.
    pub date_field: Option<String>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    pub account_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub cash_session_id: Option<Uuid>,
    pub recurrence_id: Option<Uuid>,
    /// Busca na descrição, favorecido ou documento.
    pub q: Option<String>,
    pub limit: Option<i64>,
}

pub async fn entries(
    tx: &mut TenantTx,
    today: Date,
    f: &EntryFilter,
    id: Option<Uuid>,
) -> DbResult<Vec<Entry>> {
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        Entry,
        r#"SELECT t.id, t.kind, t.direction, t.status, t.description, t.category_id, c.name AS "category_name?",
                  t.account_id, a.name AS "account_name?", t.method_id, m.name AS "method_name?", t.gross_cents,
                  t.fee_cents, t.net_cents, t.due_on, t.competence_on, t.settled_on, t.order_id, o.number AS "order_number?",
                  t.installment, t.installments, t.client_id, cl.full_name AS "client_name?", t.professional_id,
                  p.display_name AS "professional_name?", t.counterparty, t.notes, t.document, t.recurrence_id,
                  t.transfer_id, t.cash_session_id, t.checked_at, u.full_name AS "created_by_name?", t.created_at, t.version
           FROM transactions t
           LEFT JOIN finance_categories c ON c.id = t.category_id
           LEFT JOIN finance_accounts a ON a.id = t.account_id
           LEFT JOIN payment_methods m ON m.id = t.method_id
           LEFT JOIN orders o ON o.id = t.order_id
           LEFT JOIN clients cl ON cl.id = t.client_id
           LEFT JOIN professionals p ON p.id = t.professional_id
           LEFT JOIN users u ON u.id = t.created_by
           WHERE ($1::uuid IS NULL OR t.id = $1)
             AND ($2::text IS NULL OR t.direction = $2)
             AND ($3::text IS NULL OR (CASE WHEN $3 = 'overdue' THEN t.status = 'open' AND t.due_on < $4
                                            ELSE t.status = $3 END))
             AND ($3::text IS NOT NULL OR t.status <> 'cancelled')
             AND ($5::text IS NULL OR t.kind = $5)
             AND ($7::date IS NULL OR (CASE $6 WHEN 'competence' THEN t.competence_on WHEN 'settled' THEN t.settled_on
                                            ELSE t.due_on END) >= $7)
             AND ($8::date IS NULL OR (CASE $6 WHEN 'competence' THEN t.competence_on WHEN 'settled' THEN t.settled_on
                                            ELSE t.due_on END) <= $8)
             AND ($9::uuid IS NULL OR t.account_id = $9)
             AND ($10::uuid IS NULL OR t.category_id = $10)
             AND ($11::uuid IS NULL OR t.professional_id = $11)
             AND ($12::uuid IS NULL OR t.cash_session_id = $12)
             AND ($13::uuid IS NULL OR t.recurrence_id = $13)
             AND ($14::text IS NULL OR t.description ILIKE $14 OR t.counterparty ILIKE $14 OR t.document ILIKE $14
                  OR cl.full_name ILIKE $14)
           ORDER BY (CASE $6 WHEN 'competence' THEN t.competence_on WHEN 'settled' THEN t.settled_on ELSE t.due_on END),
                    t.created_at, t.installment
           LIMIT $15"#,
        id,
        f.direction,
        f.status,
        today,
        f.kind,
        f.date_field.as_deref().unwrap_or("due"),
        f.from,
        f.to,
        f.account_id,
        f.category_id,
        f.professional_id,
        f.cash_session_id,
        f.recurrence_id,
        q,
        f.limit.unwrap_or(1000).clamp(1, 5000)
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn entry(tx: &mut TenantTx, today: Date, id: Uuid) -> DbResult<Option<Entry>> {
    let f = EntryFilter {
        status: None,
        ..EntryFilter::default()
    };
    let mut v = entries(tx, today, &f, Some(id)).await?;
    if v.is_empty() {
        // Também acha cancelados.
        let f = EntryFilter {
            status: Some("cancelled".into()),
            ..EntryFilter::default()
        };
        v = entries(tx, today, &f, Some(id)).await?;
    }
    Ok(v.pop())
}

#[derive(Debug, Clone)]
pub struct EntryEdit<'a> {
    pub description: &'a str,
    pub category_id: Option<Uuid>,
    pub account_id: Option<Uuid>,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub due_on: Date,
    pub competence_on: Date,
    pub counterparty: &'a str,
    pub notes: &'a str,
    pub document: &'a str,
    pub professional_id: Option<Uuid>,
}

pub async fn update_entry(
    tx: &mut TenantTx,
    id: Uuid,
    e: &EntryEdit<'_>,
    version: i64,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE transactions SET description = $2, category_id = $3, account_id = $4, gross_cents = $5, fee_cents = $6,
               net_cents = $5::bigint - $6::bigint, due_on = $7, competence_on = $8, counterparty = $9, notes = $10,
               document = $11, professional_id = $12
           WHERE id = $1 AND version = $13"#,
        id,
        e.description,
        e.category_id,
        e.account_id,
        e.gross_cents,
        e.fee_cents,
        e.due_on,
        e.competence_on,
        e.counterparty,
        e.notes,
        e.document,
        e.professional_id,
        version
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

/// Baixa (FN-01): marca como pago/recebido na data, na conta e com a taxa informadas.
pub async fn settle(
    tx: &mut TenantTx,
    id: Uuid,
    on: Date,
    account: Option<Uuid>,
    fee_cents: Option<i64>,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE transactions SET status = 'settled', settled_on = $2, account_id = coalesce($3, account_id),
               fee_cents = coalesce($4, fee_cents), net_cents = gross_cents - coalesce($4, fee_cents)
           WHERE id = $1 AND status = 'open'"#,
        id,
        on,
        account,
        fee_cents
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub async fn unsettle(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE transactions SET status = 'open', settled_on = NULL, checked_at = NULL, checked_by = NULL
         WHERE id = $1 AND status = 'settled'",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub async fn cancel_entry(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE transactions SET status = 'cancelled', settled_on = NULL WHERE id = $1 AND status <> 'cancelled'",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Conferência (FN-06): depois dela o lançamento só muda com permissão especial.
pub async fn check_entry(tx: &mut TenantTx, id: Uuid, by: Uuid, checked: bool) -> DbResult<()> {
    sqlx::query!(
        "UPDATE transactions SET checked_at = CASE WHEN $3 THEN now() END, checked_by = CASE WHEN $3 THEN $2::uuid END
         WHERE id = $1",
        id,
        by,
        checked
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Ids de "este e os próximos" de uma recorrência, a partir de um vencimento.
pub async fn recurrence_from(
    tx: &mut TenantTx,
    recurrence: Uuid,
    from: Date,
) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM transactions WHERE recurrence_id = $1 AND due_on >= $2 AND status = 'open' ORDER BY due_on",
        recurrence,
        from
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn transfer_pair(tx: &mut TenantTx, transfer: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM transactions WHERE transfer_id = $1",
        transfer
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Summary {
    pub receivable_today_cents: i64,
    pub payable_today_cents: i64,
    pub overdue_receivable_cents: i64,
    pub overdue_payable_cents: i64,
    pub overdue_count: i64,
    /// Entradas e saídas baixadas no período pedido (sem transferências).
    pub period_in_cents: i64,
    pub period_out_cents: i64,
    pub period_fees_cents: i64,
}

pub async fn summary(tx: &mut TenantTx, today: Date, from: Date, to: Date) -> DbResult<Summary> {
    Ok(sqlx::query_as!(
        Summary,
        r#"SELECT
             coalesce(sum(net_cents) FILTER (WHERE status = 'open' AND direction = 'in' AND due_on = $1), 0)::bigint AS "receivable_today_cents!",
             coalesce(sum(net_cents) FILTER (WHERE status = 'open' AND direction = 'out' AND due_on = $1), 0)::bigint AS "payable_today_cents!",
             coalesce(sum(net_cents) FILTER (WHERE status = 'open' AND direction = 'in' AND due_on < $1), 0)::bigint AS "overdue_receivable_cents!",
             coalesce(sum(net_cents) FILTER (WHERE status = 'open' AND direction = 'out' AND due_on < $1), 0)::bigint AS "overdue_payable_cents!",
             count(*) FILTER (WHERE status = 'open' AND due_on < $1) AS "overdue_count!",
             coalesce(sum(gross_cents) FILTER (WHERE status = 'settled' AND direction = 'in' AND kind NOT IN ('transfer', 'supply', 'bleed')
                 AND settled_on BETWEEN $2 AND $3), 0)::bigint AS "period_in_cents!",
             coalesce(sum(gross_cents) FILTER (WHERE status = 'settled' AND direction = 'out' AND kind NOT IN ('transfer', 'supply', 'bleed')
                 AND settled_on BETWEEN $2 AND $3), 0)::bigint AS "period_out_cents!",
             coalesce(sum(fee_cents) FILTER (WHERE status = 'settled' AND settled_on BETWEEN $2 AND $3), 0)::bigint AS "period_fees_cents!"
           FROM transactions"#,
        today,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Baixa automática (forma com `auto_settle`) do que venceu até hoje.
pub async fn auto_settle_due(tx: &mut TenantTx, today: Date) -> DbResult<u64> {
    Ok(sqlx::query!(
        r#"UPDATE transactions t SET status = 'settled', settled_on = t.due_on
           FROM payment_methods m
           WHERE m.id = t.method_id AND m.auto_settle AND t.status = 'open' AND t.due_on <= $1 AND t.direction = 'in'"#,
        today
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

// ---- Regras ----

pub async fn rules(tx: &mut TenantTx) -> DbResult<mayas_domain::finance::FinanceRules> {
    let v = sqlx::query_scalar!(
        r#"SELECT finance_settings AS "s: Json<mayas_domain::finance::FinanceRules>" FROM tenants"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(v.0)
}

pub async fn set_rules(tx: &mut TenantTx, r: &mayas_domain::finance::FinanceRules) -> DbResult<()> {
    sqlx::query!("UPDATE tenants SET finance_settings = $1", Json(r) as _)
        .execute(tx.conn())
        .await?;
    Ok(())
}

pub async fn pix_key(tx: &mut TenantTx) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar!("SELECT pix_key FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}

pub async fn set_pix_key(tx: &mut TenantTx, key: Option<&str>) -> DbResult<()> {
    sqlx::query!("UPDATE tenants SET pix_key = $1", key)
        .execute(tx.conn())
        .await?;
    Ok(())
}
