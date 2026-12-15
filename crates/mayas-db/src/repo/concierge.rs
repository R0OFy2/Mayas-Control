//! Assistente de agendamento no WhatsApp (MK-12).

use mayas_domain::concierge::Settings;
use sqlx::types::Json;
use time::Date;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT assistant_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET assistant_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub struct Session {
    pub state: serde_json::Value,
    pub paused: bool,
    pub misses: i32,
}

/// Sessão da conversa (cria se não houver), travada para esta transação.
pub async fn session(tx: &mut TenantTx, conv: Uuid) -> DbResult<Session> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO assistant_sessions (tenant_id, id, conversation_id) VALUES ($1, $2, $3)
           ON CONFLICT (tenant_id, conversation_id) DO NOTHING"#,
        tenant,
        Uuid::now_v7(),
        conv
    )
    .execute(tx.conn())
    .await?;
    let r = sqlx::query!(
        r#"SELECT state AS "state: Json<serde_json::Value>", paused, misses
             FROM assistant_sessions WHERE conversation_id = $1 FOR UPDATE"#,
        conv
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(Session {
        state: r.state.0,
        paused: r.paused,
        misses: r.misses,
    })
}

pub async fn save(
    tx: &mut TenantTx,
    conv: Uuid,
    state: &serde_json::Value,
    misses: i32,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE assistant_sessions SET state = $2, misses = $3, handled = handled + 1 WHERE conversation_id = $1",
        conv,
        state,
        misses
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_paused(
    tx: &mut TenantTx,
    conv: Uuid,
    paused: bool,
    reason: Option<&str>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO assistant_sessions (tenant_id, id, conversation_id, paused, paused_reason)
           VALUES ($1, $2, $3, $4, $5)
           ON CONFLICT (tenant_id, conversation_id) DO UPDATE
              SET paused = EXCLUDED.paused, paused_reason = EXCLUDED.paused_reason,
                  state = '{"step":"idle"}', misses = 0"#,
        tenant,
        Uuid::now_v7(),
        conv,
        paused,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// (pausado, motivo) da conversa.
pub async fn paused(tx: &mut TenantTx, conv: Uuid) -> DbResult<Option<(bool, Option<String>)>> {
    Ok(sqlx::query!(
        "SELECT paused, paused_reason FROM assistant_sessions WHERE conversation_id = $1",
        conv
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.paused, r.paused_reason)))
}

#[derive(Debug, Clone)]
pub struct OnlineService {
    pub id: Uuid,
    pub name: String,
    pub price_type: String,
    pub price_cents: i64,
    pub duration_min: i32,
}

pub async fn services(tx: &mut TenantTx) -> DbResult<Vec<OnlineService>> {
    Ok(sqlx::query_as!(
        OnlineService,
        r#"SELECT id, name, price_type, price_cents, duration_min FROM services
            WHERE deleted_at IS NULL AND active AND bookable_online ORDER BY name"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn professionals(tx: &mut TenantTx) -> DbResult<Vec<(Uuid, String)>> {
    Ok(sqlx::query!(
        r#"SELECT id, display_name FROM professionals
            WHERE active AND takes_appointments AND bookable_online ORDER BY display_name"#
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.display_name))
    .collect())
}

#[derive(Debug, Clone)]
pub struct Upcoming {
    pub id: Uuid,
    pub day: Date,
    pub start_min: i32,
    pub services: Vec<Uuid>,
    pub service_names: String,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub minutes_until: i64,
}

/// Próximos horários (não cancelados) da cliente.
pub async fn upcoming(tx: &mut TenantTx, tz: &str, client: Uuid) -> DbResult<Vec<Upcoming>> {
    Ok(sqlx::query!(
        r#"SELECT a.id, (min(i.starts_at) AT TIME ZONE $1)::date AS "day!",
                  (extract(hour FROM min(i.starts_at) AT TIME ZONE $1) * 60
                   + extract(minute FROM min(i.starts_at) AT TIME ZONE $1))::int AS "start!",
                  array_agg(i.service_id ORDER BY i.sort_order) AS "services!",
                  string_agg(s.name, ' + ' ORDER BY i.sort_order) AS "names!",
                  (array_agg(i.professional_id ORDER BY i.sort_order))[1] AS "pro!",
                  (array_agg(p.display_name ORDER BY i.sort_order))[1] AS "pro_name!",
                  (extract(epoch FROM min(i.starts_at) - now()) / 60)::bigint AS "until!"
             FROM appointments a
             JOIN appointment_items i ON i.appointment_id = a.id
             JOIN services s ON s.id = i.service_id
             JOIN professionals p ON p.id = i.professional_id
            WHERE a.client_id = $2 AND a.deleted_at IS NULL AND a.status IN ('unconfirmed', 'confirmed')
            GROUP BY a.id
           HAVING min(i.starts_at) > now()
            ORDER BY min(i.starts_at) LIMIT 5"#,
        tz,
        client
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| Upcoming {
        id: r.id,
        day: r.day,
        start_min: r.start,
        services: r.services,
        service_names: r.names,
        professional_id: r.pro,
        professional_name: r.pro_name,
        minutes_until: r.until,
    })
    .collect())
}

#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
pub struct Stats {
    pub conversations: i64,
    pub booked: i64,
    pub rescheduled: i64,
    pub cancelled: i64,
    pub handoffs: i64,
}

/// Números dos últimos 30 dias (pela auditoria do assistente).
pub async fn stats(tx: &mut TenantTx) -> DbResult<Stats> {
    let r = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM assistant_sessions WHERE updated_at > now() - interval '30 days' AND handled > 0) AS "conv!",
             count(*) FILTER (WHERE action = 'assistant.booked') AS "booked!",
             count(*) FILTER (WHERE action = 'assistant.rescheduled') AS "resch!",
             count(*) FILTER (WHERE action = 'assistant.cancelled') AS "canc!",
             count(*) FILTER (WHERE action = 'assistant.handoff') AS "hand!"
           FROM audit_events WHERE action LIKE 'assistant.%' AND occurred_at > now() - interval '30 days'"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(Stats {
        conversations: r.conv,
        booked: r.booked,
        rescheduled: r.resch,
        cancelled: r.canc,
        handoffs: r.hand,
    })
}
