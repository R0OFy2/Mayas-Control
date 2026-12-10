//! Registro das operações do modo offline (idempotência e conferência).

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SyncOp {
    pub id: Uuid,
    pub device_id: Uuid,
    pub user_id: Uuid,
    pub hlc: String,
    pub kind: String,
    pub entity_id: Option<Uuid>,
    pub label: String,
    pub outcome: String,
    pub message: String,
    #[serde(with = "time::serde::rfc3339")]
    pub received_at: OffsetDateTime,
}

pub async fn find(tx: &mut TenantTx, ids: &[Uuid]) -> DbResult<Vec<SyncOp>> {
    Ok(sqlx::query_as!(
        SyncOp,
        r#"SELECT id, device_id, user_id, hlc, kind, entity_id, label, outcome, message, received_at
           FROM sync_ops WHERE id = ANY($1)"#,
        ids
    )
    .fetch_all(tx.conn())
    .await?)
}

#[allow(clippy::too_many_arguments)]
pub async fn record(
    tx: &mut TenantTx,
    id: Uuid,
    device: Uuid,
    user: Uuid,
    hlc: &str,
    kind: &str,
    entity: Option<Uuid>,
    label: &str,
    outcome: &str,
    message: &str,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO sync_ops (tenant_id, id, device_id, user_id, hlc, kind, entity_id, label, outcome, message)
           VALUES ($1, $2, $3, $4, $5, $6, $7, left($8, 200), $9, left($10, 500))
           ON CONFLICT (id) DO NOTHING"#,
        tenant,
        id,
        device,
        user,
        hlc,
        kind,
        entity,
        label,
        outcome,
        message
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Últimas operações (mais recentes primeiro); `only_problems` = só conflitos e recusas.
pub async fn recent(tx: &mut TenantTx, only_problems: bool, limit: i64) -> DbResult<Vec<SyncOp>> {
    Ok(sqlx::query_as!(
        SyncOp,
        r#"SELECT id, device_id, user_id, hlc, kind, entity_id, label, outcome, message, received_at
           FROM sync_ops WHERE (NOT $1 OR outcome IN ('conflict', 'rejected'))
           ORDER BY received_at DESC LIMIT $2"#,
        only_problems,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Status atual do agendamento (para a regra "faturada nunca é sobrescrita").
pub async fn appointment_status(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT status FROM appointments WHERE id = $1", id)
            .fetch_optional(tx.conn())
            .await?,
    )
}
