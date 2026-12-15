//! Estoque: movimentos com origem e saldo por unidade (ES-01).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone)]
pub struct NewMovement<'a> {
    pub unit_id: Uuid,
    pub product_id: Uuid,
    /// Positivo entra, negativo sai (milésimos da unidade de consumo).
    pub qty_milli: i64,
    pub reason: &'a str,
    pub unit_cost_cents: i64,
    pub order_id: Option<Uuid>,
    pub order_item_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub notes: &'a str,
    pub created_by: Option<Uuid>,
}

/// Origem extra do movimento (compra, lote, transferência).
#[derive(Debug, Clone, Default)]
pub struct Extra<'a> {
    pub purchase_id: Option<Uuid>,
    pub lot: &'a str,
    pub expires_on: Option<time::Date>,
    pub transfer_id: Option<Uuid>,
    pub request_id: Option<Uuid>,
    pub inventory_id: Option<Uuid>,
}

/// Grava o movimento e atualiza o saldo na mesma transação.
pub async fn add(tx: &mut TenantTx, m: &NewMovement<'_>) -> DbResult<Uuid> {
    add_with(tx, m, &Extra::default()).await
}

pub async fn add_with(tx: &mut TenantTx, m: &NewMovement<'_>, x: &Extra<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO stock_movements (tenant_id, id, unit_id, product_id, qty_milli, reason, unit_cost_cents,
               order_id, order_item_id, professional_id, notes, created_by, purchase_id, lot, expires_on, transfer_id,
               request_id, inventory_id)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)"#,
        tenant,
        id,
        m.unit_id,
        m.product_id,
        m.qty_milli,
        m.reason,
        m.unit_cost_cents,
        m.order_id,
        m.order_item_id,
        m.professional_id,
        m.notes,
        m.created_by,
        x.purchase_id,
        x.lot,
        x.expires_on,
        x.transfer_id,
        x.request_id,
        x.inventory_id
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    sqlx::query!(
        r#"INSERT INTO stock_balances (tenant_id, unit_id, product_id, qty_milli) VALUES ($1, $2, $3, $4)
           ON CONFLICT (tenant_id, unit_id, product_id) DO UPDATE SET qty_milli = stock_balances.qty_milli + EXCLUDED.qty_milli"#,
        tenant,
        m.unit_id,
        m.product_id,
        m.qty_milli
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn balance(tx: &mut TenantTx, unit: Uuid, product: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT qty_milli FROM stock_balances WHERE unit_id = $1 AND product_id = $2",
        unit,
        product
    )
    .fetch_optional(tx.conn())
    .await?
    .unwrap_or(0))
}

/// Movimento de comanda ainda não estornado, por lote.
#[derive(Debug, Clone)]
pub struct OrderMovement {
    pub unit_id: Uuid,
    pub product_id: Uuid,
    pub qty_milli: i64,
    pub unit_cost_cents: i64,
    pub order_item_id: Option<Uuid>,
    pub lot: String,
    pub expires_on: Option<time::Date>,
}

/// Movimentos de uma comanda (para estornar ao reabrir), lote a lote.
pub async fn order_movements(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<OrderMovement>> {
    Ok(sqlx::query_as!(
        OrderMovement,
        r#"SELECT unit_id, product_id, sum(qty_milli)::bigint AS "qty_milli!", max(unit_cost_cents)::bigint AS "unit_cost_cents!",
                  order_item_id, lot, expires_on
           FROM stock_movements WHERE order_id = $1 GROUP BY unit_id, product_id, order_item_id, lot, expires_on
           HAVING sum(qty_milli) <> 0"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Saldo por lote do produto na unidade (só os que não zeraram).
pub async fn lot_balances(
    tx: &mut TenantTx,
    unit: Uuid,
    product: Uuid,
) -> DbResult<Vec<mayas_domain::stock::LotQty>> {
    let rows = sqlx::query!(
        r#"SELECT lot, expires_on, sum(qty_milli)::bigint AS "qty!" FROM stock_movements
           WHERE unit_id = $1 AND product_id = $2 GROUP BY lot, expires_on HAVING sum(qty_milli) <> 0"#,
        unit,
        product
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| mayas_domain::stock::LotQty {
            lot: r.lot,
            expires_on: r.expires_on,
            qty_milli: r.qty,
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LotRow {
    pub unit_id: Uuid,
    pub unit_name: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub measure: String,
    pub lot: String,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<time::Date>,
    pub qty_milli: i64,
    /// Custo do saldo do lote (custo atual da embalagem).
    pub value_cents: i64,
}

/// Lotes com saldo (com número ou validade), do que vence antes ao depois.
pub async fn lots(tx: &mut TenantTx, unit: Option<Uuid>) -> DbResult<Vec<LotRow>> {
    Ok(sqlx::query_as!(
        LotRow,
        r#"SELECT m.unit_id, un.name AS unit_name, m.product_id, p.name AS product_name, p.measure, m.lot, m.expires_on,
                  sum(m.qty_milli)::bigint AS "qty_milli!",
                  (greatest(sum(m.qty_milli), 0) * max(p.cost_cents) / max(p.content_milli))::bigint AS "value_cents!"
           FROM stock_movements m
           JOIN products p ON p.id = m.product_id AND p.deleted_at IS NULL
           JOIN units un ON un.id = m.unit_id
           WHERE (m.lot <> '' OR m.expires_on IS NOT NULL) AND ($1::uuid IS NULL OR m.unit_id = $1)
           GROUP BY m.unit_id, un.name, m.product_id, p.name, p.measure, m.lot, m.expires_on
           HAVING sum(m.qty_milli) > 0
           ORDER BY m.expires_on NULLS LAST, p.name, m.lot"#,
        unit
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Trava o saldo de um produto na unidade até o fim da transação.
pub async fn lock_balance(tx: &mut TenantTx, unit: Uuid, product: Uuid) -> DbResult<i64> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO stock_balances (tenant_id, unit_id, product_id, qty_milli) VALUES ($1, $2, $3, 0)
         ON CONFLICT (tenant_id, unit_id, product_id) DO NOTHING",
        tenant,
        unit,
        product
    )
    .execute(tx.conn())
    .await?;
    Ok(sqlx::query_scalar!(
        "SELECT qty_milli FROM stock_balances WHERE unit_id = $1 AND product_id = $2 FOR UPDATE",
        unit,
        product
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Saldo somado de todas as unidades (para o custo médio).
pub async fn total_balance(tx: &mut TenantTx, product: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(sum(qty_milli), 0)::bigint AS "q!" FROM stock_balances WHERE product_id = $1"#,
        product
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn set_cost(tx: &mut TenantTx, product: Uuid, cost_cents: i64) -> DbResult<()> {
    sqlx::query!(
        "UPDATE products SET cost_cents = $2 WHERE id = $1",
        product,
        cost_cents
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Posição ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Position {
    pub product_id: Uuid,
    pub name: String,
    pub brand_name: Option<String>,
    pub measure: String,
    pub content_milli: i64,
    pub cost_cents: i64,
    pub sale_price_cents: i64,
    pub min_stock_milli: i64,
    pub sellable: bool,
    pub for_use: bool,
    pub barcode: Option<String>,
    pub qty_milli: i64,
    /// Valor do saldo pelo custo.
    pub value_cents: i64,
    /// Última entrada por compra.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub last_purchase_at: Option<time::OffsetDateTime>,
    /// Consumo e vendas dos últimos 30 dias.
    pub out_30d_milli: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PositionFilter {
    pub unit_id: Option<Uuid>,
    pub q: Option<String>,
    /// `low` (abaixo do mínimo), `out` (zerado ou negativo), `use`, `sale`.
    pub only: Option<String>,
}

pub async fn positions(tx: &mut TenantTx, f: &PositionFilter) -> DbResult<Vec<Position>> {
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        Position,
        r#"SELECT p.id AS product_id, p.name, b.name AS "brand_name?", p.measure, p.content_milli, p.cost_cents,
                  p.sale_price_cents, p.min_stock_milli, p.sellable, p.for_use, p.barcode,
                  COALESCE(sb.qty, 0)::bigint AS "qty_milli!",
                  (greatest(COALESCE(sb.qty, 0), 0) * p.cost_cents / p.content_milli)::bigint AS "value_cents!",
                  (SELECT max(m.created_at) FROM stock_movements m WHERE m.product_id = p.id AND m.reason = 'purchase'
                     AND ($1::uuid IS NULL OR m.unit_id = $1)) AS last_purchase_at,
                  COALESCE((SELECT -sum(m.qty_milli) FROM stock_movements m WHERE m.product_id = p.id
                     AND m.reason IN ('sale', 'consumption', 'internal_sale') AND m.created_at > now() - interval '30 days'
                     AND ($1::uuid IS NULL OR m.unit_id = $1)), 0)::bigint AS "out_30d_milli!"
           FROM products p
           LEFT JOIN brands b ON b.id = p.brand_id
           LEFT JOIN (SELECT product_id, sum(qty_milli) AS qty FROM stock_balances
                      WHERE $1::uuid IS NULL OR unit_id = $1 GROUP BY product_id) sb ON sb.product_id = p.id
           WHERE p.deleted_at IS NULL AND p.active
             AND ($2::text IS NULL OR p.name ILIKE $2 OR p.barcode = trim(both '%' from $2)
                  OR p.sku ILIKE $2 OR b.name ILIKE $2)
             AND (CASE $3::text
                    WHEN 'low' THEN COALESCE(sb.qty, 0) < p.min_stock_milli
                    WHEN 'out' THEN COALESCE(sb.qty, 0) <= 0
                    WHEN 'use' THEN p.for_use
                    WHEN 'sale' THEN p.sellable
                    ELSE true END)
           ORDER BY p.name"#,
        f.unit_id,
        q,
        f.only.as_deref()
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Movimentos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Movement {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub unit_name: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub measure: String,
    pub qty_milli: i64,
    pub reason: String,
    pub unit_cost_cents: i64,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    pub purchase_id: Option<Uuid>,
    pub purchase_number: Option<i32>,
    pub professional_name: Option<String>,
    pub lot: String,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<time::Date>,
    pub notes: String,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MovementFilter {
    pub product_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub reason: Option<String>,
    pub purchase_id: Option<Uuid>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<time::Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<time::Date>,
    pub limit: Option<i64>,
}

pub async fn movements(tx: &mut TenantTx, tz: &str, f: &MovementFilter) -> DbResult<Vec<Movement>> {
    Ok(sqlx::query_as!(
        Movement,
        r#"SELECT m.id, m.unit_id, un.name AS unit_name, m.product_id, p.name AS product_name, p.measure, m.qty_milli,
                  m.reason, m.unit_cost_cents, m.order_id, o.number AS "order_number?", m.purchase_id,
                  pu.number AS "purchase_number?", pr.display_name AS "professional_name?", m.lot, m.expires_on, m.notes,
                  u.full_name AS "created_by_name?", m.created_at
           FROM stock_movements m
           JOIN products p ON p.id = m.product_id
           JOIN units un ON un.id = m.unit_id
           LEFT JOIN orders o ON o.id = m.order_id
           LEFT JOIN purchases pu ON pu.id = m.purchase_id
           LEFT JOIN professionals pr ON pr.id = m.professional_id
           LEFT JOIN users u ON u.id = m.created_by
           WHERE ($1::uuid IS NULL OR m.product_id = $1)
             AND ($2::uuid IS NULL OR m.unit_id = $2)
             AND ($3::text IS NULL OR m.reason = $3)
             AND ($4::uuid IS NULL OR m.purchase_id = $4)
             AND ($5::date IS NULL OR (m.created_at AT TIME ZONE $7)::date >= $5)
             AND ($6::date IS NULL OR (m.created_at AT TIME ZONE $7)::date <= $6)
           ORDER BY m.created_at DESC, m.id DESC
           LIMIT LEAST(COALESCE($8::bigint, 300), 1000)"#,
        f.product_id,
        f.unit_id,
        f.reason.as_deref().filter(|s| !s.is_empty()),
        f.purchase_id,
        f.from,
        f.to,
        tz,
        f.limit
    )
    .fetch_all(tx.conn())
    .await?)
}
