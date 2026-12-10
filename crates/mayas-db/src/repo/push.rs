//! Aparelhos e fila de avisos push (App Profissional).

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Device {
    pub id: Uuid,
    pub platform: String,
    pub label: String,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct Due {
    pub id: Uuid,
    pub device_id: Uuid,
    pub platform: String,
    pub token: String,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub attempts: i32,
}

/// Cadastra o aparelho ou, se o token já existe, passa para este usuário e
/// reativa (a mesma pessoa trocou de conta no celular).
pub async fn register(
    tx: &mut TenantTx,
    user: Uuid,
    platform: &str,
    token: &str,
    label: &str,
) -> DbResult<Device> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query_as!(
        Device,
        r#"INSERT INTO push_devices (tenant_id, id, user_id, platform, token, label)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (tenant_id, token) DO UPDATE
              SET user_id = EXCLUDED.user_id, platform = EXCLUDED.platform,
                  label = EXCLUDED.label, revoked_at = NULL, last_seen_at = now()
           RETURNING id, platform, label, last_seen_at, created_at"#,
        tenant,
        Uuid::now_v7(),
        user,
        platform,
        token,
        label
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list(tx: &mut TenantTx, user: Uuid) -> DbResult<Vec<Device>> {
    Ok(sqlx::query_as!(
        Device,
        r#"SELECT id, platform, label, last_seen_at, created_at FROM push_devices
           WHERE user_id = $1 AND revoked_at IS NULL ORDER BY created_at"#,
        user
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Desativa o aparelho do usuário. `false` se não existe ou é de outra pessoa.
pub async fn revoke(tx: &mut TenantTx, user: Uuid, id: Uuid) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE push_devices SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
        id,
        user
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Desativa todos os aparelhos do usuário (saiu da conta, perdeu o celular).
pub async fn revoke_all(tx: &mut TenantTx, user: Uuid) -> DbResult<u64> {
    Ok(sqlx::query!(
        "UPDATE push_devices SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
        user
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

/// Põe o aviso na fila de cada aparelho ativo do usuário. Devolve quantos.
pub async fn enqueue(
    tx: &mut TenantTx,
    user: Uuid,
    event: &str,
    title: &str,
    body: &str,
    link: Option<&str>,
) -> DbResult<u64> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query!(
        r#"INSERT INTO push_outbox (tenant_id, id, device_id, user_id, event, title, body, link)
           SELECT $1, gen_random_uuid(), d.id, d.user_id, $3, $4, $5, $6
           FROM push_devices d WHERE d.user_id = $2 AND d.revoked_at IS NULL"#,
        tenant,
        user,
        event,
        title,
        body,
        link
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

pub async fn due(tx: &mut TenantTx, limit: i64) -> DbResult<Vec<Due>> {
    Ok(sqlx::query_as!(
        Due,
        r#"SELECT o.id, o.device_id, d.platform, d.token, o.title, o.body, o.link, o.attempts
           FROM push_outbox o JOIN push_devices d ON d.id = o.device_id
           WHERE o.status = 'pending' AND d.revoked_at IS NULL
           ORDER BY o.created_at LIMIT $1"#,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn mark_sent(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE push_outbox SET status = 'sent', sent_at = now(), attempts = attempts + 1 WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Falha: tenta de novo até `max` vezes, depois desiste.
pub async fn mark_failed(tx: &mut TenantTx, id: Uuid, error: &str, max: i32) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE push_outbox SET attempts = attempts + 1, last_error = $2,
              status = CASE WHEN attempts + 1 >= $3 THEN 'failed' ELSE 'pending' END
           WHERE id = $1"#,
        id,
        error,
        max
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// O provedor disse que o token não vale mais: desativa o aparelho e
/// encerra o que estava pendente para ele.
pub async fn invalidate_device(tx: &mut TenantTx, device: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE push_devices SET revoked_at = now() WHERE id = $1",
        device
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE push_outbox SET status = 'failed', last_error = 'token inválido' WHERE device_id = $1 AND status = 'pending'",
        device
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
