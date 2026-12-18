//! Previsão de falta (AG-15): regras do salão e histórico das clientes.

use mayas_domain::noshow::{History, Settings};
use sqlx::types::Json;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT noshow_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET noshow_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Histórico dos últimos 2 anos de várias clientes, sem contar `skip`
/// (o próprio agendamento que está sendo avaliado). Clientes sem nenhum
/// agendamento não aparecem.
pub async fn histories(
    tx: &mut TenantTx,
    clients: &[Uuid],
    skip: Option<Uuid>,
) -> DbResult<Vec<(Uuid, History)>> {
    if clients.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query!(
        r#"WITH a AS (
               SELECT a.client_id, a.status, a.cancelled_at, a.cancel_reason,
                      (SELECT min(i.starts_at) FROM appointment_items i WHERE i.appointment_id = a.id) AS starts_at
               FROM appointments a
               WHERE a.client_id = ANY($1) AND a.deleted_at IS NULL
                 AND ($2::uuid IS NULL OR a.id <> $2)
           )
           SELECT client_id AS "client_id!",
                  count(*) FILTER (WHERE status = 'billed') AS "attended!",
                  count(*) FILTER (WHERE status = 'no_show') AS "no_show!",
                  count(*) FILTER (WHERE status = 'cancelled' AND cancelled_at IS NOT NULL
                                     AND cancelled_at > starts_at - interval '24 hours'
                                     AND coalesce(cancel_reason, '') <> 'Sinal não pago no prazo') AS "late!",
                  (current_date - max(starts_at) FILTER (WHERE status = 'billed')::date) AS days_since
           FROM a
           WHERE starts_at > now() - interval '2 years' AND starts_at < now()
           GROUP BY client_id"#,
        clients,
        skip
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.client_id,
                History {
                    attended: r.attended,
                    no_show: r.no_show,
                    late_cancel: r.late,
                    days_since_last: r.days_since.map(i64::from),
                },
            )
        })
        .collect())
}

/// Faltas e total de agendamentos já passados do salão nos últimos 12 meses.
pub async fn salon_rate(tx: &mut TenantTx) -> DbResult<(i64, i64)> {
    let r = sqlx::query!(
        r#"SELECT count(*) FILTER (WHERE a.status = 'no_show') AS "no_show!",
                  count(*) FILTER (WHERE a.status IN ('billed', 'no_show')) AS "total!"
           FROM appointments a
           WHERE a.deleted_at IS NULL
             AND EXISTS (SELECT 1 FROM appointment_items i WHERE i.appointment_id = a.id
                         AND i.starts_at > now() - interval '12 months' AND i.starts_at < now())"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.no_show, r.total))
}

/// Marca um sinal como pedido pela recepção ou pelo risco (não libera o
/// horário se vencer).
pub async fn mark_requested(
    tx: &mut TenantTx,
    deposit: Uuid,
    reason: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE online_deposits SET reason = $2, release_on_expiry = false, requested_by = $3 WHERE id = $1",
        deposit,
        reason,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
