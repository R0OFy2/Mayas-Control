//! Metas por profissional (CO-08).

use serde::Serialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Goal {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_color: String,
    pub metric: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub month: Date,
    pub target: i64,
    pub bonus_cents: i64,
    pub bonus_entry_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub reached_at: Option<OffsetDateTime>,
    pub notes: String,
    pub version: i64,
}

pub async fn list(
    tx: &mut TenantTx,
    month: Option<Date>,
    pro: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<Goal>> {
    Ok(sqlx::query_as!(
        Goal,
        r#"SELECT g.id, g.professional_id, p.display_name AS professional_name, p.color AS professional_color,
                  g.metric, g.month, g.target, g.bonus_cents, g.bonus_entry_id, g.reached_at, g.notes, g.version
           FROM goals g JOIN professionals p ON p.id = g.professional_id
           WHERE ($1::date IS NULL OR g.month = $1) AND ($2::uuid IS NULL OR g.professional_id = $2)
             AND ($3::uuid IS NULL OR g.id = $3)
           ORDER BY g.month DESC, p.sort_order, p.display_name,
                    array_position(ARRAY['revenue','services','products','ticket'], g.metric)"#,
        month,
        pro,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Goal>> {
    Ok(list(tx, None, None, Some(id)).await?.pop())
}

pub struct NewGoal<'a> {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub metric: &'a str,
    pub month: Date,
    pub target: i64,
    pub bonus_cents: i64,
    pub notes: &'a str,
    pub by: Option<Uuid>,
}

pub async fn insert(tx: &mut TenantTx, g: &NewGoal<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO goals (tenant_id, id, professional_id, metric, month, target, bonus_cents, notes, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        g.id,
        g.professional_id,
        g.metric,
        g.month,
        g.target,
        g.bonus_cents,
        g.notes,
        g.by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Muda alvo, bônus e observação. `false` = versão desatualizada.
pub async fn update(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    target: i64,
    bonus_cents: i64,
    notes: &str,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE goals SET target = $3, bonus_cents = $4, notes = $5,
                  reached_at = CASE WHEN target = $3 THEN reached_at END
           WHERE id = $1 AND version = $2"#,
        id,
        version,
        target,
        bonus_cents,
        notes
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

pub async fn delete(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "DELETE FROM goals WHERE id = $1 AND bonus_entry_id IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Marca quando bateu pela primeira vez. Devolve se marcou agora.
pub async fn mark_reached(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE goals SET reached_at = now() WHERE id = $1 AND reached_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Liga a bonificação lançada. Só uma vez.
pub async fn set_bonus_entry(tx: &mut TenantTx, id: Uuid, entry: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE goals SET bonus_entry_id = $2 WHERE id = $1 AND bonus_entry_id IS NULL",
        id,
        entry
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ProTotals {
    pub professional_id: Uuid,
    pub revenue_cents: i64,
    pub services: i64,
    pub products_cents: i64,
    pub orders: i64,
}

/// O que cada profissional vendeu e fez no período (comandas faturadas,
/// pelo dia local do faturamento).
pub async fn totals(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<ProTotals>> {
    let rows = sqlx::query!(
        r#"SELECT i.professional_id AS "pro!",
                  coalesce(sum(i.net_cents) FILTER (WHERE i.kind IN ('service', 'product')), 0)::bigint AS "revenue!",
                  coalesce(sum(i.qty_milli) FILTER (WHERE i.kind = 'service'), 0)::bigint / 1000 AS "services!",
                  coalesce(sum(i.net_cents) FILTER (WHERE i.kind = 'product'), 0)::bigint AS "products!",
                  count(DISTINCT o.id) AS "orders!"
           FROM orders o JOIN order_items i ON i.order_id = o.id
           JOIN tenants t ON t.id = o.tenant_id
           WHERE o.status = 'billed' AND i.professional_id IS NOT NULL
             AND (o.billed_at AT TIME ZONE t.timezone)::date BETWEEN $1 AND $2
           GROUP BY i.professional_id"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ProTotals {
            professional_id: r.pro,
            revenue_cents: r.revenue,
            services: r.services,
            products_cents: r.products,
            orders: r.orders,
        })
        .collect())
}

/// Meses que têm meta (para a rotina olhar o mês corrente e o anterior).
pub async fn months_with_goals(tx: &mut TenantTx, from: Date) -> DbResult<Vec<Date>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT month AS "m!" FROM goals WHERE month >= $1 ORDER BY 1"#,
        from
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Dono e gerentes (quem recebe aviso de meta e de contrato).
pub async fn managers(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM users WHERE active AND deleted_at IS NULL AND role IN ('owner', 'manager')"#
    )
    .fetch_all(tx.conn())
    .await?)
}
