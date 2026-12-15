use mayas_domain::access::PermissionMatrix;
use mayas_domain::people::{Email, Role};
use mayas_domain::settings::{NotificationPrefs, UserPreferences};
use mayas_domain::{TenantId, UserId, Version};
use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct User {
    #[schema(value_type = Uuid)]
    pub id: UserId,
    #[schema(value_type = Uuid)]
    pub tenant_id: TenantId,
    #[schema(value_type = String)]
    pub email: Email,
    pub full_name: String,
    #[schema(value_type = String)]
    pub role: Role,
    pub phone: Option<String>,
    pub active: bool,
    pub access_profile_id: Option<Uuid>,
    #[schema(value_type = Option<Object>)]
    pub permissions_override: Option<PermissionMatrix>,
    #[schema(value_type = Object)]
    pub preferences: UserPreferences,
    #[schema(value_type = Object)]
    pub notification_prefs: NotificationPrefs,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_login_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[schema(value_type = i64)]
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
    id: Uuid,
    tenant_id: Uuid,
    email: String,
    full_name: String,
    role: String,
    phone: Option<String>,
    active: bool,
    access_profile_id: Option<Uuid>,
    permissions_override: Option<Json<PermissionMatrix>>,
    preferences: Json<UserPreferences>,
    notification_prefs: Json<NotificationPrefs>,
    last_login_at: Option<OffsetDateTime>,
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
            phone: r.phone,
            active: r.active,
            access_profile_id: r.access_profile_id,
            permissions_override: r.permissions_override.map(|j| j.0),
            preferences: r.preferences.0,
            notification_prefs: r.notification_prefs.0,
            last_login_at: r.last_login_at,
            created_at: r.created_at,
            version: Version::new(r.version),
        })
    }
}

async fn fetch(tx: &mut TenantTx, id: Option<Uuid>, email: Option<&str>) -> DbResult<Vec<User>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, email, full_name, role, phone, active, access_profile_id,
                  permissions_override AS "permissions_override: Json<PermissionMatrix>",
                  preferences AS "preferences: Json<UserPreferences>",
                  notification_prefs AS "notification_prefs: Json<NotificationPrefs>",
                  last_login_at, created_at, version
           FROM users
           WHERE deleted_at IS NULL
             AND ($1::uuid IS NULL OR id = $1)
             AND ($2::text IS NULL OR email = $2)
           ORDER BY full_name, id"#,
        id,
        email,
    )
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter().map(User::try_from).collect()
}

pub async fn create(tx: &mut TenantTx, new: &NewUser) -> DbResult<User> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO users (tenant_id, id, email, full_name, role, password_hash)
           VALUES ($1, $2, $3, $4, $5, $6)"#,
        tenant,
        new.id.into_uuid(),
        new.email.as_str(),
        new.full_name,
        new.role.as_str(),
        new.password_hash,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    get(tx, new.id).await?.ok_or(DbError::NotFound)
}

pub async fn get(tx: &mut TenantTx, id: UserId) -> DbResult<Option<User>> {
    Ok(fetch(tx, Some(id.into_uuid()), None).await?.pop())
}

pub async fn find_by_email(tx: &mut TenantTx, email: &Email) -> DbResult<Option<User>> {
    Ok(fetch(tx, None, Some(email.as_str())).await?.pop())
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<User>> {
    fetch(tx, None, None).await
}

/// Hash da senha para conferir no login.
pub async fn password_hash(tx: &mut TenantTx, id: UserId) -> DbResult<Option<String>> {
    let row = sqlx::query_scalar!(
        "SELECT password_hash FROM users WHERE id = $1 AND deleted_at IS NULL AND active",
        id.into_uuid()
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(row.flatten())
}

pub async fn set_password_hash(tx: &mut TenantTx, id: UserId, hash: &str) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE users SET password_hash = $2 WHERE id = $1 AND deleted_at IS NULL",
        id.into_uuid(),
        hash
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub async fn touch_login(tx: &mut TenantTx, id: UserId) -> DbResult<()> {
    sqlx::query!(
        "UPDATE users SET last_login_at = now() WHERE id = $1",
        id.into_uuid()
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Campos que o dono ou gerente altera na tela de Equipe > Acessos.
#[derive(Debug, Clone)]
pub struct UserChanges {
    pub full_name: String,
    pub phone: Option<String>,
    pub role: Role,
    pub access_profile_id: Option<Uuid>,
    pub permissions_override: Option<PermissionMatrix>,
    pub active: bool,
}

pub async fn update(
    tx: &mut TenantTx,
    id: UserId,
    c: &UserChanges,
    expected: Version,
) -> DbResult<User> {
    let n = sqlx::query!(
        r#"UPDATE users SET full_name = $3, phone = $4, role = $5, access_profile_id = $6,
                  permissions_override = $7, active = $8
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id.into_uuid(),
        expected.get(),
        c.full_name,
        c.phone,
        c.role.as_str(),
        c.access_profile_id,
        c.permissions_override.as_ref().map(Json) as Option<Json<&PermissionMatrix>>,
        c.active,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    get(tx, id).await?.ok_or(DbError::NotFound)
}

pub async fn set_preferences(tx: &mut TenantTx, id: UserId, p: &UserPreferences) -> DbResult<()> {
    sqlx::query!(
        "UPDATE users SET preferences = $2 WHERE id = $1",
        id.into_uuid(),
        Json(p) as Json<&UserPreferences>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_notification_prefs(
    tx: &mut TenantTx,
    id: UserId,
    p: &NotificationPrefs,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE users SET notification_prefs = $2 WHERE id = $1",
        id.into_uuid(),
        Json(p) as Json<&NotificationPrefs>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Usuários ativos que recebem um evento (para notificações).
pub async fn active_ids_with_roles(tx: &mut TenantTx, roles: &[&str]) -> DbResult<Vec<UserId>> {
    let roles: Vec<String> = roles.iter().map(|r| (*r).to_owned()).collect();
    let rows = sqlx::query_scalar!(
        "SELECT id FROM users WHERE active AND deleted_at IS NULL AND role = ANY($1)",
        &roles
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}
