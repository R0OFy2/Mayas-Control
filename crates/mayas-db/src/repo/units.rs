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
           RETURNING id, tenant_id, name, timezone, created_at, version"#,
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
        r#"SELECT id, tenant_id, name, timezone, created_at, version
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
        r#"SELECT id, tenant_id, name, timezone, created_at, version
           FROM units WHERE deleted_at IS NULL ORDER BY id"#,
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}
