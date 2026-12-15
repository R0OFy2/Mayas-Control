//! Central de notificações da equipe (CF-03, canal web).

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Notification {
    pub id: Uuid,
    pub event: String,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub read_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn push(
    tx: &mut TenantTx,
    user_id: Uuid,
    event: &str,
    title: &str,
    body: &str,
    link: Option<&str>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO notifications (tenant_id, id, user_id, event, title, body, link)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        tenant,
        Uuid::now_v7(),
        user_id,
        event,
        title,
        body,
        link
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn list(tx: &mut TenantTx, user_id: Uuid, limit: i64) -> DbResult<Vec<Notification>> {
    Ok(sqlx::query_as!(
        Notification,
        r#"SELECT id, event, title, body, link, read_at, created_at FROM notifications
           WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2"#,
        user_id,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn unread_count(tx: &mut TenantTx, user_id: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM notifications WHERE user_id = $1 AND read_at IS NULL"#,
        user_id
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Marca como lida (uma ou todas, se `id` for `None`).
pub async fn mark_read(tx: &mut TenantTx, user_id: Uuid, id: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE notifications SET read_at = now()
           WHERE user_id = $1 AND read_at IS NULL AND ($2::uuid IS NULL OR id = $2)"#,
        user_id,
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
