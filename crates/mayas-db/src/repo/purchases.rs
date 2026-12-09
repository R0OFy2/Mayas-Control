//! Fornecedores e compras (ES-04).

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---- Fornecedores ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Supplier {
    pub id: Uuid,
    pub name: String,
    pub document: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub contact: String,
    pub notes: String,
    pub active: bool,
    pub purchases: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(default)]
pub struct SupplierFields {
    pub name: String,
    pub document: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub contact: String,
    pub notes: String,
    pub active: bool,
}

impl Default for SupplierFields {
    fn default() -> Self {
        Self {
            name: String::new(),
            document: None,
            phone: None,
            email: None,
            contact: String::new(),
            notes: String::new(),
            active: true,
        }
    }
}

pub async fn suppliers(tx: &mut TenantTx) -> DbResult<Vec<Supplier>> {
    Ok(sqlx::query_as!(
        Supplier,
        r#"SELECT s.id, s.name, s.document, s.phone, s.email, s.contact, s.notes, s.active,
                  (SELECT count(*) FROM purchases p WHERE p.supplier_id = s.id AND p.status <> 'cancelled') AS "purchases!",
                  s.version
           FROM suppliers s WHERE s.deleted_at IS NULL ORDER BY s.active DESC, s.name"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn supplier(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Supplier>> {
    Ok(suppliers(tx).await?.into_iter().find(|s| s.id == id))
}

pub async fn insert_supplier(tx: &mut TenantTx, id: Uuid, f: &SupplierFields) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO suppliers (tenant_id, id, name, document, phone, email, contact, notes, active)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        tenant,
        id,
        f.name,
        f.document,
        f.phone,
        f.email,
        f.contact,
        f.notes,
        f.active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_supplier(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    f: &SupplierFields,
) -> DbResult<()> {
    let r = sqlx::query!(
        "UPDATE suppliers SET name = $3, document = $4, phone = $5, email = $6, contact = $7, notes = $8, active = $9
         WHERE id = $1 AND version = $2 AND deleted_at IS NULL",
        id,
        version,
        f.name,
        f.document,
        f.phone,
        f.email,
        f.contact,
        f.notes,
        f.active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    if r.rows_affected() == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub async fn delete_supplier(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE suppliers SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Compras ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Purchase {
    pub id: Uuid,
    pub number: i32,
    pub unit_id: Uuid,
    pub unit_name: String,
    pub supplier_id: Option<Uuid>,
    pub supplier_name: Option<String>,
    pub document: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub issued_on: Date,
    /// `draft`, `received` ou `cancelled`.
    pub status: String,
    pub items_cents: i64,
    pub freight_cents: i64,
    pub other_cents: i64,
    pub discount_cents: i64,
    pub total_cents: i64,
    pub update_cost: bool,
    pub notes: String,
    pub item_count: i64,
    /// Parcelas a pagar ainda em aberto e já pagas.
    pub open_cents: i64,
    pub paid_cents: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub received_at: Option<OffsetDateTime>,
    pub received_by_name: Option<String>,
    pub cancel_reason: Option<String>,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PurchaseFilter {
    pub status: Option<String>,
    pub supplier_id: Option<Uuid>,
    pub q: Option<String>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    #[serde(skip)]
    pub id: Option<Uuid>,
}

pub async fn list(tx: &mut TenantTx, f: &PurchaseFilter) -> DbResult<Vec<Purchase>> {
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        Purchase,
        r#"SELECT p.id, p.number, p.unit_id, un.name AS unit_name, p.supplier_id, s.name AS "supplier_name?", p.document,
                  p.issued_on, p.status, p.items_cents, p.freight_cents, p.other_cents, p.discount_cents, p.total_cents,
                  p.update_cost, p.notes,
                  (SELECT count(*) FROM purchase_items i WHERE i.purchase_id = p.id) AS "item_count!",
                  COALESCE((SELECT sum(t.gross_cents) FROM transactions t WHERE t.purchase_id = p.id AND t.status = 'open'), 0)::bigint AS "open_cents!",
                  COALESCE((SELECT sum(t.gross_cents) FROM transactions t WHERE t.purchase_id = p.id AND t.status = 'settled'), 0)::bigint AS "paid_cents!",
                  p.received_at, ru.full_name AS "received_by_name?", p.cancel_reason, cu.full_name AS "created_by_name?",
                  p.created_at, p.version
           FROM purchases p
           JOIN units un ON un.id = p.unit_id
           LEFT JOIN suppliers s ON s.id = p.supplier_id
           LEFT JOIN users ru ON ru.id = p.received_by
           LEFT JOIN users cu ON cu.id = p.created_by
           WHERE ($1::text IS NULL OR p.status = $1)
             AND ($2::uuid IS NULL OR p.supplier_id = $2)
             AND ($3::text IS NULL OR p.document ILIKE $3 OR s.name ILIKE $3 OR p.notes ILIKE $3
                  OR EXISTS (SELECT 1 FROM purchase_items i JOIN products pr ON pr.id = i.product_id
                             WHERE i.purchase_id = p.id AND pr.name ILIKE $3))
             AND ($4::date IS NULL OR p.issued_on >= $4)
             AND ($5::date IS NULL OR p.issued_on <= $5)
             AND ($6::uuid IS NULL OR p.id = $6)
           ORDER BY p.issued_on DESC, p.number DESC"#,
        f.status.as_deref().filter(|s| !s.is_empty()),
        f.supplier_id,
        q,
        f.from,
        f.to,
        f.id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Purchase>> {
    Ok(list(
        tx,
        &PurchaseFilter {
            id: Some(id),
            ..PurchaseFilter::default()
        },
    )
    .await?
    .into_iter()
    .next())
}

/// Trava a compra para mudar a situação.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT status FROM purchases WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(tx.conn())
            .await?,
    )
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PurchaseItem {
    pub id: Uuid,
    pub product_id: Uuid,
    pub product_name: String,
    pub measure: String,
    pub content_milli: i64,
    pub qty_milli: i64,
    pub unit_cost_cents: i64,
    pub extras_cents: i64,
    pub total_cents: i64,
    pub lot: String,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<Date>,
}

pub async fn items(tx: &mut TenantTx, purchase: Uuid) -> DbResult<Vec<PurchaseItem>> {
    Ok(sqlx::query_as!(
        PurchaseItem,
        r#"SELECT i.id, i.product_id, p.name AS product_name, p.measure, p.content_milli, i.qty_milli,
                  i.unit_cost_cents, i.extras_cents, i.total_cents, i.lot, i.expires_on
           FROM purchase_items i JOIN products p ON p.id = i.product_id
           WHERE i.purchase_id = $1 ORDER BY i.sort_order, i.created_at"#,
        purchase
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct Header<'a> {
    pub unit_id: Uuid,
    pub supplier_id: Option<Uuid>,
    pub document: &'a str,
    pub issued_on: Date,
    pub freight_cents: i64,
    pub other_cents: i64,
    pub discount_cents: i64,
    pub items_cents: i64,
    pub total_cents: i64,
    pub update_cost: bool,
    pub notes: &'a str,
}

pub async fn insert(tx: &mut TenantTx, id: Uuid, h: &Header<'_>, by: Option<Uuid>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO purchases (tenant_id, id, number, unit_id, supplier_id, document, issued_on, freight_cents,
               other_cents, discount_cents, items_cents, total_cents, update_cost, notes, created_by)
           VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM purchases), $3, $4, $5, $6, $7, $8, $9, $10, $11,
                   $12, $13, $14)"#,
        tenant,
        id,
        h.unit_id,
        h.supplier_id,
        h.document,
        h.issued_on,
        h.freight_cents,
        h.other_cents,
        h.discount_cents,
        h.items_cents,
        h.total_cents,
        h.update_cost,
        h.notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update(tx: &mut TenantTx, id: Uuid, version: i64, h: &Header<'_>) -> DbResult<()> {
    let r = sqlx::query!(
        r#"UPDATE purchases SET unit_id = $3, supplier_id = $4, document = $5, issued_on = $6, freight_cents = $7,
               other_cents = $8, discount_cents = $9, items_cents = $10, total_cents = $11, update_cost = $12, notes = $13
           WHERE id = $1 AND version = $2 AND status = 'draft'"#,
        id,
        version,
        h.unit_id,
        h.supplier_id,
        h.document,
        h.issued_on,
        h.freight_cents,
        h.other_cents,
        h.discount_cents,
        h.items_cents,
        h.total_cents,
        h.update_cost,
        h.notes
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    if r.rows_affected() == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub struct NewItem<'a> {
    pub product_id: Uuid,
    pub qty_milli: i64,
    pub unit_cost_cents: i64,
    pub extras_cents: i64,
    pub total_cents: i64,
    pub lot: &'a str,
    pub expires_on: Option<Date>,
}

/// Troca todos os itens (rascunho).
pub async fn replace_items(
    tx: &mut TenantTx,
    purchase: Uuid,
    items: &[NewItem<'_>],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM purchase_items WHERE purchase_id = $1",
        purchase
    )
    .execute(tx.conn())
    .await?;
    for (ix, it) in items.iter().enumerate() {
        sqlx::query!(
            r#"INSERT INTO purchase_items (tenant_id, id, purchase_id, product_id, qty_milli, unit_cost_cents,
                   extras_cents, total_cents, lot, expires_on, sort_order)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
            tenant,
            Uuid::now_v7(),
            purchase,
            it.product_id,
            it.qty_milli,
            it.unit_cost_cents,
            it.extras_cents,
            it.total_cents,
            it.lot,
            it.expires_on,
            i32::try_from(ix).unwrap_or(0)
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

pub async fn mark_received(tx: &mut TenantTx, id: Uuid, by: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE purchases SET status = 'received', received_at = now(), received_by = $2 WHERE id = $1",
        id,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn mark_cancelled(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE purchases SET status = 'cancelled', cancel_reason = $2 WHERE id = $1",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Lançamentos da compra no financeiro: (id, situação).
pub async fn payables(tx: &mut TenantTx, purchase: Uuid) -> DbResult<Vec<(Uuid, String)>> {
    Ok(sqlx::query!(
        "SELECT id, status FROM transactions WHERE purchase_id = $1 ORDER BY due_on",
        purchase
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.status))
    .collect())
}

pub async fn link_payable(tx: &mut TenantTx, txn: Uuid, purchase: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE transactions SET purchase_id = $2 WHERE id = $1",
        txn,
        purchase
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
