//! Ranking da equipe (CO-10): regras do salão e avaliações por profissional.

use mayas_domain::ranking::Settings;
use sqlx::types::Json;
use time::Date;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT team_ranking AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET team_ranking = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Média das notas (0 a 10, ×100) e quantidade, por profissional, no período.
pub async fn ratings(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<(Uuid, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT professional_id AS "pid!", (avg(score) * 100)::bigint AS "avg!", count(*) AS "n!"
             FROM reviews
            WHERE professional_id IS NOT NULL
              AND (created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
            GROUP BY professional_id"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.pid, r.avg, r.n)).collect())
}
