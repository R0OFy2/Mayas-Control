//! Sessões e índice global de login.
//!
//! `sessions` e `login_index` não têm RLS: é por eles que a requisição
//! descobre o salão. Por isso estas funções recebem o pool, não uma
//! [`crate::TenantTx`], e sempre filtram pelo hash do token ou pelo e-mail.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone)]
pub struct LoginCandidate {
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    pub tenant_name: String,
    pub tenant_slug: String,
}

/// Salões em que o e-mail tem acesso ativo.
pub async fn login_candidates(pool: &PgPool, email: &str) -> DbResult<Vec<LoginCandidate>> {
    Ok(sqlx::query_as!(
        LoginCandidate,
        r#"SELECT l.tenant_id, l.user_id, d.name AS tenant_name, d.slug AS tenant_slug
           FROM login_index l JOIN tenant_directory d USING (tenant_id)
           WHERE l.email = $1
           ORDER BY d.name"#,
        email
    )
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    /// Sessão aberta pela equipe de suporte Mayas (com autorização do dono).
    pub staff_id: Option<Uuid>,
}

pub async fn create(
    tx: &mut TenantTx,
    id: Uuid,
    user_id: Uuid,
    token_hash: &[u8],
    user_agent: Option<&str>,
    ip: Option<&str>,
    expires_at: OffsetDateTime,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO sessions (id, tenant_id, user_id, token_hash, user_agent, ip, expires_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        id,
        tenant,
        user_id,
        token_hash,
        user_agent,
        ip,
        expires_at
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Resolve o token e renova o "visto por último" (no máximo 1 vez por minuto).
pub async fn resolve(pool: &PgPool, token_hash: &[u8]) -> DbResult<Option<ActiveSession>> {
    Ok(sqlx::query_as!(
        ActiveSession,
        r#"UPDATE sessions SET last_seen_at = CASE
                WHEN last_seen_at < now() - interval '1 minute' THEN now() ELSE last_seen_at END
           WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()
           RETURNING id, tenant_id, user_id, staff_id"#,
        token_hash
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn revoke_by_hash(pool: &PgPool, token_hash: &[u8]) -> DbResult<()> {
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
        token_hash
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct SessionInfo {
    pub id: Uuid,
    pub user_agent: Option<String>,
    pub ip: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
}

pub async fn list_for_user(tx: &mut TenantTx, user_id: Uuid) -> DbResult<Vec<SessionInfo>> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query_as!(
        SessionInfo,
        r#"SELECT id, user_agent, ip, created_at, last_seen_at FROM sessions
           WHERE tenant_id = $1 AND user_id = $2 AND revoked_at IS NULL AND expires_at > now()
           ORDER BY last_seen_at DESC"#,
        tenant,
        user_id
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Revoga uma sessão (aparelho) do usuário.
pub async fn revoke(tx: &mut TenantTx, user_id: Uuid, session_id: Uuid) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    let n = sqlx::query!(
        r#"UPDATE sessions SET revoked_at = now()
           WHERE tenant_id = $1 AND user_id = $2 AND id = $3 AND revoked_at IS NULL"#,
        tenant,
        user_id,
        session_id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Revoga todas as sessões do usuário, menos a atual (troca de senha,
/// desativação).
pub async fn revoke_all(tx: &mut TenantTx, user_id: Uuid, except: Option<Uuid>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"UPDATE sessions SET revoked_at = now()
           WHERE tenant_id = $1 AND user_id = $2 AND revoked_at IS NULL
             AND ($3::uuid IS NULL OR id <> $3)"#,
        tenant,
        user_id,
        except
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Marca a transação como feita pelo suporte (vai para a auditoria).
pub async fn act_as_staff(tx: &mut crate::TenantTx, staff: Uuid) -> DbResult<()> {
    sqlx::query_scalar!(
        "SELECT set_config('app.staff_id', $1, true)",
        staff.to_string()
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(())
}
