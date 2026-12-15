use mayas_domain::{TenantId, UnitId, Version};
use time::OffsetDateTime;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct Unit {
    #[schema(value_type = uuid::Uuid)]
    pub id: UnitId,
    #[schema(value_type = uuid::Uuid)]
    pub tenant_id: TenantId,
    pub name: String,
    pub timezone: Option<String>,
    pub phone: Option<String>,
    #[schema(value_type = Object)]
    pub address: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[schema(value_type = i64)]
    pub version: Version,
}

struct Row {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    name: String,
    timezone: Option<String>,
    phone: Option<String>,
    address: serde_json::Value,
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for Unit {
    fn from(r: Row) -> Self {
        Self {
            id: r.id.into(),
            tenant_id: r.tenant_id.into(),
            name: r.name,
            timezone: r.timezone,
            phone: r.phone,
            address: r.address,
            created_at: r.created_at,
            version: Version::new(r.version),
        }
    }
}

pub async fn create(tx: &mut TenantTx, id: UnitId, name: &str) -> DbResult<Unit> {
    let tenant = tx.tenant().into_uuid();
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO units (tenant_id, id, name)
           VALUES ($1, $2, $3)
           RETURNING id, tenant_id, name, timezone, phone, address, created_at, version"#,
        tenant,
        id.into_uuid(),
        name,
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(row.into())
}

pub async fn get(tx: &mut TenantTx, id: UnitId) -> DbResult<Option<Unit>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, name, timezone, phone, address, created_at, version
           FROM units WHERE id = $1 AND deleted_at IS NULL"#,
        id.into_uuid(),
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(row.map(Into::into))
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<Unit>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, name, timezone, phone, address, created_at, version
           FROM units WHERE deleted_at IS NULL ORDER BY id"#,
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn update(
    tx: &mut TenantTx,
    id: uuid::Uuid,
    name: &str,
    phone: Option<&str>,
    address: &serde_json::Value,
    version: i64,
) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE units SET name = $2, phone = $3, address = $4 WHERE id = $1 AND version = $5 AND deleted_at IS NULL",
        id,
        name,
        phone,
        address,
        version
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    Ok(n == 1)
}

pub async fn set_contact(
    tx: &mut TenantTx,
    id: uuid::Uuid,
    phone: Option<&str>,
    address: &serde_json::Value,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE units SET phone = $2, address = $3 WHERE id = $1",
        id,
        phone,
        address
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn archive(tx: &mut TenantTx, id: uuid::Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE units SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!("DELETE FROM user_units WHERE unit_id = $1", id)
        .execute(tx.conn())
        .await?;
    Ok(())
}

/// Unidades em que a pessoa trabalha (vazio = todas).
pub async fn of_user(tx: &mut TenantTx, user: uuid::Uuid) -> DbResult<Vec<uuid::Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT uu.unit_id FROM user_units uu JOIN units u ON u.id = uu.unit_id
         WHERE uu.user_id = $1 AND u.deleted_at IS NULL ORDER BY uu.unit_id",
        user
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_user_units(
    tx: &mut TenantTx,
    user: uuid::Uuid,
    units: &[uuid::Uuid],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!("DELETE FROM user_units WHERE user_id = $1", user)
        .execute(tx.conn())
        .await?;
    for u in units {
        sqlx::query!(
            "INSERT INTO user_units (tenant_id, user_id, unit_id) VALUES ($1, $2, $3)",
            tenant,
            user,
            u
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

/// Todas as restrições por pessoa (para a tela da equipe).
pub async fn all_user_units(tx: &mut TenantTx) -> DbResult<Vec<(uuid::Uuid, uuid::Uuid)>> {
    Ok(sqlx::query!("SELECT user_id, unit_id FROM user_units")
        .fetch_all(tx.conn())
        .await?
        .into_iter()
        .map(|r| (r.user_id, r.unit_id))
        .collect())
}

#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
pub struct UnitUsage {
    pub unit_id: uuid::Uuid,
    pub professionals: i64,
    pub open_cash: i64,
    pub stock_items: i64,
}

pub async fn usage(tx: &mut TenantTx) -> DbResult<Vec<UnitUsage>> {
    Ok(sqlx::query_as!(
        UnitUsage,
        r#"SELECT u.id AS unit_id,
                  (SELECT count(*) FROM professionals p WHERE p.unit_id = u.id AND p.deleted_at IS NULL AND p.active) AS "professionals!",
                  (SELECT count(*) FROM cash_sessions c WHERE c.unit_id = u.id AND c.status = 'open') AS "open_cash!",
                  (SELECT count(*) FROM stock_balances b WHERE b.unit_id = u.id AND b.qty_milli <> 0) AS "stock_items!"
           FROM units u WHERE u.deleted_at IS NULL ORDER BY u.id"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Unidade da profissional (a padrão se ela não existir mais).
pub async fn of_professional(tx: &mut TenantTx, professional: uuid::Uuid) -> DbResult<uuid::Uuid> {
    let u = sqlx::query_scalar!(
        "SELECT unit_id FROM professionals WHERE id = $1",
        professional
    )
    .fetch_optional(tx.conn())
    .await?;
    match u {
        Some(u) => Ok(u),
        None => super::agenda::default_unit(tx).await,
    }
}

/// Troca a unidade da profissional.
pub async fn move_professional(
    tx: &mut TenantTx,
    professional: uuid::Uuid,
    unit: uuid::Uuid,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE professionals SET unit_id = $2 WHERE id = $1",
        professional,
        unit
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Linha do relatório consolidado por unidade.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct UnitTotals {
    pub unit_id: uuid::Uuid,
    pub name: String,
    pub revenue_cents: i64,
    pub orders: i64,
    pub clients: i64,
    pub appointments: i64,
    pub no_shows: i64,
    pub stock_value_cents: i64,
    pub low_stock: i64,
    pub professionals: i64,
}

/// Números de cada unidade no período (dias no fuso do salão).
pub async fn consolidated(
    tx: &mut TenantTx,
    tz: &str,
    from: time::Date,
    to: time::Date,
) -> DbResult<Vec<UnitTotals>> {
    Ok(sqlx::query_as!(
        UnitTotals,
        r#"WITH o AS (
               SELECT unit_id, sum(total_cents)::bigint AS revenue, count(*) AS n, count(DISTINCT client_id) AS clients
               FROM orders
               WHERE status = 'billed'
                 AND billed_at >= ($2::date::timestamp AT TIME ZONE $1)
                 AND billed_at < (($3::date + 1)::timestamp AT TIME ZONE $1)
               GROUP BY unit_id),
           a AS (
               SELECT ap.unit_id, count(*) FILTER (WHERE ap.status <> 'cancelled') AS n,
                      count(*) FILTER (WHERE ap.status = 'no_show') AS ns
               FROM appointments ap
               WHERE EXISTS (SELECT 1 FROM appointment_items i WHERE i.appointment_id = ap.id
                     AND i.starts_at >= ($2::date::timestamp AT TIME ZONE $1)
                     AND i.starts_at < (($3::date + 1)::timestamp AT TIME ZONE $1))
               GROUP BY ap.unit_id),
           s AS (
               SELECT sb.unit_id,
                      sum(greatest(sb.qty_milli, 0) * p.cost_cents / p.content_milli)::bigint AS value,
                      count(*) FILTER (WHERE sb.qty_milli < p.min_stock_milli) AS low
               FROM stock_balances sb JOIN products p ON p.id = sb.product_id
               WHERE p.deleted_at IS NULL AND p.active
               GROUP BY sb.unit_id)
           SELECT u.id AS unit_id, u.name,
                  coalesce(o.revenue, 0)::bigint AS "revenue_cents!",
                  coalesce(o.n, 0)::bigint AS "orders!",
                  coalesce(o.clients, 0)::bigint AS "clients!",
                  coalesce(a.n, 0)::bigint AS "appointments!",
                  coalesce(a.ns, 0)::bigint AS "no_shows!",
                  coalesce(s.value, 0)::bigint AS "stock_value_cents!",
                  coalesce(s.low, 0)::bigint AS "low_stock!",
                  (SELECT count(*) FROM professionals p WHERE p.unit_id = u.id AND p.deleted_at IS NULL AND p.active) AS "professionals!"
           FROM units u
           LEFT JOIN o ON o.unit_id = u.id
           LEFT JOIN a ON a.unit_id = u.id
           LEFT JOIN s ON s.unit_id = u.id
           WHERE u.deleted_at IS NULL
           ORDER BY u.created_at, u.name"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}
