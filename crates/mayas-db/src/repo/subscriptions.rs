//! Assinatura do salão no Mayas Control (seção 4.5, CF-04).

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Subscription {
    pub id: Uuid,
    pub plan: String,
    pub status: String,
    pub price_cents: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub current_period_start: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub current_period_end: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub grace_until: Option<OffsetDateTime>,
    pub version: i64,
}

pub async fn create_trial(
    tx: &mut TenantTx,
    plan: &str,
    start: OffsetDateTime,
    end: OffsetDateTime,
) -> DbResult<Subscription> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO subscriptions (tenant_id, id, plan, status, price_cents, current_period_start, current_period_end)
           VALUES ($1, $2, $3, 'trialing', 0, $4, $5)"#,
        tenant,
        id,
        plan,
        start,
        end
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    current(tx).await?.ok_or(DbError::NotFound)
}

/// Assinatura vigente (não cancelada).
pub async fn current(tx: &mut TenantTx) -> DbResult<Option<Subscription>> {
    Ok(sqlx::query_as!(
        Subscription,
        r#"SELECT id, plan, status, price_cents, current_period_start, current_period_end,
                  grace_until, version
           FROM subscriptions WHERE status <> 'cancelled'
           ORDER BY created_at DESC LIMIT 1"#
    )
    .fetch_optional(tx.conn())
    .await?)
}
