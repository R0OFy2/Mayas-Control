use mayas_domain::UserId;
use sqlx::types::JsonValue;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

/// Um evento de auditoria (convenção 7.1).
#[derive(Debug, Clone)]
pub struct AuditEvent<'a> {
    pub actor: Option<UserId>,
    pub action: &'a str,
    pub entity_type: &'a str,
    pub entity_id: Option<Uuid>,
    pub before: Option<JsonValue>,
    pub after: Option<JsonValue>,
}

pub async fn record(tx: &mut TenantTx, event: &AuditEvent<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO audit_events (id, tenant_id, actor_id, action, entity_type, entity_id, before, after)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
        Uuid::now_v7(),
        tenant,
        event.actor.map(UserId::into_uuid),
        event.action,
        event.entity_type,
        event.entity_id,
        event.before.as_ref(),
        event.after.as_ref(),
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
