//! Estoque: movimentos com origem e saldo por unidade (ES-01).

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

/// Grava o movimento e atualiza o saldo na mesma transação.
pub async fn add(tx: &mut TenantTx, m: &NewMovement<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO stock_movements (tenant_id, id, unit_id, product_id, qty_milli, reason, unit_cost_cents,
               order_id, order_item_id, professional_id, notes, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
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
        m.created_by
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

/// Movimentos de uma comanda (para estornar ao reabrir).
pub async fn order_movements(
    tx: &mut TenantTx,
    order: Uuid,
) -> DbResult<Vec<(Uuid, Uuid, i64, i64, Option<Uuid>)>> {
    let rows = sqlx::query!(
        r#"SELECT unit_id, product_id, sum(qty_milli)::bigint AS "qty!", max(unit_cost_cents)::bigint AS "cost!",
                  order_item_id
           FROM stock_movements WHERE order_id = $1 GROUP BY unit_id, product_id, order_item_id
           HAVING sum(qty_milli) <> 0"#,
        order
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.unit_id, r.product_id, r.qty, r.cost, r.order_item_id))
        .collect())
}
