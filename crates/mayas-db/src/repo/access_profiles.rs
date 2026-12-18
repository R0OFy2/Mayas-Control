//! Perfis de acesso (CF-02).

use mayas_domain::access::PermissionMatrix;
use mayas_domain::people::Role;
use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AccessProfile {
    pub id: Uuid,
    pub name: String,
    pub base_role: String,
    #[schema(value_type = Object)]
    pub matrix: Json<PermissionMatrix>,
    pub is_system: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<AccessProfile>> {
    Ok(sqlx::query_as!(
        AccessProfile,
        r#"SELECT id, name, base_role, matrix AS "matrix: Json<PermissionMatrix>",
                  is_system, created_at, version
           FROM access_profiles WHERE deleted_at IS NULL ORDER BY is_system DESC, name"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<AccessProfile>> {
    Ok(sqlx::query_as!(
        AccessProfile,
        r#"SELECT id, name, base_role, matrix AS "matrix: Json<PermissionMatrix>",
                  is_system, created_at, version
           FROM access_profiles WHERE id = $1 AND deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn create(
    tx: &mut TenantTx,
    id: Uuid,
    name: &str,
    base_role: Role,
    matrix: &PermissionMatrix,
    is_system: bool,
) -> DbResult<AccessProfile> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO access_profiles (tenant_id, id, name, base_role, matrix, is_system)
           VALUES ($1, $2, $3, $4, $5, $6)"#,
        tenant,
        id,
        name.trim(),
        base_role.as_str(),
        Json(matrix) as Json<&PermissionMatrix>,
        is_system
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    get(tx, id).await?.ok_or(DbError::NotFound)
}

pub async fn update(
    tx: &mut TenantTx,
    id: Uuid,
    name: &str,
    matrix: &PermissionMatrix,
    expected: i64,
) -> DbResult<AccessProfile> {
    let n = sqlx::query!(
        r#"UPDATE access_profiles SET name = $3, matrix = $4
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id,
        expected,
        name.trim(),
        Json(matrix) as Json<&PermissionMatrix>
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

/// Exclusão lógica; perfis de sistema e perfis em uso não podem ser excluídos.
pub async fn delete(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let in_use = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE access_profile_id = $1 AND deleted_at IS NULL) AS "e!""#,
        id
    )
    .fetch_one(tx.conn())
    .await?;
    if in_use {
        return Err(DbError::Conflict);
    }
    let n = sqlx::query!(
        "UPDATE access_profiles SET deleted_at = now() WHERE id = $1 AND NOT is_system AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Cria os perfis padrão de um salão novo e devolve (papel, id).
pub async fn seed_defaults(tx: &mut TenantTx) -> DbResult<Vec<(Role, Uuid)>> {
    let mut out = Vec::new();
    for role in [
        Role::Manager,
        Role::Reception,
        Role::Professional,
        Role::Stock,
        Role::Accountant,
    ] {
        let id = Uuid::now_v7();
        create(
            tx,
            id,
            role.label(),
            role,
            &PermissionMatrix::default_for(role),
            true,
        )
        .await?;
        out.push((role, id));
    }
    Ok(out)
}
