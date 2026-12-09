use mayas_domain::account::{Slug, TenantStatus};
use mayas_domain::{TenantId, Version};
use time::OffsetDateTime;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub id: TenantId,
    pub name: String,
    pub slug: Slug,
    pub timezone: String,
    pub status: TenantStatus,
    pub trial_ends_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub version: Version,
}

#[derive(Debug, Clone)]
pub struct NewTenant {
    pub name: String,
    pub slug: Slug,
    pub timezone: String,
    pub trial_ends_at: Option<OffsetDateTime>,
}

struct Row {
    id: uuid::Uuid,
    name: String,
    slug: String,
    timezone: String,
    status: String,
    trial_ends_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    version: i64,
}

impl TryFrom<Row> for Tenant {
    type Error = DbError;
    fn try_from(r: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            id: r.id.into(),
            name: r.name,
            slug: Slug::parse(&r.slug).map_err(|e| DbError::Corrupt(e.to_string()))?,
            timezone: r.timezone,
            status: TenantStatus::parse(&r.status)
                .ok_or_else(|| DbError::Corrupt(format!("status {}", r.status)))?,
            trial_ends_at: r.trial_ends_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
            version: Version::new(r.version),
        })
    }
}

/// Cria o salão da transação. O `id` é o tenant da própria [`TenantTx`],
/// gerado antes (UUID v7), então a política de RLS já vale na inserção.
pub async fn create(tx: &mut TenantTx, new: &NewTenant) -> DbResult<Tenant> {
    let id = tx.tenant().into_uuid();
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO tenants (id, name, slug, timezone, trial_ends_at)
           VALUES ($1, $2, $3, $4, $5)
           RETURNING id, name, slug, timezone, status, trial_ends_at,
                     created_at, updated_at, version"#,
        id,
        new.name,
        new.slug.as_str(),
        new.timezone,
        new.trial_ends_at,
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    row.try_into()
}

/// O salão da transação, se existir e não estiver excluído.
pub async fn current(tx: &mut TenantTx) -> DbResult<Option<Tenant>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, name, slug, timezone, status, trial_ends_at,
                  created_at, updated_at, version
           FROM tenants
           WHERE deleted_at IS NULL"#,
    )
    .fetch_optional(tx.conn())
    .await?;
    row.map(Tenant::try_from).transpose()
}

/// Renomeia com bloqueio otimista: falha com [`DbError::Conflict`] se a
/// versão não for a esperada.
pub async fn rename(tx: &mut TenantTx, name: &str, expected: Version) -> DbResult<Tenant> {
    let row = sqlx::query_as!(
        Row,
        r#"UPDATE tenants SET name = $1
           WHERE version = $2 AND deleted_at IS NULL
           RETURNING id, name, slug, timezone, status, trial_ends_at,
                     created_at, updated_at, version"#,
        name,
        expected.get(),
    )
    .fetch_optional(tx.conn())
    .await?;
    row.ok_or(DbError::Conflict)?.try_into()
}
