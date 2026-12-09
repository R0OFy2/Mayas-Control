use mayas_domain::people::{Email, Role};
use mayas_domain::{TenantId, UserId, Version};
use time::OffsetDateTime;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub tenant_id: TenantId,
    pub email: Email,
    pub full_name: String,
    pub role: Role,
    pub created_at: OffsetDateTime,
    pub version: Version,
}

#[derive(Debug, Clone)]
pub struct NewUser {
    pub id: UserId,
    pub email: Email,
    pub full_name: String,
    pub role: Role,
    pub password_hash: Option<String>,
}

struct Row {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    email: String,
    full_name: String,
    role: String,
    created_at: OffsetDateTime,
    version: i64,
}

impl TryFrom<Row> for User {
    type Error = DbError;
    fn try_from(r: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            id: r.id.into(),
            tenant_id: r.tenant_id.into(),
            email: Email::parse(&r.email).map_err(|e| DbError::Corrupt(e.to_string()))?,
            full_name: r.full_name,
            role: Role::parse(&r.role)
                .ok_or_else(|| DbError::Corrupt(format!("role {}", r.role)))?,
            created_at: r.created_at,
            version: Version::new(r.version),
        })
    }
}

pub async fn create(tx: &mut TenantTx, new: &NewUser) -> DbResult<User> {
    let tenant = tx.tenant().into_uuid();
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO users (tenant_id, id, email, full_name, role, password_hash)
           VALUES ($1, $2, $3, $4, $5, $6)
           RETURNING id, tenant_id, email, full_name, role, created_at, version"#,
        tenant,
        new.id.into_uuid(),
        new.email.as_str(),
        new.full_name,
        new.role.as_str(),
        new.password_hash,
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    row.try_into()
}

pub async fn get(tx: &mut TenantTx, id: UserId) -> DbResult<Option<User>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, email, full_name, role, created_at, version
           FROM users WHERE id = $1 AND deleted_at IS NULL"#,
        id.into_uuid(),
    )
    .fetch_optional(tx.conn())
    .await?;
    row.map(User::try_from).transpose()
}

pub async fn find_by_email(tx: &mut TenantTx, email: &Email) -> DbResult<Option<User>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, email, full_name, role, created_at, version
           FROM users WHERE email = $1 AND deleted_at IS NULL"#,
        email.as_str(),
    )
    .fetch_optional(tx.conn())
    .await?;
    row.map(User::try_from).transpose()
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<User>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, email, full_name, role, created_at, version
           FROM users WHERE deleted_at IS NULL ORDER BY id"#,
    )
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter().map(User::try_from).collect()
}
