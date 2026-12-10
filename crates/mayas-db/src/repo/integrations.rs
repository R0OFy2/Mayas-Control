//! Chaves de API, webhooks e exportação total (PL-02, PL-03).

use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, PgPool, TenantTx};

// ---------------------------------------------------------------- chaves

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ApiKey {
    pub id: Uuid,
    pub name: String,
    pub preset: String,
    pub hint: String,
    pub created_by: Uuid,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub revoked_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn keys(tx: &mut TenantTx) -> DbResult<Vec<ApiKey>> {
    Ok(sqlx::query_as!(
        ApiKey,
        r#"SELECT k.id, k.name, k.preset, k.hint, k.created_by, u.full_name AS "created_by_name?",
                  k.last_used_at, k.revoked_at, k.created_at
             FROM api_keys k LEFT JOIN users u ON u.id = k.created_by
            ORDER BY k.revoked_at IS NOT NULL, k.created_at DESC"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct NewKey<'a> {
    pub id: Uuid,
    pub name: &'a str,
    pub preset: &'a str,
    pub permissions: serde_json::Value,
    pub hint: &'a str,
    pub created_by: Uuid,
    pub token_hash: &'a [u8],
}

pub async fn create_key(tx: &mut TenantTx, k: &NewKey<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO api_keys (tenant_id, id, name, preset, permissions, hint, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        tenant,
        k.id,
        k.name,
        k.preset,
        k.permissions,
        k.hint,
        k.created_by,
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "INSERT INTO api_key_directory (token_hash, tenant_id, key_id) VALUES ($1, $2, $3)",
        k.token_hash,
        tenant,
        k.id,
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Revoga e tira do diretório: a chave para de funcionar na hora.
pub async fn revoke_key(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE api_keys SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    sqlx::query!("DELETE FROM api_key_directory WHERE key_id = $1", id)
        .execute(tx.conn())
        .await?;
    Ok(n > 0)
}

/// Salão e chave pelo hash do token (tabela global).
pub async fn key_by_hash(pool: &PgPool, hash: &[u8]) -> DbResult<Option<(Uuid, Uuid)>> {
    Ok(sqlx::query!(
        "SELECT tenant_id, key_id FROM api_key_directory WHERE token_hash = $1",
        hash
    )
    .fetch_optional(pool)
    .await?
    .map(|r| (r.tenant_id, r.key_id)))
}

pub struct KeyAuth {
    pub created_by: Uuid,
    pub permissions: serde_json::Value,
}

/// Chave ativa: marca o uso (no máximo uma vez por minuto) e devolve as permissões.
pub async fn use_key(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<KeyAuth>> {
    let row = sqlx::query!(
        "SELECT created_by, permissions FROM api_keys WHERE id = $1 AND revoked_at IS NULL",
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    if row.is_some() {
        sqlx::query!(
            "UPDATE api_keys SET last_used_at = now()
              WHERE id = $1 AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
            id
        )
        .execute(tx.conn())
        .await?;
    }
    Ok(row.map(|r| KeyAuth {
        created_by: r.created_by,
        permissions: r.permissions,
    }))
}

/// Marca a transação como feita por uma chave (vai para a auditoria).
pub async fn act_as_key(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query_scalar!(
        "SELECT set_config('app.api_key_id', $1, true)",
        id.to_string()
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- webhooks

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Endpoint {
    pub id: Uuid,
    pub url: String,
    pub description: String,
    #[serde(skip)]
    pub secret: String,
    pub events: Vec<String>,
    pub active: bool,
    pub disabled_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    /// Entregas com falha nas últimas 24 h.
    pub failures_24h: i64,
    pub delivered_24h: i64,
}

pub async fn endpoints(tx: &mut TenantTx) -> DbResult<Vec<Endpoint>> {
    Ok(sqlx::query_as!(
        Endpoint,
        r#"SELECT e.id, e.url, e.description, e.secret, e.events, e.active, e.disabled_reason, e.created_at,
                  (SELECT count(*) FROM webhook_deliveries d WHERE d.endpoint_id = e.id
                      AND d.created_at > now() - interval '24 hours' AND (d.status = 'failed' OR d.last_error IS NOT NULL)) AS "failures_24h!",
                  (SELECT count(*) FROM webhook_deliveries d WHERE d.endpoint_id = e.id
                      AND d.created_at > now() - interval '24 hours' AND d.status = 'delivered') AS "delivered_24h!"
             FROM webhook_endpoints e ORDER BY e.created_at"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn endpoint(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Endpoint>> {
    Ok(endpoints(tx).await?.into_iter().find(|e| e.id == id))
}

pub async fn create_endpoint(
    tx: &mut TenantTx,
    id: Uuid,
    url: &str,
    description: &str,
    secret: &str,
    events: &[String],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO webhook_endpoints (tenant_id, id, url, description, secret, events)
         VALUES ($1, $2, $3, $4, $5, $6)",
        tenant,
        id,
        url,
        description,
        secret,
        events,
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn update_endpoint(
    tx: &mut TenantTx,
    id: Uuid,
    url: &str,
    description: &str,
    events: &[String],
    active: bool,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE webhook_endpoints SET url = $2, description = $3, events = $4, active = $5,
                disabled_reason = CASE WHEN $5 THEN NULL ELSE disabled_reason END
          WHERE id = $1",
        id,
        url,
        description,
        events,
        active,
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

pub async fn rotate_secret(tx: &mut TenantTx, id: Uuid, secret: &str) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE webhook_endpoints SET secret = $2 WHERE id = $1",
        id,
        secret
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

pub async fn delete_endpoint(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(
        sqlx::query!("DELETE FROM webhook_endpoints WHERE id = $1", id)
            .execute(tx.conn())
            .await?
            .rows_affected()
            > 0,
    )
}

pub async fn disable_endpoint(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE webhook_endpoints SET active = false, disabled_reason = $2 WHERE id = $1",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Delivery {
    pub id: Uuid,
    pub endpoint_id: Uuid,
    pub event: String,
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
    pub status: String,
    pub attempts: i32,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub next_attempt_at: OffsetDateTime,
    pub response_code: Option<i32>,
    pub response_ms: Option<i32>,
    pub last_error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub delivered_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn deliveries(
    tx: &mut TenantTx,
    endpoint: Option<Uuid>,
    status: Option<&str>,
    limit: i64,
) -> DbResult<Vec<Delivery>> {
    Ok(sqlx::query_as!(
        Delivery,
        r#"SELECT id, endpoint_id, event, payload, status, attempts, next_attempt_at, response_code,
                  response_ms, last_error, delivered_at, created_at
             FROM webhook_deliveries
            WHERE ($1::uuid IS NULL OR endpoint_id = $1) AND ($2::text IS NULL OR status = $2)
            ORDER BY created_at DESC, id DESC LIMIT $3"#,
        endpoint,
        status,
        limit,
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Entrega manual (teste "ping" ou reenvio).
pub async fn enqueue(
    tx: &mut TenantTx,
    endpoint: Uuid,
    event: &str,
    payload: &serde_json::Value,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO webhook_deliveries (tenant_id, id, endpoint_id, event, payload)
         VALUES ($1, $2, $3, $4, $5)",
        tenant,
        id,
        endpoint,
        event,
        payload,
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Volta uma entrega para a fila, já.
pub async fn retry(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE webhook_deliveries SET status = 'pending', next_attempt_at = now()
          WHERE id = $1 AND status <> 'pending'",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

pub struct Due {
    pub id: Uuid,
    pub endpoint_id: Uuid,
    pub url: String,
    pub secret: String,
    pub event: String,
    pub payload: serde_json::Value,
    pub attempts: i32,
}

/// Entregas vencidas, travadas para este processo.
pub async fn due(tx: &mut TenantTx, limit: i64) -> DbResult<Vec<Due>> {
    Ok(sqlx::query_as!(
        Due,
        r#"SELECT d.id, d.endpoint_id, e.url, e.secret, d.event, d.payload, d.attempts
             FROM webhook_deliveries d JOIN webhook_endpoints e ON e.id = d.endpoint_id
            WHERE d.status = 'pending' AND d.next_attempt_at <= now() AND e.active
            ORDER BY d.next_attempt_at LIMIT $1
            FOR UPDATE OF d SKIP LOCKED"#,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct Outcome<'a> {
    pub status: &'a str,
    pub attempts: i32,
    pub retry_in_secs: Option<i64>,
    pub response_code: Option<i32>,
    pub response_ms: Option<i32>,
    pub error: Option<&'a str>,
}

pub async fn record(tx: &mut TenantTx, id: Uuid, o: &Outcome<'_>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE webhook_deliveries
            SET status = $2, attempts = $3,
                next_attempt_at = now() + make_interval(secs => COALESCE($4::bigint, 0)::double precision),
                response_code = $5, response_ms = $6, last_error = $7,
                delivered_at = CASE WHEN $2 = 'delivered' THEN now() END
          WHERE id = $1",
        id,
        o.status,
        o.attempts,
        o.retry_in_secs,
        o.response_code,
        o.response_ms,
        o.error,
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Falhas definitivas seguidas (sem nenhuma entrega no meio).
pub async fn consecutive_failures(tx: &mut TenantTx, endpoint: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM webhook_deliveries
            WHERE endpoint_id = $1 AND status = 'failed'
              AND created_at > COALESCE((SELECT max(created_at) FROM webhook_deliveries
                                          WHERE endpoint_id = $1 AND status = 'delivered'), '-infinity')"#,
        endpoint
    )
    .fetch_one(tx.conn())
    .await?)
}

// ---------------------------------------------------------------- exportação

/// Tabelas do salão (as que têm RLS por salão) e suas colunas.
pub async fn tenant_tables(tx: &mut TenantTx) -> DbResult<Vec<(String, Vec<String>)>> {
    let rows = sqlx::query!(
        r#"SELECT c.relname::text AS "table!",
                  array_agg(a.attname::text ORDER BY a.attnum) AS "columns!"
             FROM pg_class c
             JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = 'public'
             JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
            WHERE c.relkind = 'r' AND c.relrowsecurity AND c.relforcerowsecurity
            GROUP BY c.relname ORDER BY c.relname"#
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.table, r.columns)).collect())
}

/// Linhas da tabela como JSON (a RLS limita ao salão).
pub async fn table_rows(tx: &mut TenantTx, table: &str) -> DbResult<Vec<Json<serde_json::Value>>> {
    // O nome vem de information_schema, nunca do usuário; ainda assim, aspas.
    let q = format!(
        "SELECT to_jsonb(x) FROM \"{}\" x",
        table.replace('"', "\"\"")
    );
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(q))
        .fetch_all(tx.conn())
        .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DataExport {
    pub id: Uuid,
    pub requested_by_name: Option<String>,
    pub size_bytes: i64,
    pub tables: i32,
    pub rows: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn record_export(
    tx: &mut TenantTx,
    by: Uuid,
    size: i64,
    tables: i32,
    rows: i64,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO data_exports (tenant_id, id, requested_by, size_bytes, tables, rows)
         VALUES ($1, $2, $3, $4, $5, $6)",
        tenant,
        id,
        by,
        size,
        tables,
        rows,
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn exports(tx: &mut TenantTx) -> DbResult<Vec<DataExport>> {
    Ok(sqlx::query_as!(
        DataExport,
        r#"SELECT e.id, u.full_name AS "requested_by_name?", e.size_bytes, e.tables, e.rows, e.created_at
             FROM data_exports e LEFT JOIN users u ON u.id = e.requested_by
            ORDER BY e.created_at DESC LIMIT 20"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Salões, para a rotina de entrega.
pub async fn tenants_with_pending(pool: &PgPool) -> DbResult<Vec<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT tenant_id FROM tenant_directory")
            .fetch_all(pool)
            .await?,
    )
}

/// Reserva as entregas por 2 minutos, para enviar fora da transação.
pub async fn lease(tx: &mut TenantTx, ids: &[Uuid]) -> DbResult<()> {
    sqlx::query!(
        "UPDATE webhook_deliveries SET next_attempt_at = now() + interval '2 minutes' WHERE id = ANY($1)",
        ids
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
