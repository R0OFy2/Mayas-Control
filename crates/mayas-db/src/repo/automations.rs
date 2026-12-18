//! Automações de mensagens (MK-04, MK-05) e saúde das mensagens (MK-06).

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Automation {
    pub id: Uuid,
    pub kind: String,
    pub enabled: bool,
    pub template: String,
    pub offset_value: i32,
    pub send_hour: i32,
    /// Mensagens que saíram nos últimos 30 dias.
    pub sent_30d: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub version: i64,
}

/// Padrão de um tipo: (tipo, ligada, modelo, deslocamento).
pub struct Default<'a> {
    pub kind: &'a str,
    pub enabled: bool,
    pub template: &'a str,
    pub offset: i32,
}

/// Cria as automações que faltam com os valores padrão.
pub async fn ensure(tx: &mut TenantTx, defaults: &[Default<'_>]) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    for d in defaults {
        sqlx::query!(
            "INSERT INTO automations (tenant_id, id, kind, enabled, template, offset_value)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (tenant_id, kind) DO NOTHING",
            tenant,
            Uuid::now_v7(),
            d.kind,
            d.enabled,
            d.template,
            d.offset
        )
        .execute(tx.conn())
        .await?;
    }
    Ok(())
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<Automation>> {
    Ok(sqlx::query_as!(
        Automation,
        r#"SELECT a.id, a.kind, a.enabled, a.template,
                  CASE WHEN a.kind = 'package_expiring' THEN t.package_warn_days ELSE a.offset_value END AS "offset_value!",
                  a.send_hour, a.updated_at, a.version,
                  (SELECT count(*) FROM automation_sends s WHERE s.kind = a.kind AND s.message_id IS NOT NULL
                     AND s.created_at > now() - interval '30 days') AS "sent_30d!"
           FROM automations a CROSS JOIN tenants t ORDER BY a.kind"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, kind: &str) -> DbResult<Option<Automation>> {
    Ok(list(tx).await?.into_iter().find(|a| a.kind == kind))
}

pub async fn update(
    tx: &mut TenantTx,
    kind: &str,
    enabled: bool,
    template: &str,
    offset: i32,
    send_hour: i32,
    expected: i64,
) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE automations SET enabled = $3, template = $4, offset_value = $5, send_hour = $6
         WHERE kind = $1 AND version = $2",
        kind,
        expected,
        enabled,
        template,
        offset,
        send_hour
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    if kind == "package_expiring" {
        sqlx::query!("UPDATE tenants SET package_warn_days = $1", offset)
            .execute(tx.conn())
            .await?;
    }
    Ok(())
}

/// Reserva o envio (tipo + chave). `false` se já saiu antes.
pub async fn claim(
    tx: &mut TenantTx,
    kind: &str,
    key: &str,
    client: Option<Uuid>,
) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    let n = sqlx::query!(
        "INSERT INTO automation_sends (tenant_id, kind, dedup_key, client_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
        tenant,
        kind,
        key,
        client
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

pub async fn set_claim_message(
    tx: &mut TenantTx,
    kind: &str,
    key: &str,
    message: Uuid,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE automation_sends SET message_id = $3 WHERE kind = $1 AND dedup_key = $2",
        kind,
        key,
        message
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Quem recebe ----

/// Destinatário de uma automação. `a` e `b` dependem do tipo (serviço,
/// texto de cuidados, valor...).
#[derive(Debug, Clone)]
pub struct Target {
    pub key: String,
    pub client_id: Uuid,
    pub name: String,
    pub phone: String,
    pub a: String,
    pub b: String,
    pub at: Option<OffsetDateTime>,
    /// Início no horário do salão.
    pub local: Option<time::PrimitiveDateTime>,
}

/// Agendamentos que começam nas próximas `hours` horas.
pub async fn reminders(tx: &mut TenantTx, tz: &str, hours: i32) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT a.id AS "id!", c.id AS "client_id!", c.full_name AS "name!", c.phone AS "phone!",
                  min(i.starts_at) AS "starts_at!", min(i.starts_at AT TIME ZONE $2) AS "local!",
                  string_agg(s.name, ' + ' ORDER BY i.starts_at) AS "services!",
                  string_agg(DISTINCT p.display_name, ', ') AS "pros!"
           FROM appointments a
           JOIN clients c ON c.id = a.client_id
           JOIN appointment_items i ON i.appointment_id = a.id
           JOIN services s ON s.id = i.service_id
           JOIN professionals p ON p.id = i.professional_id
           WHERE a.deleted_at IS NULL AND a.status IN ('unconfirmed', 'confirmed')
             AND a.created_at < now() - interval '5 minutes'
             AND mayas_can_message(c, false)
           GROUP BY a.id, c.id
           HAVING min(i.starts_at) > now() AND min(i.starts_at) <= now() + make_interval(hours => $1)"#,
        hours,
        tz
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.client_id,
            name: r.name,
            phone: r.phone,
            a: r.services,
            b: r.pros,
            at: Some(r.starts_at),
            local: Some(r.local),
        })
        .collect())
}

pub async fn birthdays(tx: &mut TenantTx, today: Date) -> DbResult<Vec<Target>> {
    let leap_alt = today.month() == time::Month::February
        && today.day() == 28
        && !time::util::is_leap_year(today.year());
    let rows = sqlx::query!(
        r#"SELECT c.id, c.full_name, c.phone AS "phone!" FROM clients c
           WHERE c.birthday IS NOT NULL AND mayas_can_message(c, true)
             AND ((extract(month FROM c.birthday)::int = $1 AND extract(day FROM c.birthday)::int = $2)
                  OR ($3 AND extract(month FROM c.birthday)::int = 2 AND extract(day FROM c.birthday)::int = 29))"#,
        i32::from(u8::from(today.month())),
        i32::from(today.day()),
        leap_alt
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: format!("{}:{}", r.id, today.year()),
            client_id: r.id,
            name: r.full_name,
            phone: r.phone,
            a: String::new(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

/// Última visita entre `since - 14 dias` e `since`, sem horário marcado.
pub async fn winback(tx: &mut TenantTx, tz: &str, since: Date) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.full_name, c.phone AS "phone!",
                  (max(v.visited_at) AT TIME ZONE $1)::date AS "last!"
           FROM clients c JOIN client_visits v ON v.client_id = c.id
           WHERE mayas_can_message(c, true)
             AND NOT EXISTS (
                 SELECT 1 FROM appointments a JOIN appointment_items i ON i.appointment_id = a.id
                 WHERE a.client_id = c.id AND a.deleted_at IS NULL
                   AND a.status IN ('unconfirmed', 'confirmed') AND i.starts_at > now())
           GROUP BY c.id
           HAVING (max(v.visited_at) AT TIME ZONE $1)::date BETWEEN $2::date - 14 AND $2::date"#,
        tz,
        since
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: format!("{}:{}", r.id, r.last),
            client_id: r.id,
            name: r.full_name,
            phone: r.phone,
            a: String::new(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

/// Comandas faturadas entre `day - 1` e `day` com serviço que tem texto de cuidados.
pub async fn care(tx: &mut TenantTx, tz: &str, day: Date) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT o.id AS "id!", c.id AS "client_id!", c.full_name AS "name!", c.phone AS "phone!",
                  string_agg(DISTINCT s.name, ' + ') AS "services!",
                  string_agg(DISTINCT s.post_care, ' ') AS "care!"
           FROM orders o
           JOIN clients c ON c.id = o.client_id
           JOIN order_items i ON i.order_id = o.id
           JOIN services s ON s.id = i.service_id
           WHERE o.status = 'billed' AND s.post_care <> ''
             AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2::date - 1 AND $2::date
             AND mayas_can_message(c, false)
           GROUP BY o.id, c.id"#,
        tz,
        day
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.client_id,
            name: r.name,
            phone: r.phone,
            a: r.services,
            b: r.care,
            at: None,
            local: None,
        })
        .collect())
}

/// Serviços cujo prazo de retorno vence entre `today - 2` e `today`, sem
/// visita posterior ao mesmo serviço nem horário marcado.
pub async fn returns(tx: &mut TenantTx, tz: &str, today: Date) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT i.id AS "id!", c.id AS "client_id!", c.full_name AS "name!", c.phone AS "phone!",
                  s.name AS "service!", s.return_message AS "custom!"
           FROM order_items i
           JOIN orders o ON o.id = i.order_id
           JOIN services s ON s.id = i.service_id
           JOIN clients c ON c.id = o.client_id
           WHERE o.status = 'billed' AND s.return_days IS NOT NULL
             AND ((o.billed_at AT TIME ZONE $1)::date + s.return_days) BETWEEN $2::date - 2 AND $2::date
             AND mayas_can_message(c, false)
             AND NOT EXISTS (
                 SELECT 1 FROM order_items i2 JOIN orders o2 ON o2.id = i2.order_id
                 WHERE o2.client_id = c.id AND o2.status = 'billed' AND i2.service_id = i.service_id
                   AND o2.billed_at > o.billed_at)
             AND NOT EXISTS (
                 SELECT 1 FROM appointments a JOIN appointment_items ai ON ai.appointment_id = a.id
                 WHERE a.client_id = c.id AND a.deleted_at IS NULL
                   AND a.status IN ('unconfirmed', 'confirmed') AND ai.starts_at > now())"#,
        tz,
        today
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.client_id,
            name: r.name,
            phone: r.phone,
            a: r.service,
            b: r.custom,
            at: None,
            local: None,
        })
        .collect())
}

/// Primeira visita nos últimos 3 dias.
pub async fn welcome(tx: &mut TenantTx) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.full_name, c.phone AS "phone!" FROM clients c
           JOIN client_visits v ON v.client_id = c.id
           WHERE mayas_can_message(c, false)
           GROUP BY c.id HAVING min(v.visited_at) > now() - interval '3 days'"#
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.id,
            name: r.full_name,
            phone: r.phone,
            a: String::new(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

/// Visitaram entre `day - 2` e `day` e nunca agendaram online.
pub async fn online_invite(tx: &mut TenantTx, tz: &str, day: Date) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT DISTINCT c.id, c.full_name, c.phone AS "phone!" FROM clients c
           JOIN client_visits v ON v.client_id = c.id
           WHERE mayas_can_message(c, true)
             AND (v.visited_at AT TIME ZONE $1)::date BETWEEN $2::date - 2 AND $2::date
             AND NOT EXISTS (SELECT 1 FROM appointments a WHERE a.client_id = c.id AND a.origin = 'online')"#,
        tz,
        day
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.id,
            name: r.full_name,
            phone: r.phone,
            a: String::new(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

/// Clientes com saldo devedor. `a` = valor em centavos.
pub async fn debtors(tx: &mut TenantTx) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.full_name, c.phone AS "phone!", sum(l.amount_cents)::bigint AS "owed!"
           FROM clients c JOIN client_ledger l ON l.client_id = c.id AND l.wallet = 'debt'
           WHERE mayas_can_message(c, false)
           GROUP BY c.id HAVING sum(l.amount_cents) > 0"#
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.id,
            name: r.full_name,
            phone: r.phone,
            a: r.owed.to_string(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

/// Comandas faturadas há `hours` horas (até 24 h a mais), sem avaliação e
/// sem recibo enviado.
pub async fn review_due(tx: &mut TenantTx, hours: i32) -> DbResult<Vec<Target>> {
    let rows = sqlx::query!(
        r#"SELECT o.id AS "id!", c.id AS "client_id!", c.full_name AS "name!", c.phone AS "phone!"
           FROM orders o JOIN clients c ON c.id = o.client_id
           WHERE o.status = 'billed'
             AND o.billed_at <= now() - make_interval(hours => $1)
             AND o.billed_at > now() - make_interval(hours => $1 + 24)
             AND mayas_can_message(c, false)
             AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.order_id = o.id)
             AND NOT EXISTS (SELECT 1 FROM outbound_messages m
                             WHERE m.kind = 'receipt' AND m.ref_type = 'order' AND m.ref_id = o.id)"#,
        hours
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Target {
            key: r.id.to_string(),
            client_id: r.client_id,
            name: r.name,
            phone: r.phone,
            a: String::new(),
            b: String::new(),
            at: None,
            local: None,
        })
        .collect())
}

pub async fn slug(tx: &mut TenantTx) -> DbResult<String> {
    Ok(sqlx::query_scalar!("SELECT slug FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}

// ---- Link público do horário (confirmar, remarcar, cancelar) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PublicItem {
    pub service: String,
    pub professional: String,
    pub professional_id: Uuid,
    /// Data e hora no horário do salão (dd/mm/aaaa, hh:mm).
    pub local_date: String,
    pub local_time: String,
    #[serde(skip)]
    pub day: Date,
    #[serde(with = "time::serde::rfc3339")]
    pub starts_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub ends_at: OffsetDateTime,
}

pub async fn public_items(
    tx: &mut TenantTx,
    tz: &str,
    appointment: Uuid,
) -> DbResult<Vec<PublicItem>> {
    Ok(sqlx::query_as!(
        PublicItem,
        r#"SELECT s.name AS service, p.display_name AS professional, i.professional_id,
                  to_char(i.starts_at AT TIME ZONE $2, 'DD/MM/YYYY') AS "local_date!",
                  to_char(i.starts_at AT TIME ZONE $2, 'HH24:MI') AS "local_time!",
                  (i.starts_at AT TIME ZONE $2)::date AS "day!", i.starts_at, i.ends_at
           FROM appointment_items i JOIN services s ON s.id = i.service_id
           JOIN professionals p ON p.id = i.professional_id
           WHERE i.appointment_id = $1 ORDER BY i.starts_at"#,
        appointment,
        tz
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn client_name(tx: &mut TenantTx, client: Uuid) -> DbResult<String> {
    Ok(
        sqlx::query_scalar!("SELECT full_name FROM clients WHERE id = $1", client)
            .fetch_one(tx.conn())
            .await?,
    )
}

pub async fn request_reschedule(tx: &mut TenantTx, appointment: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE appointments SET reschedule_requested_at = now() WHERE id = $1",
        appointment
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn reschedule_requested(
    tx: &mut TenantTx,
    appointment: Uuid,
) -> DbResult<Option<OffsetDateTime>> {
    Ok(sqlx::query_scalar!(
        "SELECT reschedule_requested_at FROM appointments WHERE id = $1",
        appointment
    )
    .fetch_one(tx.conn())
    .await?)
}

// ---- Saúde das mensagens ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Message {
    pub id: Uuid,
    pub channel: String,
    pub recipient: String,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub kind: String,
    pub body: String,
    pub status: String,
    pub error: Option<String>,
    pub attempts: i32,
    pub resent_from: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub resent_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub sent_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub delivered_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub read_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub failed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MessageFilter {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub channel: Option<String>,
    /// Dias para trás (padrão 7).
    pub days: Option<i32>,
    pub limit: Option<i64>,
}

pub async fn messages(tx: &mut TenantTx, f: &MessageFilter) -> DbResult<Vec<Message>> {
    Ok(sqlx::query_as!(
        Message,
        r#"SELECT m.id, m.channel, m.recipient, m.client_id, c.full_name AS "client_name?", m.kind, m.body,
                  m.status, m.error, m.attempts, m.resent_from, m.resent_at, m.sent_at, m.delivered_at,
                  m.read_at, m.failed_at, m.created_at
           FROM outbound_messages m LEFT JOIN clients c ON c.id = m.client_id
           WHERE m.created_at > now() - make_interval(days => $1)
             AND ($2::text IS NULL OR m.status = $2)
             AND ($3::text IS NULL OR m.kind = $3)
             AND ($4::text IS NULL OR m.channel = $4)
           ORDER BY m.created_at DESC LIMIT $5"#,
        f.days.unwrap_or(7).clamp(1, 90),
        f.status.as_deref(),
        f.kind.as_deref(),
        f.channel.as_deref(),
        f.limit.unwrap_or(200).clamp(1, 500)
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn message(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Message>> {
    Ok(sqlx::query_as!(
        Message,
        r#"SELECT m.id, m.channel, m.recipient, m.client_id, c.full_name AS "client_name?", m.kind, m.body,
                  m.status, m.error, m.attempts, m.resent_from, m.resent_at, m.sent_at, m.delivered_at,
                  m.read_at, m.failed_at, m.created_at
           FROM outbound_messages m LEFT JOIN clients c ON c.id = m.client_id WHERE m.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// (status, quantidade) dos últimos `days` dias.
pub async fn status_counts(tx: &mut TenantTx, days: i32) -> DbResult<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT status, count(*) AS "n!" FROM outbound_messages
           WHERE created_at > now() - make_interval(days => $1) GROUP BY status"#,
        days
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.status, r.n)).collect())
}

/// Falhas por tipo (para achar a automação com problema).
pub async fn failures_by_kind(tx: &mut TenantTx, days: i32) -> DbResult<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT kind, count(*) AS "n!" FROM outbound_messages
           WHERE status = 'failed' AND resent_at IS NULL AND created_at > now() - make_interval(days => $1)
           GROUP BY kind ORDER BY 2 DESC"#,
        days
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.kind, r.n)).collect())
}

/// Cópia de uma mensagem por outro canal. Marca a original como reenviada.
pub async fn resend(tx: &mut TenantTx, id: Uuid, channel: &str) -> DbResult<Uuid> {
    let new_id = Uuid::now_v7();
    let n = sqlx::query!(
        "INSERT INTO outbound_messages (tenant_id, id, channel, recipient, client_id, kind, body, ref_type, ref_id, resent_from)
         SELECT tenant_id, $2, $3, recipient, client_id, kind, body, ref_type, ref_id, id
         FROM outbound_messages WHERE id = $1",
        id,
        new_id,
        channel
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    sqlx::query!(
        "UPDATE outbound_messages SET resent_at = now() WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(new_id)
}

/// Aplica um aviso do provedor (o chamador confere se o status avança).
pub async fn apply_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    error: Option<&str>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE outbound_messages SET status = $2, error = coalesce($3, error),
                delivered_at = CASE WHEN $2 IN ('delivered', 'read') THEN coalesce(delivered_at, now()) ELSE delivered_at END,
                read_at = CASE WHEN $2 = 'read' THEN now() ELSE read_at END,
                failed_at = CASE WHEN $2 = 'failed' THEN now() ELSE failed_at END
         WHERE id = $1",
        id,
        status,
        error
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn status_of(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT status FROM outbound_messages WHERE id = $1", id)
            .fetch_optional(tx.conn())
            .await?,
    )
}

pub async fn sms_fallback(tx: &mut TenantTx) -> DbResult<bool> {
    Ok(sqlx::query_scalar!("SELECT sms_fallback FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}

pub async fn set_sms_fallback(tx: &mut TenantTx, on: bool) -> DbResult<()> {
    sqlx::query!("UPDATE tenants SET sms_fallback = $1", on)
        .execute(tx.conn())
        .await?;
    Ok(())
}

/// Registra o id do provedor (fora de RLS, para o aviso de status).
pub async fn register_provider_id(
    tx: &mut TenantTx,
    provider_id: &str,
    message: Uuid,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO message_directory (provider_id, tenant_id, message_id) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        provider_id,
        tenant,
        message
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// (salão, mensagem) de um id do provedor. Fora de transação de tenant.
pub async fn by_provider_id(
    pool: &crate::PgPool,
    provider_id: &str,
) -> DbResult<Option<(Uuid, Uuid)>> {
    let r = sqlx::query!(
        "SELECT tenant_id, message_id FROM message_directory WHERE provider_id = $1",
        provider_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(r.map(|r| (r.tenant_id, r.message_id)))
}
