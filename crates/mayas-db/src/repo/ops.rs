//! Backoffice da equipe Mayas, feature flags, acesso de suporte e status
//! (seção 4.5, PL-05). Tabelas globais (sem RLS) usam o pool direto; a
//! leitura de dados dos salões passa por [`StaffRead`].

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, PgPool, StaffRead, TenantTx};

// ---------------------------------------------------------------- equipe

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Staff {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub active: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub last_login_at: Option<OffsetDateTime>,
}

pub struct StaffLogin {
    pub id: Uuid,
    pub password_hash: String,
    pub active: bool,
}

pub async fn staff_by_email(pool: &PgPool, email: &str) -> DbResult<Option<StaffLogin>> {
    Ok(sqlx::query_as!(
        StaffLogin,
        "SELECT id, password_hash, active FROM staff_users WHERE email = $1",
        email
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn staff(pool: &PgPool, id: Uuid) -> DbResult<Option<Staff>> {
    Ok(sqlx::query_as!(
        Staff,
        "SELECT id, email, full_name, role, active, last_login_at FROM staff_users WHERE id = $1",
        id
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn staff_list(pool: &PgPool) -> DbResult<Vec<Staff>> {
    Ok(sqlx::query_as!(
        Staff,
        "SELECT id, email, full_name, role, active, last_login_at FROM staff_users ORDER BY full_name"
    )
    .fetch_all(pool)
    .await?)
}

/// Cria ou atualiza (mesmo e-mail) um membro da equipe.
pub async fn upsert_staff(
    pool: &PgPool,
    email: &str,
    name: &str,
    role: &str,
    password_hash: &str,
) -> DbResult<Uuid> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO staff_users (id, email, full_name, role, password_hash) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (email) DO UPDATE SET full_name = EXCLUDED.full_name, role = EXCLUDED.role,
                password_hash = EXCLUDED.password_hash, active = true
         RETURNING id",
        Uuid::now_v7(),
        email,
        name,
        role,
        password_hash,
    )
    .fetch_one(pool)
    .await?)
}

pub async fn set_staff_active(pool: &PgPool, id: Uuid, active: bool) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE staff_users SET active = $2 WHERE id = $1",
        id,
        active
    )
    .execute(pool)
    .await?
    .rows_affected();
    if !active {
        sqlx::query!(
            "UPDATE staff_sessions SET revoked_at = now() WHERE staff_id = $1 AND revoked_at IS NULL",
            id
        )
        .execute(pool)
        .await?;
    }
    Ok(n > 0)
}

pub async fn create_staff_session(
    pool: &PgPool,
    staff_id: Uuid,
    token_hash: &[u8],
    ip: Option<&str>,
    ua: Option<&str>,
    hours: i64,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO staff_sessions (id, staff_id, token_hash, ip, user_agent, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(hours => $6::int))",
        Uuid::now_v7(),
        staff_id,
        token_hash,
        ip,
        ua,
        i32::try_from(hours).unwrap_or(12),
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "UPDATE staff_users SET last_login_at = now() WHERE id = $1",
        staff_id
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Membro ativo dono da sessão válida.
pub async fn resolve_staff_session(pool: &PgPool, token_hash: &[u8]) -> DbResult<Option<Staff>> {
    Ok(sqlx::query_as!(
        Staff,
        "UPDATE staff_sessions s SET last_seen_at = now()
           FROM staff_users u
          WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()
            AND u.id = s.staff_id AND u.active
         RETURNING u.id, u.email, u.full_name, u.role, u.active, u.last_login_at",
        token_hash
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn revoke_staff_session(pool: &PgPool, token_hash: &[u8]) -> DbResult<()> {
    sqlx::query!(
        "UPDATE staff_sessions SET revoked_at = now() WHERE token_hash = $1",
        token_hash
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn staff_log(
    pool: &PgPool,
    staff: Uuid,
    action: &str,
    tenant: Option<Uuid>,
    detail: &serde_json::Value,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO staff_audit (id, staff_id, action, tenant_id, detail) VALUES ($1, $2, $3, $4, $5)",
        Uuid::now_v7(),
        staff,
        action,
        tenant,
        detail,
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StaffEvent {
    pub id: Uuid,
    pub staff_name: Option<String>,
    pub action: String,
    pub tenant_id: Option<Uuid>,
    pub tenant_name: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub detail: Option<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub occurred_at: OffsetDateTime,
}

pub async fn staff_events(
    pool: &PgPool,
    tenant: Option<Uuid>,
    limit: i64,
) -> DbResult<Vec<StaffEvent>> {
    Ok(sqlx::query_as!(
        StaffEvent,
        r#"SELECT a.id, s.full_name AS "staff_name?", a.action, a.tenant_id, d.name AS "tenant_name?",
                  a.detail, a.occurred_at
             FROM staff_audit a
             LEFT JOIN staff_users s ON s.id = a.staff_id
             LEFT JOIN tenant_directory d ON d.tenant_id = a.tenant_id
            WHERE ($1::uuid IS NULL OR a.tenant_id = $1)
            ORDER BY a.occurred_at DESC LIMIT $2"#,
        tenant,
        limit,
    )
    .fetch_all(pool)
    .await?)
}

// ---------------------------------------------------------------- salões

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TenantRow {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub status: String,
    pub plan: Option<String>,
    pub price_cents: Option<i64>,
    pub business_type: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub trial_ends_at: Option<OffsetDateTime>,
    pub professionals: i64,
    pub appointments_30d: i64,
    pub orders_30d: i64,
    pub first_appointment: bool,
    pub first_order: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub last_activity_at: Option<OffsetDateTime>,
    pub owner_email: Option<String>,
}

pub async fn tenants(
    r: &mut StaffRead,
    q: Option<&str>,
    status: Option<&str>,
) -> DbResult<Vec<TenantRow>> {
    let like = q
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.replace('%', "\\%").replace('_', "\\_")));
    Ok(sqlx::query_as!(
        TenantRow,
        r#"SELECT t.id, t.name, t.slug::text AS "slug!", t.status, s.plan AS "plan?", s.price_cents AS "price_cents?",
                  t.business_type, t.created_at, t.trial_ends_at,
                  (SELECT count(*) FROM professionals p WHERE p.tenant_id = t.id AND p.active AND p.deleted_at IS NULL) AS "professionals!",
                  (SELECT count(*) FROM appointments a WHERE a.tenant_id = t.id AND a.created_at > now() - interval '30 days' AND a.deleted_at IS NULL) AS "appointments_30d!",
                  (SELECT count(*) FROM orders o WHERE o.tenant_id = t.id AND o.billed_at > now() - interval '30 days') AS "orders_30d!",
                  EXISTS (SELECT 1 FROM appointments a WHERE a.tenant_id = t.id) AS "first_appointment!",
                  EXISTS (SELECT 1 FROM orders o WHERE o.tenant_id = t.id AND o.billed_at IS NOT NULL) AS "first_order!",
                  (SELECT max(e.occurred_at) FROM audit_events e WHERE e.tenant_id = t.id) AS last_activity_at,
                  (SELECT u.email FROM users u WHERE u.tenant_id = t.id AND u.role = 'owner' AND u.deleted_at IS NULL ORDER BY u.created_at LIMIT 1) AS owner_email
             FROM tenants t
             LEFT JOIN LATERAL (SELECT plan, price_cents FROM subscriptions s WHERE s.tenant_id = t.id
                                 ORDER BY s.created_at DESC LIMIT 1) s ON true
            WHERE t.deleted_at IS NULL
              AND ($1::text IS NULL OR t.name ILIKE $1 OR t.slug::text ILIKE $1
                   OR EXISTS (SELECT 1 FROM users u WHERE u.tenant_id = t.id AND u.email ILIKE $1))
              AND ($2::text IS NULL OR t.status = $2)
            ORDER BY t.created_at DESC LIMIT 500"#,
        like,
        status,
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Usage {
    pub clients: i64,
    pub users: i64,
    pub appointments_30d: i64,
    pub online_bookings_30d: i64,
    pub orders_30d: i64,
    pub sales_30d_cents: i64,
    pub messages_30d: i64,
    pub messages_failed_30d: i64,
    pub webhooks: i64,
    pub api_keys: i64,
}

pub async fn usage(r: &mut StaffRead, t: Uuid) -> DbResult<Usage> {
    Ok(sqlx::query_as!(
        Usage,
        r#"SELECT
            (SELECT count(*) FROM clients WHERE tenant_id = $1 AND deleted_at IS NULL) AS "clients!",
            (SELECT count(*) FROM users WHERE tenant_id = $1 AND deleted_at IS NULL AND active) AS "users!",
            (SELECT count(*) FROM appointments WHERE tenant_id = $1 AND created_at > now() - interval '30 days' AND deleted_at IS NULL) AS "appointments_30d!",
            (SELECT count(*) FROM appointments WHERE tenant_id = $1 AND origin = 'online' AND created_at > now() - interval '30 days') AS "online_bookings_30d!",
            (SELECT count(*) FROM orders WHERE tenant_id = $1 AND billed_at > now() - interval '30 days') AS "orders_30d!",
            (SELECT COALESCE(sum(total_cents), 0)::bigint FROM orders WHERE tenant_id = $1 AND billed_at > now() - interval '30 days' AND status = 'billed') AS "sales_30d_cents!",
            (SELECT count(*) FROM outbound_messages WHERE tenant_id = $1 AND created_at > now() - interval '30 days') AS "messages_30d!",
            (SELECT count(*) FROM outbound_messages WHERE tenant_id = $1 AND created_at > now() - interval '30 days' AND status = 'failed') AS "messages_failed_30d!",
            (SELECT count(*) FROM webhook_endpoints WHERE tenant_id = $1 AND active) AS "webhooks!",
            (SELECT count(*) FROM api_keys WHERE tenant_id = $1 AND revoked_at IS NULL) AS "api_keys!""#,
        t
    )
    .fetch_one(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct InvoiceRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_name: String,
    pub kind: String,
    pub plan: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: time::Date,
    pub amount_cents: i64,
    pub status: String,
    pub method: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub paid_at: Option<OffsetDateTime>,
    pub refunded_cents: i64,
}

pub async fn invoices(
    r: &mut StaffRead,
    tenant: Option<Uuid>,
    status: Option<&str>,
) -> DbResult<Vec<InvoiceRow>> {
    Ok(sqlx::query_as!(
        InvoiceRow,
        r#"SELECT i.id, i.tenant_id, t.name AS tenant_name, i.kind, i.plan, i.due_on, i.amount_cents,
                  i.status, i.method, i.paid_at, i.refunded_cents
             FROM subscription_invoices i JOIN tenants t ON t.id = i.tenant_id
            WHERE ($1::uuid IS NULL OR i.tenant_id = $1) AND ($2::text IS NULL OR i.status = $2)
            ORDER BY i.due_on DESC, i.created_at DESC LIMIT 300"#,
        tenant,
        status,
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Overview {
    pub tenants: i64,
    pub trial: i64,
    pub active: i64,
    pub past_due: i64,
    pub read_only: i64,
    pub cancelled: i64,
    /// Receita mensal recorrente: assinaturas ativas ou em atraso.
    pub mrr_cents: i64,
    pub signups_30d: i64,
    pub open_invoices_cents: i64,
}

pub async fn overview(r: &mut StaffRead) -> DbResult<Overview> {
    Ok(sqlx::query_as!(
        Overview,
        r#"SELECT count(*) AS "tenants!",
                  count(*) FILTER (WHERE t.status = 'trial') AS "trial!",
                  count(*) FILTER (WHERE t.status = 'active') AS "active!",
                  count(*) FILTER (WHERE t.status = 'past_due') AS "past_due!",
                  count(*) FILTER (WHERE t.status = 'read_only') AS "read_only!",
                  count(*) FILTER (WHERE t.status = 'cancelled') AS "cancelled!",
                  (SELECT COALESCE(sum(s.price_cents), 0)::bigint FROM subscriptions s
                    WHERE s.status IN ('active', 'past_due')) AS "mrr_cents!",
                  count(*) FILTER (WHERE t.created_at > now() - interval '30 days') AS "signups_30d!",
                  (SELECT COALESCE(sum(amount_cents), 0)::bigint FROM subscription_invoices WHERE status = 'open') AS "open_invoices_cents!"
             FROM tenants t WHERE t.deleted_at IS NULL"#
    )
    .fetch_one(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MessageHealth {
    pub channel: String,
    pub total: i64,
    pub sent: i64,
    pub delivered: i64,
    pub failed: i64,
    pub queued: i64,
    pub simulated: i64,
}

pub async fn message_health(r: &mut StaffRead, hours: i32) -> DbResult<Vec<MessageHealth>> {
    Ok(sqlx::query_as!(
        MessageHealth,
        r#"SELECT channel, count(*) AS "total!",
                  count(*) FILTER (WHERE status IN ('sent', 'delivered', 'read')) AS "sent!",
                  count(*) FILTER (WHERE status IN ('delivered', 'read')) AS "delivered!",
                  count(*) FILTER (WHERE status = 'failed') AS "failed!",
                  count(*) FILTER (WHERE status = 'queued') AS "queued!",
                  count(*) FILTER (WHERE status = 'simulated') AS "simulated!"
             FROM outbound_messages
            WHERE created_at > now() - make_interval(hours => $1)
            GROUP BY channel ORDER BY channel"#,
        hours
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FailingTenant {
    pub tenant_id: Uuid,
    pub tenant_name: String,
    pub failed: i64,
    pub total: i64,
    pub last_error: Option<String>,
}

pub async fn failing_tenants(r: &mut StaffRead, hours: i32) -> DbResult<Vec<FailingTenant>> {
    Ok(sqlx::query_as!(
        FailingTenant,
        r#"SELECT m.tenant_id, t.name AS tenant_name,
                  count(*) FILTER (WHERE m.status = 'failed') AS "failed!", count(*) AS "total!",
                  (array_agg(m.error ORDER BY m.created_at DESC) FILTER (WHERE m.error IS NOT NULL))[1] AS last_error
             FROM outbound_messages m JOIN tenants t ON t.id = m.tenant_id
            WHERE m.created_at > now() - make_interval(hours => $1)
            GROUP BY m.tenant_id, t.name
           HAVING count(*) FILTER (WHERE m.status = 'failed') > 0
            ORDER BY 3 DESC LIMIT 20"#,
        hours
    )
    .fetch_all(r.conn())
    .await?)
}

/// Plano atual de um salão (para avaliar flags), pela transação do salão.
pub async fn current_plan(tx: &mut TenantTx) -> DbResult<String> {
    Ok(
        sqlx::query_scalar!("SELECT plan FROM subscriptions ORDER BY created_at DESC LIMIT 1")
            .fetch_optional(tx.conn())
            .await?
            .unwrap_or_else(|| "equipe".into()),
    )
}

// ---------------------------------------------------------------- flags

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Flag {
    pub key: String,
    pub description: String,
    pub enabled: bool,
    pub plans: Vec<String>,
    pub rollout_pct: i32,
    pub overrides_on: i64,
    pub overrides_off: i64,
}

pub async fn flags(pool: &PgPool) -> DbResult<Vec<Flag>> {
    Ok(sqlx::query_as!(
        Flag,
        r#"SELECT f.key, f.description, f.enabled, f.plans, f.rollout_pct,
                  (SELECT count(*) FROM tenant_feature_flags o WHERE o.key = f.key AND o.enabled) AS "overrides_on!",
                  (SELECT count(*) FROM tenant_feature_flags o WHERE o.key = f.key AND NOT o.enabled) AS "overrides_off!"
             FROM feature_flags f ORDER BY f.key"#
    )
    .fetch_all(pool)
    .await?)
}

pub async fn upsert_flag(
    pool: &PgPool,
    key: &str,
    description: &str,
    enabled: bool,
    plans: &[String],
    rollout_pct: i32,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO feature_flags (key, description, enabled, plans, rollout_pct) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (key) DO UPDATE SET description = EXCLUDED.description, enabled = EXCLUDED.enabled,
                plans = EXCLUDED.plans, rollout_pct = EXCLUDED.rollout_pct, updated_at = now()",
        key,
        description,
        enabled,
        plans,
        rollout_pct,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_flag(pool: &PgPool, key: &str) -> DbResult<bool> {
    Ok(
        sqlx::query!("DELETE FROM feature_flags WHERE key = $1", key)
            .execute(pool)
            .await?
            .rows_affected()
            > 0,
    )
}

pub async fn set_override(
    pool: &PgPool,
    tenant: Uuid,
    key: &str,
    enabled: Option<bool>,
    staff: Uuid,
) -> DbResult<()> {
    match enabled {
        Some(v) => {
            sqlx::query!(
                "INSERT INTO tenant_feature_flags (tenant_id, key, enabled, set_by) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (tenant_id, key) DO UPDATE SET enabled = EXCLUDED.enabled, set_by = EXCLUDED.set_by, set_at = now()",
                tenant,
                key,
                v,
                staff,
            )
            .execute(pool)
            .await?;
        }
        None => {
            sqlx::query!(
                "DELETE FROM tenant_feature_flags WHERE tenant_id = $1 AND key = $2",
                tenant,
                key
            )
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

/// Flags com o ajuste do salão, se houver: (flag, ajuste).
pub async fn flags_for(pool: &PgPool, tenant: Uuid) -> DbResult<Vec<(Flag, Option<bool>)>> {
    let overrides: Vec<(String, bool)> = sqlx::query!(
        "SELECT key, enabled FROM tenant_feature_flags WHERE tenant_id = $1",
        tenant
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| (r.key, r.enabled))
    .collect();
    Ok(flags(pool)
        .await?
        .into_iter()
        .map(|f| {
            let o = overrides.iter().find(|(k, _)| *k == f.key).map(|(_, v)| *v);
            (f, o)
        })
        .collect())
}

// ---------------------------------------------------------------- suporte

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Grant {
    pub id: Uuid,
    pub granted_by_name: Option<String>,
    pub note: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub revoked_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn grants(tx: &mut TenantTx) -> DbResult<Vec<Grant>> {
    Ok(sqlx::query_as!(
        Grant,
        r#"SELECT g.id, u.full_name AS "granted_by_name?", g.note, g.expires_at, g.revoked_at, g.created_at
             FROM support_grants g LEFT JOIN users u ON u.id = g.granted_by
            ORDER BY g.created_at DESC LIMIT 10"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn grant(tx: &mut TenantTx, by: Uuid, hours: i64, note: &str) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "UPDATE support_grants SET revoked_at = now() WHERE revoked_at IS NULL AND expires_at > now()"
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "INSERT INTO support_grants (tenant_id, id, granted_by, note, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(hours => $5::int))",
        tenant,
        id,
        by,
        note,
        i32::try_from(hours).unwrap_or(24),
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Revoga a autorização e encerra as sessões de suporte abertas.
pub async fn revoke_grants(tx: &mut TenantTx) -> DbResult<u64> {
    let n = sqlx::query!(
        "UPDATE support_grants SET revoked_at = now() WHERE revoked_at IS NULL AND expires_at > now()"
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE tenant_id = $1 AND staff_id IS NOT NULL AND revoked_at IS NULL",
        tenant
    )
    .execute(tx.conn())
    .await?;
    Ok(n)
}

/// Autorização vigente (vista pelo backoffice).
pub async fn active_grant(r: &mut StaffRead, tenant: Uuid) -> DbResult<Option<OffsetDateTime>> {
    Ok(sqlx::query_scalar!(
        "SELECT expires_at FROM support_grants
          WHERE tenant_id = $1 AND revoked_at IS NULL AND expires_at > now()
          ORDER BY expires_at DESC LIMIT 1",
        tenant
    )
    .fetch_optional(r.conn())
    .await?)
}

/// Dono principal do salão, para a sessão de suporte.
pub async fn owner_of(r: &mut StaffRead, tenant: Uuid) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM users WHERE tenant_id = $1 AND role = 'owner' AND deleted_at IS NULL AND active
          ORDER BY created_at LIMIT 1",
        tenant
    )
    .fetch_optional(r.conn())
    .await?)
}

/// Sessão do app aberta pela equipe de suporte (dura no máximo até o fim da autorização).
pub async fn create_support_session(
    pool: &PgPool,
    tenant: Uuid,
    user: Uuid,
    staff: Uuid,
    token_hash: &[u8],
    expires_at: OffsetDateTime,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO sessions (id, tenant_id, user_id, token_hash, user_agent, expires_at, staff_id)
         VALUES ($1, $2, $3, $4, 'Suporte Mayas', $5, $6)",
        Uuid::now_v7(),
        tenant,
        user,
        token_hash,
        expires_at,
        staff,
    )
    .execute(pool)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- status

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StatusUpdate {
    pub id: Uuid,
    pub status: String,
    pub message: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Incident {
    pub id: Uuid,
    pub title: String,
    pub impact: String,
    pub status: String,
    pub components: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub resolved_at: Option<OffsetDateTime>,
    pub updates: Vec<StatusUpdate>,
}

/// Incidentes abertos e os dos últimos `days` dias, com as atualizações.
pub async fn incidents(pool: &PgPool, days: i32) -> DbResult<Vec<Incident>> {
    let rows = sqlx::query!(
        r#"SELECT id, title, impact, status, components, started_at, resolved_at FROM status_incidents
            WHERE resolved_at IS NULL OR started_at > now() - make_interval(days => $1)
            ORDER BY resolved_at IS NULL DESC, started_at DESC LIMIT 100"#,
        days
    )
    .fetch_all(pool)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let updates = sqlx::query!(
        "SELECT id, incident_id, status, message, created_at FROM status_updates
          WHERE incident_id = ANY($1) ORDER BY created_at DESC",
        &ids
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Incident {
            updates: updates
                .iter()
                .filter(|u| u.incident_id == r.id)
                .map(|u| StatusUpdate {
                    id: u.id,
                    status: u.status.clone(),
                    message: u.message.clone(),
                    created_at: u.created_at,
                })
                .collect(),
            id: r.id,
            title: r.title,
            impact: r.impact,
            status: r.status,
            components: r.components,
            started_at: r.started_at,
            resolved_at: r.resolved_at,
        })
        .collect())
}

pub async fn create_incident(
    pool: &PgPool,
    title: &str,
    impact: &str,
    status: &str,
    components: &[String],
    message: &str,
    staff: Uuid,
) -> DbResult<Uuid> {
    let id = Uuid::now_v7();
    let mut tx = pool.begin().await?;
    sqlx::query!(
        "INSERT INTO status_incidents (id, title, impact, status, components, created_by, resolved_at)
         VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $4 = 'resolved' THEN now() END)",
        id,
        title,
        impact,
        status,
        components,
        staff,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO status_updates (id, incident_id, status, message, created_by) VALUES ($1, $2, $3, $4, $5)",
        Uuid::now_v7(),
        id,
        status,
        message,
        staff,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn update_incident(
    pool: &PgPool,
    id: Uuid,
    status: &str,
    message: &str,
    staff: Uuid,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query!(
        "UPDATE status_incidents SET status = $2,
                resolved_at = CASE WHEN $2 = 'resolved' THEN COALESCE(resolved_at, now()) END
          WHERE id = $1",
        id,
        status,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Ok(false);
    }
    sqlx::query!(
        "INSERT INTO status_updates (id, incident_id, status, message, created_by) VALUES ($1, $2, $3, $4, $5)",
        Uuid::now_v7(),
        id,
        status,
        message,
        staff,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}
