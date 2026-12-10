//! Agenda (AG-01 a AG-12). Datas e minutos chegam no fuso do salão (`tz`);
//! o banco converte para `timestamptz`.

use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

/// Fuso do salão (ex.: `America/Sao_Paulo`).
pub async fn timezone(tx: &mut TenantTx) -> DbResult<String> {
    Ok(sqlx::query_scalar!("SELECT timezone FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}

/// Data de hoje e minuto atual no fuso do salão.
pub async fn local_now(tx: &mut TenantTx, tz: &str) -> DbResult<(Date, i32)> {
    let r = sqlx::query!(
        r#"SELECT (now() AT TIME ZONE $1)::date AS "d!",
                  (extract(epoch FROM (now() AT TIME ZONE $1)::time) / 60)::int AS "m!""#,
        tz
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.d, r.m))
}

pub async fn default_unit(tx: &mut TenantTx) -> DbResult<Uuid> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM units ORDER BY created_at LIMIT 1")
            .fetch_one(tx.conn())
            .await?,
    )
}

// ---- Configurações da grade ----

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct AgendaSettings {
    /// Intervalo da grade em minutos (5 a 60).
    pub slot_min: i32,
    /// Primeira e última hora visíveis (minutos do dia).
    pub day_start_min: i32,
    pub day_end_min: i32,
    /// Cor por status (hex). Ausente = cor padrão do design system.
    #[schema(value_type = Object)]
    pub status_colors: serde_json::Map<String, serde_json::Value>,
    /// Antecedência mínima do agendamento online, em minutos.
    pub online_min_notice_min: i32,
    /// Até quantos dias à frente o cliente pode agendar online.
    pub online_max_days: i32,
    /// Cliente pode cancelar online até N horas antes.
    pub online_cancel_hours: i32,
}

impl Default for AgendaSettings {
    fn default() -> Self {
        Self {
            slot_min: 15,
            day_start_min: 8 * 60,
            day_end_min: 21 * 60,
            status_colors: serde_json::Map::new(),
            online_min_notice_min: 120,
            online_max_days: 60,
            online_cancel_hours: 12,
        }
    }
}

pub async fn settings(tx: &mut TenantTx) -> DbResult<AgendaSettings> {
    let v = sqlx::query_scalar!(
        r#"SELECT agenda_settings AS "s: Json<serde_json::Value>" FROM tenants"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn save_settings(tx: &mut TenantTx, s: &AgendaSettings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET agenda_settings = $1",
        Json(s) as Json<&AgendaSettings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Leitura da grade ----

/// Um serviço na grade (bloco da agenda).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AgendaItem {
    pub id: Uuid,
    pub appointment_id: Uuid,
    pub service_id: Uuid,
    pub service_name: String,
    pub professional_id: Uuid,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub client_phone: Option<String>,
    pub status: String,
    pub origin: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    pub start_min: i32,
    pub duration_min: i32,
    pub processing_offset_min: i32,
    pub processing_min: i32,
    pub price_cents: i64,
    pub fit_in: bool,
    pub notes: String,
    pub recurrence_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub appointment_version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AgendaQuery {
    /// Primeiro dia (AAAA-MM-DD).
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    /// Último dia, inclusive.
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    pub professional_id: Option<Uuid>,
    pub status: Option<String>,
    pub client_id: Option<Uuid>,
}

#[allow(clippy::too_many_arguments)]
pub async fn items(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    professional: Option<Uuid>,
    status: Option<&str>,
    client: Option<Uuid>,
    appointment: Option<Uuid>,
) -> DbResult<Vec<AgendaItem>> {
    Ok(sqlx::query_as!(
        AgendaItem,
        r#"SELECT i.id, i.appointment_id, i.service_id, s.name AS service_name, i.professional_id,
                  a.client_id, c.full_name AS "client_name?", c.phone AS "client_phone?", a.status, a.origin,
                  (i.starts_at AT TIME ZONE $1)::date AS "day!",
                  (extract(epoch FROM (i.starts_at AT TIME ZONE $1)::time) / 60)::int AS "start_min!",
                  (extract(epoch FROM i.ends_at - i.starts_at) / 60)::int AS "duration_min!",
                  i.processing_offset_min, i.processing_min, i.price_cents, i.fit_in, a.notes,
                  a.recurrence_id, a.order_id, a.version AS appointment_version
           FROM appointment_items i
           JOIN appointments a ON a.id = i.appointment_id
           JOIN services s ON s.id = i.service_id
           LEFT JOIN clients c ON c.id = a.client_id
           WHERE a.deleted_at IS NULL
             AND ($7::uuid IS NOT NULL OR (
                    i.starts_at >= ($2::date::timestamp AT TIME ZONE $1)
                AND i.starts_at < (($3::date + 1)::timestamp AT TIME ZONE $1)))
             AND ($4::uuid IS NULL OR i.professional_id = $4)
             AND ($5::text IS NULL OR a.status = $5)
             AND ($6::uuid IS NULL OR a.client_id = $6)
             AND ($7::uuid IS NULL OR a.id = $7)
           ORDER BY i.starts_at, i.sort_order"#,
        tz,
        from,
        to,
        professional,
        status,
        client,
        appointment
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Block {
    pub id: Uuid,
    pub professional_id: Option<Uuid>,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    pub start_min: i32,
    pub end_min: i32,
    pub reason: String,
    pub recurrence_id: Option<Uuid>,
}

/// Bloqueios que tocam os dias pedidos. Bloqueios de vários dias aparecem
/// uma vez por dia, recortados (00:00 a 24:00).
pub async fn blocks(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    professional: Option<Uuid>,
) -> DbResult<Vec<Block>> {
    Ok(sqlx::query_as!(
        Block,
        r#"SELECT b.id, b.professional_id, d::date AS "day!",
                  greatest(0, (extract(epoch FROM (b.starts_at AT TIME ZONE $1) - d) / 60))::int AS "start_min!",
                  least(1440, (extract(epoch FROM (b.ends_at AT TIME ZONE $1) - d) / 60))::int AS "end_min!",
                  b.reason, b.recurrence_id
           FROM agenda_blocks b
           CROSS JOIN generate_series($2::date::timestamp, $3::date::timestamp, interval '1 day') d
           WHERE b.deleted_at IS NULL
             AND b.starts_at < ((d + interval '1 day') AT TIME ZONE $1)
             AND b.ends_at > (d AT TIME ZONE $1)
             AND ($4::uuid IS NULL OR b.professional_id IS NULL OR b.professional_id = $4)
           ORDER BY d, b.starts_at"#,
        tz,
        from,
        to,
        professional
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Ocupação de uma profissional num dia, para checar conflito: (início,
/// duração, deslocamento da pausa, pausa). `except` ignora um agendamento
/// (o que está sendo remarcado).
pub async fn busy(
    tx: &mut TenantTx,
    tz: &str,
    professional: Uuid,
    day: Date,
    except_appointment: Option<Uuid>,
    except_item: Option<Uuid>,
) -> DbResult<Vec<(i64, i64, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT (extract(epoch FROM (i.starts_at AT TIME ZONE $1) - $3::date::timestamp) / 60)::bigint AS "s!",
                  (extract(epoch FROM i.ends_at - i.starts_at) / 60)::bigint AS "d!",
                  i.processing_offset_min::bigint AS "po!", i.processing_min::bigint AS "p!"
           FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
           WHERE a.deleted_at IS NULL AND a.status NOT IN ('cancelled', 'no_show')
             AND i.professional_id = $2
             AND i.starts_at < (($3::date + 1)::timestamp AT TIME ZONE $1)
             AND i.ends_at > ($3::date::timestamp AT TIME ZONE $1)
             AND ($4::uuid IS NULL OR a.id <> $4)
             AND ($5::uuid IS NULL OR i.id <> $5)"#,
        tz,
        professional,
        day,
        except_appointment,
        except_item
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.s, r.d, r.po, r.p)).collect())
}

/// Uso de recursos físicos num dia (AG-13): (recurso, início, duração) de
/// cada item cujo serviço usa o recurso. O recurso fica ocupado o atendimento
/// inteiro, inclusive na pausa (a cliente continua na cadeira/sala).
pub async fn resource_usage(
    tx: &mut TenantTx,
    tz: &str,
    day: Date,
    except_appointment: Option<Uuid>,
    except_item: Option<Uuid>,
) -> DbResult<Vec<(Uuid, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT sr.resource_id,
                  (extract(epoch FROM (i.starts_at AT TIME ZONE $1) - $2::date::timestamp) / 60)::bigint AS "s!",
                  (extract(epoch FROM i.ends_at - i.starts_at) / 60)::bigint AS "d!"
           FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
                JOIN service_resources sr ON sr.service_id = i.service_id
           WHERE a.deleted_at IS NULL AND a.status NOT IN ('cancelled', 'no_show')
             AND i.starts_at < (($2::date + 1)::timestamp AT TIME ZONE $1)
             AND i.ends_at > ($2::date::timestamp AT TIME ZONE $1)
             AND ($3::uuid IS NULL OR a.id <> $3)
             AND ($4::uuid IS NULL OR i.id <> $4)"#,
        tz,
        day,
        except_appointment,
        except_item
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.resource_id, r.s, r.d))
        .collect())
}

/// Agenda de um recurso: quem está usando cada recurso no período.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ResourceBooking {
    pub resource_id: Uuid,
    pub appointment_id: Uuid,
    pub item_id: Uuid,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub day: Date,
    pub start_min: i32,
    pub duration_min: i32,
    pub status: String,
    pub service_name: String,
    pub professional_name: String,
    pub client_name: Option<String>,
}

pub async fn resource_bookings(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<ResourceBooking>> {
    Ok(sqlx::query_as!(
        ResourceBooking,
        r#"SELECT sr.resource_id, a.id AS appointment_id, i.id AS item_id,
                  (i.starts_at AT TIME ZONE $1)::date AS "day!",
                  (extract(epoch FROM (i.starts_at AT TIME ZONE $1)::time) / 60)::int AS "start_min!",
                  (extract(epoch FROM i.ends_at - i.starts_at) / 60)::int AS "duration_min!",
                  a.status, s.name AS service_name, p.display_name AS professional_name,
                  c.full_name AS "client_name?"
           FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
                JOIN service_resources sr ON sr.service_id = i.service_id
                JOIN services s ON s.id = i.service_id
                JOIN professionals p ON p.id = i.professional_id
                LEFT JOIN clients c ON c.id = a.client_id
           WHERE a.deleted_at IS NULL AND a.status NOT IN ('cancelled', 'no_show')
             AND i.starts_at >= ($2::date::timestamp AT TIME ZONE $1)
             AND i.starts_at < (($3::date + 1)::timestamp AT TIME ZONE $1)
           ORDER BY i.starts_at"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Escrita ----

#[derive(Debug, Clone)]
pub struct NewItem {
    pub id: Uuid,
    pub service_id: Uuid,
    pub professional_id: Uuid,
    pub day: Date,
    pub start_min: i32,
    pub duration_min: i32,
    pub processing_offset_min: i32,
    pub processing_min: i32,
    pub price_cents: i64,
    pub fit_in: bool,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_appointment(
    tx: &mut TenantTx,
    id: Uuid,
    unit: Uuid,
    client: Option<Uuid>,
    status: &str,
    origin: &str,
    notes: &str,
    recurrence: Option<Uuid>,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO appointments (tenant_id, id, unit_id, client_id, status, origin, notes, recurrence_id, created_by,
               confirmed_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $5 = 'confirmed' THEN now() END)"#,
        tenant,
        id,
        unit,
        client,
        status,
        origin,
        notes,
        recurrence,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn insert_item(
    tx: &mut TenantTx,
    tz: &str,
    appointment: Uuid,
    it: &NewItem,
    sort: i32,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO appointment_items (tenant_id, id, appointment_id, service_id, professional_id, starts_at, ends_at,
               processing_offset_min, processing_min, price_cents, fit_in, sort_order)
           VALUES ($1, $2, $3, $4, $5,
                   ($6::date + make_interval(mins => $7)) AT TIME ZONE $12,
                   ($6::date + make_interval(mins => $7 + $8)) AT TIME ZONE $12,
                   $9, $10, $11, $13, $14)"#,
        tenant,
        it.id,
        appointment,
        it.service_id,
        it.professional_id,
        it.day,
        it.start_min,
        it.duration_min,
        it.processing_offset_min,
        it.processing_min,
        it.price_cents,
        tz,
        it.fit_in,
        sort
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn delete_items(tx: &mut TenantTx, appointment: Uuid) -> DbResult<()> {
    sqlx::query!(
        "DELETE FROM appointment_items WHERE appointment_id = $1",
        appointment
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Remarca um serviço (arrastar na grade).
#[allow(clippy::too_many_arguments)]
pub async fn move_item(
    tx: &mut TenantTx,
    tz: &str,
    item: Uuid,
    professional: Uuid,
    day: Date,
    start_min: i32,
    duration_min: i32,
    fit_in: bool,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE appointment_items SET professional_id = $2,
                  starts_at = ($3::date + make_interval(mins => $4)) AT TIME ZONE $6,
                  ends_at = ($3::date + make_interval(mins => $4 + $5)) AT TIME ZONE $6,
                  fit_in = $7
           WHERE id = $1"#,
        item,
        professional,
        day,
        start_min,
        duration_min,
        tz,
        fit_in
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Appointment {
    pub id: Uuid,
    pub client_id: Option<Uuid>,
    pub status: String,
    pub origin: String,
    pub notes: String,
    pub recurrence_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub cancel_reason: Option<String>,
    /// Cliente pediu para remarcar pelo link do lembrete.
    #[serde(with = "time::serde::rfc3339::option")]
    pub reschedule_requested_at: Option<OffsetDateTime>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

pub async fn appointment(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Appointment>> {
    Ok(sqlx::query_as!(
        Appointment,
        r#"SELECT a.id, a.client_id, a.status, a.origin, a.notes, a.recurrence_id, a.order_id, a.cancel_reason,
                  a.reschedule_requested_at, a.created_by, u.full_name AS "created_by_name?", a.created_at, a.version
           FROM appointments a LEFT JOIN users u ON u.id = a.created_by
           WHERE a.id = $1 AND a.deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Id do agendamento de um item.
pub async fn item_appointment(tx: &mut TenantTx, item: Uuid) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT i.appointment_id FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
         WHERE i.id = $1 AND a.deleted_at IS NULL",
        item
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn update_appointment(
    tx: &mut TenantTx,
    id: Uuid,
    client: Option<Uuid>,
    notes: &str,
    expected: i64,
) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE appointments SET client_id = $3, notes = $4 WHERE id = $1 AND version = $2 AND deleted_at IS NULL",
        id,
        expected,
        client,
        notes
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

/// Encosta no agendamento para subir a versão (remarcação de item).
pub async fn touch(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE appointments SET updated_at = now(), reschedule_requested_at = NULL WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    reason: Option<&str>,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE appointments SET status = $2,
                  cancel_reason = CASE WHEN $2 IN ('cancelled', 'no_show') THEN $3 ELSE NULL END,
                  cancelled_at = CASE WHEN $2 IN ('cancelled', 'no_show') THEN now() ELSE NULL END,
                  confirmed_at = CASE WHEN $2 = 'confirmed' THEN coalesce(confirmed_at, now()) ELSE confirmed_at END,
                  arrived_at = CASE WHEN $2 IN ('unconfirmed', 'confirmed') THEN NULL
                                    WHEN $2 = 'waiting' THEN coalesce(arrived_at, now()) ELSE arrived_at END,
                  arrived_via = CASE WHEN $2 IN ('unconfirmed', 'confirmed') THEN NULL
                                     WHEN $2 = 'waiting' THEN coalesce(arrived_via, 'reception') ELSE arrived_via END
           WHERE id = $1"#,
        id,
        status,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn soft_delete(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE appointments SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Agendamentos futuros de uma recorrência a partir de `day` (inclusive).
pub async fn recurrence_from(
    tx: &mut TenantTx,
    tz: &str,
    recurrence: Uuid,
    day: Date,
) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT a.id FROM appointments a JOIN appointment_items i ON i.appointment_id = a.id
           WHERE a.recurrence_id = $1 AND a.deleted_at IS NULL AND a.status NOT IN ('billed')
             AND (i.starts_at AT TIME ZONE $2)::date >= $3"#,
        recurrence,
        tz,
        day
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Bloqueios ----

#[allow(clippy::too_many_arguments)]
pub async fn create_block(
    tx: &mut TenantTx,
    tz: &str,
    id: Uuid,
    professional: Option<Uuid>,
    day: Date,
    start_min: i32,
    end_min: i32,
    reason: &str,
    recurrence: Option<Uuid>,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO agenda_blocks (tenant_id, id, professional_id, starts_at, ends_at, reason, recurrence_id, created_by)
           VALUES ($1, $2, $3, ($4::date + make_interval(mins => $5)) AT TIME ZONE $7,
                   ($4::date + make_interval(mins => $6)) AT TIME ZONE $7, $8, $9, $10)"#,
        tenant,
        id,
        professional,
        day,
        start_min,
        end_min,
        tz,
        reason,
        recurrence,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn delete_block(tx: &mut TenantTx, id: Uuid, whole_series: bool) -> DbResult<u64> {
    let n = sqlx::query!(
        r#"UPDATE agenda_blocks SET deleted_at = now()
           WHERE deleted_at IS NULL AND (id = $1 OR ($2 AND recurrence_id IS NOT NULL
                 AND recurrence_id = (SELECT recurrence_id FROM agenda_blocks WHERE id = $1)))"#,
        id,
        whole_series
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(n)
}

// ---- Lista de espera ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct WaitEntry {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub client_phone: Option<String>,
    pub service_id: Uuid,
    pub service_name: String,
    pub duration_min: i32,
    pub professional_id: Option<Uuid>,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub from_date: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub to_date: Date,
    pub period: String,
    pub notes: String,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub offered_at: Option<OffsetDateTime>,
    pub offer_professional_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub offer_starts_at: Option<OffsetDateTime>,
    pub appointment_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn waitlist(
    tx: &mut TenantTx,
    open_only: bool,
    id: Option<Uuid>,
) -> DbResult<Vec<WaitEntry>> {
    Ok(sqlx::query_as!(
        WaitEntry,
        r#"SELECT w.id, w.client_id, c.full_name AS client_name, c.phone AS client_phone, w.service_id,
                  s.name AS service_name, s.duration_min, w.professional_id, w.from_date, w.to_date, w.period,
                  w.notes, w.status, w.offered_at, w.offer_professional_id, w.offer_starts_at, w.appointment_id,
                  w.created_at
           FROM waitlist w JOIN clients c ON c.id = w.client_id JOIN services s ON s.id = w.service_id
           WHERE ($1::bool IS NOT TRUE OR w.status IN ('waiting', 'offered'))
             AND ($2::uuid IS NULL OR w.id = $2)
           ORDER BY w.created_at"#,
        open_only,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

#[allow(clippy::too_many_arguments)]
pub async fn add_wait(
    tx: &mut TenantTx,
    id: Uuid,
    client: Uuid,
    service: Uuid,
    professional: Option<Uuid>,
    from: Date,
    to: Date,
    period: &str,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO waitlist (tenant_id, id, client_id, service_id, professional_id, from_date, to_date, period, notes, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        tenant,
        id,
        client,
        service,
        professional,
        from,
        to,
        period,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn set_wait_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    appointment: Option<Uuid>,
) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE waitlist SET status = $2, appointment_id = coalesce($3, appointment_id) WHERE id = $1",
        id,
        status,
        appointment
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Marca a oferta de um horário para o pedido.
pub async fn offer_wait(
    tx: &mut TenantTx,
    tz: &str,
    id: Uuid,
    professional: Uuid,
    day: Date,
    start_min: i32,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE waitlist SET status = 'offered', offered_at = now(), offer_professional_id = $2,
                  offer_starts_at = ($3::date + make_interval(mins => $4)) AT TIME ZONE $5
           WHERE id = $1"#,
        id,
        professional,
        day,
        start_min,
        tz
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Oferta pendente vista no fuso do salão: (profissional, dia, minuto).
pub async fn offer_slot(
    tx: &mut TenantTx,
    tz: &str,
    id: Uuid,
) -> DbResult<Option<(Uuid, Date, i32)>> {
    let r = sqlx::query!(
        r#"SELECT offer_professional_id AS "p?", (offer_starts_at AT TIME ZONE $2)::date AS "d?",
                  (extract(epoch FROM (offer_starts_at AT TIME ZONE $2)::time) / 60)::int AS "m?"
           FROM waitlist WHERE id = $1 AND status = 'offered'"#,
        id,
        tz
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.and_then(|r| Some((r.p?, r.d?, r.m?))))
}

/// Outros pedidos que receberam a mesma oferta (expiram quando alguém leva).
pub async fn same_offer(tx: &mut TenantTx, id: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT w2.id FROM waitlist w JOIN waitlist w2
             ON w2.offer_professional_id = w.offer_professional_id AND w2.offer_starts_at = w.offer_starts_at
           WHERE w.id = $1 AND w2.id <> w.id AND w2.status = 'offered'"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Mensagens e links públicos ----

#[allow(clippy::too_many_arguments)]
pub async fn enqueue_message(
    tx: &mut TenantTx,
    channel: &str,
    recipient: &str,
    client: Option<Uuid>,
    kind: &str,
    body: &str,
    reference: Option<(&str, Uuid)>,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO outbound_messages (tenant_id, id, channel, recipient, client_id, kind, body, ref_type, ref_id)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        id,
        channel,
        recipient,
        client,
        kind,
        body,
        reference.map(|r| r.0),
        reference.map(|r| r.1)
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OutboundMessage {
    pub id: Uuid,
    pub channel: String,
    pub recipient: String,
    pub kind: String,
    pub body: String,
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn messages_for(
    tx: &mut TenantTx,
    ref_type: &str,
    ref_id: Uuid,
) -> DbResult<Vec<OutboundMessage>> {
    Ok(sqlx::query_as!(
        OutboundMessage,
        "SELECT id, channel, recipient, kind, body, status, created_at FROM outbound_messages
         WHERE ref_type = $1 AND ref_id = $2 ORDER BY created_at",
        ref_type,
        ref_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn create_public_token(
    tx: &mut TenantTx,
    token_hash: &str,
    kind: &str,
    ref_id: Uuid,
    expires_at: OffsetDateTime,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO public_tokens (token_hash, tenant_id, kind, ref_id, expires_at) VALUES ($1, $2, $3, $4, $5)",
        token_hash,
        tenant,
        kind,
        ref_id,
        expires_at
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Link público válido: (salão, referência). Fora de transação de tenant.
pub async fn resolve_public_token(
    pool: &crate::PgPool,
    token_hash: &str,
    kind: &str,
) -> DbResult<Option<(Uuid, Uuid)>> {
    let r = sqlx::query!(
        "SELECT tenant_id, ref_id FROM public_tokens
         WHERE token_hash = $1 AND kind = $2 AND used_at IS NULL AND expires_at > now()",
        token_hash,
        kind
    )
    .fetch_optional(pool)
    .await?;
    Ok(r.map(|r| (r.tenant_id, r.ref_id)))
}

pub async fn use_public_token(tx: &mut TenantTx, token_hash: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE public_tokens SET used_at = now() WHERE token_hash = $1",
        token_hash
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Nome do salão para mensagens.
pub async fn salon_name(tx: &mut TenantTx) -> DbResult<String> {
    Ok(sqlx::query_scalar!("SELECT name FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}
