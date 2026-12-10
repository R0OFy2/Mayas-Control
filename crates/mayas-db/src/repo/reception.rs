//! Recepção (AG-14, AG-16): link da tela da recepção, fila do dia e check-in.

use serde::Serialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub const TOKEN_KIND: &str = "reception";
/// Link do QR de check-in: separado do link da tela, que é da equipe.
pub const CHECKIN_KIND: &str = "reception_checkin";

/// Apaga os links anteriores da tela da recepção (só um vale por vez).
pub async fn revoke_links(tx: &mut TenantTx) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM public_tokens WHERE tenant_id = $1 AND kind IN ($2, $3)",
        tenant,
        TOKEN_KIND,
        CHECKIN_KIND
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Quando o link atual foi criado e até quando vale.
pub async fn current_link(tx: &mut TenantTx) -> DbResult<Option<(OffsetDateTime, OffsetDateTime)>> {
    let tenant = tx.tenant().into_uuid();
    let r = sqlx::query!(
        "SELECT created_at, expires_at FROM public_tokens
         WHERE tenant_id = $1 AND kind = $2 AND expires_at > now()
         ORDER BY created_at DESC LIMIT 1",
        tenant,
        TOKEN_KIND
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.map(|r| (r.created_at, r.expires_at)))
}

#[derive(Debug, Clone)]
pub struct QueueRow {
    pub appointment_id: Uuid,
    pub status: String,
    pub client_name: Option<String>,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_color: String,
    pub service_name: String,
    pub start_min: i32,
    pub duration_min: i32,
    pub arrived_at: Option<OffsetDateTime>,
}

/// Itens do dia na ordem do horário.
pub async fn queue(tx: &mut TenantTx, tz: &str, day: Date) -> DbResult<Vec<QueueRow>> {
    Ok(sqlx::query_as!(
        QueueRow,
        r#"SELECT a.id AS appointment_id, a.status, c.full_name AS "client_name?",
                  p.id AS professional_id, p.display_name AS professional_name, p.color AS professional_color,
                  s.name AS service_name,
                  (extract(epoch FROM (i.starts_at AT TIME ZONE $1)::time) / 60)::int AS "start_min!",
                  (extract(epoch FROM i.ends_at - i.starts_at) / 60)::int AS "duration_min!",
                  a.arrived_at
           FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
                JOIN services s ON s.id = i.service_id
                JOIN professionals p ON p.id = i.professional_id
                LEFT JOIN clients c ON c.id = a.client_id
           WHERE a.deleted_at IS NULL
             AND i.starts_at >= ($2::date::timestamp AT TIME ZONE $1)
             AND i.starts_at < (($2::date + 1)::timestamp AT TIME ZONE $1)
           ORDER BY i.starts_at, p.display_name"#,
        tz,
        day
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub appointment_id: Uuid,
    pub status: String,
    pub client_name: String,
    pub start_min: i32,
}

/// Agendamentos de hoje de quem tem esse telefone (E.164, como é gravado).
pub async fn candidates(
    tx: &mut TenantTx,
    tz: &str,
    day: Date,
    phone: &str,
) -> DbResult<Vec<Candidate>> {
    Ok(sqlx::query_as!(
        Candidate,
        r#"SELECT a.id AS appointment_id, a.status, c.full_name AS client_name,
                  min((extract(epoch FROM (i.starts_at AT TIME ZONE $1)::time) / 60)::int) AS "start_min!"
           FROM appointments a JOIN clients c ON c.id = a.client_id
                JOIN appointment_items i ON i.appointment_id = a.id
           WHERE a.deleted_at IS NULL AND c.deleted_at IS NULL
             AND (c.phone = $3 OR c.phone2 = $3)
             AND i.starts_at >= ($2::date::timestamp AT TIME ZONE $1)
             AND i.starts_at < (($2::date + 1)::timestamp AT TIME ZONE $1)
           GROUP BY a.id, a.status, c.full_name
           ORDER BY 4"#,
        tz,
        day,
        phone
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Marca a chegada: status vira Aguardando. Falso se já tinha chegado.
pub async fn mark_arrived(tx: &mut TenantTx, appointment: Uuid, via: &str) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE appointments SET status = 'waiting', arrived_at = now(), arrived_via = $2,
                updated_at = now(), version = version + 1
         WHERE id = $1 AND deleted_at IS NULL AND status IN ('unconfirmed', 'confirmed')",
        appointment,
        via
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Usuários das profissionais do atendimento (para avisar no celular).
pub async fn professional_users(tx: &mut TenantTx, appointment: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT p.user_id AS "user_id!" FROM appointment_items i
           JOIN professionals p ON p.id = i.professional_id
           WHERE i.appointment_id = $1 AND p.user_id IS NOT NULL"#,
        appointment
    )
    .fetch_all(tx.conn())
    .await?)
}
