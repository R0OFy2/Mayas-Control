//! Google e Instagram (MK-13): canais ligados, situação no parceiro e
//! reservas feitas pelo Google.

use mayas_domain::listing::Settings;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT listing_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET listing_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct ChannelRow {
    pub channel: String,
    pub status: String,
    pub external_id: Option<String>,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub synced_at: Option<OffsetDateTime>,
}

pub async fn channels(tx: &mut TenantTx) -> DbResult<Vec<ChannelRow>> {
    Ok(sqlx::query_as!(
        ChannelRow,
        "SELECT channel, status, external_id, error, synced_at FROM listing_channels ORDER BY channel"
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_channel(
    tx: &mut TenantTx,
    channel: &str,
    status: &str,
    external_id: Option<&str>,
    error: Option<&str>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO listing_channels (tenant_id, id, channel, status, external_id, error, synced_at)
           VALUES ($1, $2, $3, $4, $5, $6, now())
           ON CONFLICT (tenant_id, channel) DO UPDATE
              SET status = EXCLUDED.status, external_id = coalesce(EXCLUDED.external_id, listing_channels.external_id),
                  error = EXCLUDED.error, synced_at = now()"#,
        tenant,
        Uuid::now_v7(),
        channel,
        status,
        external_id,
        error
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn is_live(tx: &mut TenantTx, channel: &str) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM listing_channels WHERE channel = $1 AND status = 'live') AS "e!""#,
        channel
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Tipo do negócio (categoria no Google).
pub async fn business_type(tx: &mut TenantTx) -> DbResult<String> {
    Ok(sqlx::query_scalar!(
        "SELECT business_type FROM tenants WHERE id = current_setting('app.tenant_id', true)::uuid"
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
pub struct OriginCount {
    pub origin: String,
    pub appointments: i64,
    pub cancelled: i64,
}

/// Agendamentos criados nos últimos 30 dias por origem (canais online).
pub async fn origins(tx: &mut TenantTx) -> DbResult<Vec<OriginCount>> {
    Ok(sqlx::query_as!(
        OriginCount,
        r#"SELECT origin AS "origin!", count(*) AS "appointments!",
                  count(*) FILTER (WHERE status = 'cancelled') AS "cancelled!"
           FROM appointments
           WHERE deleted_at IS NULL AND origin IN ('online', 'google', 'instagram', 'whatsapp')
             AND created_at > now() - interval '30 days'
           GROUP BY origin ORDER BY origin"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Dia e minuto locais de um instante (segundos Unix).
pub async fn local_of(tx: &mut TenantTx, tz: &str, unix: i64) -> DbResult<(Date, i64)> {
    let r = sqlx::query!(
        r#"SELECT (to_timestamp($1::bigint) AT TIME ZONE $2)::date AS "d!",
                  (extract(hour FROM to_timestamp($1::bigint) AT TIME ZONE $2) * 60
                   + extract(minute FROM to_timestamp($1::bigint) AT TIME ZONE $2))::bigint AS "m!""#,
        unix,
        tz
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.d, r.m))
}

/// Instante (segundos Unix) de um dia e minuto locais.
pub async fn unix_of(tx: &mut TenantTx, tz: &str, day: Date, minute: i64) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT extract(epoch FROM ($1::date + make_interval(mins => $2::int)) AT TIME ZONE $3)::bigint AS "s!""#,
        day,
        i32::try_from(minute).unwrap_or(0),
        tz
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn booking_by_token(tx: &mut TenantTx, token: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT appointment_id FROM partner_bookings WHERE partner = 'google' AND idempotency_token = $1",
        token
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn insert_booking(tx: &mut TenantTx, token: &str, appointment: Uuid) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO partner_bookings (tenant_id, id, partner, idempotency_token, appointment_id) VALUES ($1, $2, 'google', $3, $4)",
        tenant,
        Uuid::now_v7(),
        token,
        appointment
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct PartnerAppointment {
    pub id: Uuid,
    pub status: String,
    pub client_id: Option<Uuid>,
    pub service_id: Uuid,
    pub professional_id: Uuid,
    pub starts_at: OffsetDateTime,
    pub ends_at: OffsetDateTime,
}

/// Agendamento feito pelo Google (só os que vieram de lá).
pub async fn partner_appointment(
    tx: &mut TenantTx,
    id: Uuid,
) -> DbResult<Option<PartnerAppointment>> {
    Ok(sqlx::query_as!(
        PartnerAppointment,
        r#"SELECT a.id, a.status, a.client_id, i.service_id, i.professional_id, i.starts_at, i.ends_at
           FROM partner_bookings pb JOIN appointments a ON a.id = pb.appointment_id
           JOIN LATERAL (SELECT * FROM appointment_items x WHERE x.appointment_id = a.id ORDER BY x.sort_order LIMIT 1) i ON true
           WHERE pb.appointment_id = $1 AND a.deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}
