//! Log de auditoria (convenção 7.1, PL-01).

use mayas_domain::UserId;
use serde::Serialize;
use sqlx::types::JsonValue;
use time::OffsetDateTime;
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

/// Atalho: grava `action` sobre `entity` com antes/depois serializáveis.
pub async fn log<B: Serialize, A: Serialize>(
    tx: &mut TenantTx,
    actor: Option<UserId>,
    action: &str,
    entity_type: &str,
    entity_id: Option<Uuid>,
    before: Option<&B>,
    after: Option<&A>,
) -> DbResult<()> {
    let to_json = |v: serde_json::Result<JsonValue>| v.unwrap_or(JsonValue::Null);
    record(
        tx,
        &AuditEvent {
            actor,
            action,
            entity_type,
            entity_id,
            before: before.map(|b| to_json(serde_json::to_value(b))),
            after: after.map(|a| to_json(serde_json::to_value(a))),
        },
    )
    .await
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AuditEntry {
    pub id: Uuid,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    /// Nome da chave de API, quando a ação veio de uma integração.
    pub api_key_name: Option<String>,
    /// Pessoa da equipe Mayas, quando a ação foi feita em modo suporte.
    pub staff_name: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    #[schema(value_type = Option<Object>)]
    pub before: Option<JsonValue>,
    #[schema(value_type = Option<Object>)]
    pub after: Option<JsonValue>,
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditFilter {
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    /// Texto livre: procura na ação e nos valores antes/depois.
    pub q: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>)]
    pub from: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>)]
    pub to: Option<OffsetDateTime>,
    pub limit: Option<i64>,
    /// Paginação por cursor: id do último evento recebido.
    pub before_id: Option<Uuid>,
}

pub async fn search(tx: &mut TenantTx, f: &AuditFilter) -> DbResult<Vec<AuditEntry>> {
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.replace('%', "\\%").replace('_', "\\_")));
    Ok(sqlx::query_as!(
        AuditEntry,
        r#"SELECT e.id, e.actor_id, u.full_name AS "actor_name?", k.name AS "api_key_name?",
                  st.full_name AS "staff_name?", e.action, e.entity_type, e.entity_id, e.before, e.after, e.occurred_at
           FROM audit_events e LEFT JOIN users u ON u.id = e.actor_id
                LEFT JOIN api_keys k ON k.id = e.api_key_id
                LEFT JOIN staff_users st ON st.id = e.staff_id
           WHERE ($1::text IS NULL OR e.entity_type = $1)
             AND ($2::uuid IS NULL OR e.entity_id = $2)
             AND ($3::uuid IS NULL OR e.actor_id = $3)
             AND ($4::text IS NULL OR e.action ILIKE $4 OR e.before::text ILIKE $4 OR e.after::text ILIKE $4)
             AND ($5::timestamptz IS NULL OR e.occurred_at >= $5)
             AND ($6::timestamptz IS NULL OR e.occurred_at < $6)
             AND ($7::uuid IS NULL OR e.id < $7)
           ORDER BY e.id DESC
           LIMIT $8"#,
        f.entity_type,
        f.entity_id,
        f.actor_id,
        q,
        f.from,
        f.to,
        f.before_id,
        f.limit.unwrap_or(100).clamp(1, 500),
    )
    .fetch_all(tx.conn())
    .await?)
}
