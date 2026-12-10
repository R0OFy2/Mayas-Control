//! Sugestão de compra (ES-07) e consumo por profissional (ES-08).

use mayas_domain::restock::Settings;
use sqlx::types::Json;
use time::Date;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT restock_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET restock_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Um produto com o necessário para sugerir a compra (todas as unidades).
#[derive(Debug, Clone)]
pub struct ProductStock {
    pub id: Uuid,
    pub name: String,
    pub measure: String,
    pub content_milli: i64,
    pub min_stock_milli: i64,
    pub cost_cents: i64,
    pub balance_milli: i64,
    pub out_milli: i64,
    pub incoming_milli: i64,
    pub supplier_id: Option<Uuid>,
    pub supplier_name: Option<String>,
}

pub async fn products(tx: &mut TenantTx, since: Date) -> DbResult<Vec<ProductStock>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.name, p.measure, p.content_milli, p.min_stock_milli, p.cost_cents,
                  COALESCE((SELECT sum(b.qty_milli) FROM stock_balances b WHERE b.product_id = p.id), 0)::bigint AS "balance!",
                  COALESCE((SELECT sum(-m.qty_milli) FROM stock_movements m
                             WHERE m.product_id = p.id AND m.created_at >= $1::date
                               AND m.reason IN ('sale', 'consumption', 'internal_sale', 'reversal')), 0)::bigint AS "out!",
                  COALESCE((SELECT sum(i.qty_milli * p.content_milli / 1000) FROM purchase_items i
                             JOIN purchases pu ON pu.id = i.purchase_id
                             WHERE i.product_id = p.id AND pu.status = 'draft'), 0)::bigint AS "incoming!",
                  ls.supplier_id AS "supplier_id?", ls.name AS "supplier_name?"
             FROM products p
             LEFT JOIN LATERAL (
                  SELECT pu.supplier_id, s.name FROM purchase_items i
                    JOIN purchases pu ON pu.id = i.purchase_id
                    JOIN suppliers s ON s.id = pu.supplier_id AND s.active
                   WHERE i.product_id = p.id AND pu.status <> 'cancelled'
                   ORDER BY pu.issued_on DESC, pu.created_at DESC LIMIT 1) ls ON true
            WHERE p.deleted_at IS NULL AND p.active
            ORDER BY p.name"#,
        since
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ProductStock {
            id: r.id,
            name: r.name,
            measure: r.measure,
            content_milli: r.content_milli,
            min_stock_milli: r.min_stock_milli,
            cost_cents: r.cost_cents,
            balance_milli: r.balance,
            out_milli: r.out,
            incoming_milli: r.incoming,
            supplier_id: r.supplier_id,
            supplier_name: r.supplier_name,
        })
        .collect())
}

/// Consumo líquido por profissional e produto no período, com os serviços
/// fechados dela que usam o produto na receita (todos os serviços se nenhuma
/// receita usa o produto).
#[derive(Debug, Clone)]
pub struct UsageRow {
    pub professional_id: Uuid,
    pub professional_name: String,
    pub product_id: Uuid,
    pub qty_milli: i64,
    pub services: i64,
}

pub async fn usage(tx: &mut TenantTx, tz: &str, from: Date, to: Date) -> DbResult<Vec<UsageRow>> {
    let rows = sqlx::query!(
        r#"WITH used AS (
               SELECT m.professional_id, m.product_id, sum(-m.qty_milli)::bigint AS qty
                 FROM stock_movements m
                WHERE m.professional_id IS NOT NULL AND m.reason IN ('consumption', 'reversal')
                  AND (m.created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
                GROUP BY 1, 2),
           done AS (
               SELECT oi.professional_id, oi.service_id, count(*)::bigint AS n
                 FROM order_items oi JOIN orders o ON o.id = oi.order_id
                WHERE o.status = 'billed' AND oi.kind = 'service' AND oi.professional_id IS NOT NULL
                  AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
                GROUP BY 1, 2)
           SELECT u.professional_id AS "pid!", pr.display_name AS "pname!", u.product_id AS "product!",
                  u.qty AS "qty!",
                  CASE WHEN EXISTS (SELECT 1 FROM service_products sp WHERE sp.product_id = u.product_id)
                       THEN COALESCE((SELECT sum(d.n) FROM done d JOIN service_products sp
                                        ON sp.service_id = d.service_id AND sp.product_id = u.product_id
                                       WHERE d.professional_id = u.professional_id), 0)
                       ELSE COALESCE((SELECT sum(d.n) FROM done d WHERE d.professional_id = u.professional_id), 0)
                  END::bigint AS "services!"
             FROM used u JOIN professionals pr ON pr.id = u.professional_id
            WHERE u.qty > 0"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| UsageRow {
            professional_id: r.pid,
            professional_name: r.pname,
            product_id: r.product,
            qty_milli: r.qty,
            services: r.services,
        })
        .collect())
}
