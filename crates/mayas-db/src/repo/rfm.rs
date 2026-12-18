//! Segmentação RFM das clientes (CL-08): recência, frequência e valor das
//! comandas faturadas nos últimos 12 meses.

use mayas_domain::clients::{self as dom, RfmInput};
use serde::Serialize;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientRfm {
    pub recency_days: i32,
    pub frequency: i32,
    pub monetary_cents: i64,
    pub r: i16,
    pub f: i16,
    pub m: i16,
    pub segment: String,
}

/// Recalcula o RFM do salão inteiro; devolve quantas clientes têm nota.
pub async fn recompute(tx: &mut TenantTx) -> DbResult<usize> {
    let rows = sqlx::query!(
        r#"SELECT o.client_id AS "client_id!",
                  (current_date - max(o.billed_at)::date) AS "recency!",
                  count(*) AS "frequency!",
                  sum(o.total_cents)::bigint AS "monetary!"
           FROM orders o
           WHERE o.status = 'billed' AND o.client_id IS NOT NULL
             AND o.billed_at > now() - interval '365 days'
           GROUP BY o.client_id"#
    )
    .fetch_all(tx.conn())
    .await?;
    let inputs: Vec<RfmInput> = rows
        .iter()
        .map(|r| RfmInput {
            recency_days: i64::from(r.recency),
            frequency: r.frequency,
            monetary_cents: r.monetary,
        })
        .collect();
    let scores = dom::rfm(&inputs);
    sqlx::query!("DELETE FROM client_rfm")
        .execute(tx.conn())
        .await?;
    let tenant = tx.tenant().into_uuid();
    let ids: Vec<Uuid> = rows.iter().map(|r| r.client_id).collect();
    let rec: Vec<i32> = rows.iter().map(|r| r.recency).collect();
    let fre: Vec<i32> = inputs
        .iter()
        .map(|x| i32::try_from(x.frequency).unwrap_or(i32::MAX))
        .collect();
    let mon: Vec<i64> = inputs.iter().map(|x| x.monetary_cents).collect();
    let r: Vec<i16> = scores.iter().map(|s| i16::from(s.r)).collect();
    let f: Vec<i16> = scores.iter().map(|s| i16::from(s.f)).collect();
    let m: Vec<i16> = scores.iter().map(|s| i16::from(s.m)).collect();
    let seg: Vec<String> = scores
        .iter()
        .map(|s| s.segment.as_str().to_owned())
        .collect();
    sqlx::query!(
        r#"INSERT INTO client_rfm (tenant_id, client_id, recency_days, frequency, monetary_cents, r, f, m, segment)
           SELECT $1, * FROM unnest($2::uuid[], $3::int[], $4::int[], $5::bigint[], $6::int2[], $7::int2[], $8::int2[], $9::text[])"#,
        tenant,
        &ids,
        &rec,
        &fre,
        &mon,
        &r,
        &f,
        &m,
        &seg
    )
    .execute(tx.conn())
    .await?;
    Ok(ids.len())
}

/// Precisa recalcular (nunca calculado ou há mais de 20 h).
pub async fn stale(tx: &mut TenantTx) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(max(computed_at) < now() - interval '20 hours', true) AS "s!" FROM client_rfm"#
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, client: Uuid) -> DbResult<Option<ClientRfm>> {
    Ok(sqlx::query_as!(
        ClientRfm,
        "SELECT recency_days, frequency, monetary_cents, r, f, m, segment FROM client_rfm WHERE client_id = $1",
        client
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Clientes e faturamento por segmento, e quando foi calculado.
pub async fn summary(
    tx: &mut TenantTx,
) -> DbResult<(Vec<(String, i64, i64)>, Option<time::OffsetDateTime>)> {
    let rows = sqlx::query!(
        r#"SELECT segment, count(*) AS "n!", coalesce(sum(monetary_cents), 0)::bigint AS "total!"
           FROM client_rfm c
           WHERE EXISTS (SELECT 1 FROM clients x WHERE x.id = c.client_id AND x.deleted_at IS NULL)
           GROUP BY segment"#
    )
    .fetch_all(tx.conn())
    .await?;
    let at = sqlx::query_scalar!("SELECT max(computed_at) FROM client_rfm")
        .fetch_one(tx.conn())
        .await?;
    Ok((
        rows.into_iter()
            .map(|r| (r.segment, r.n, r.total))
            .collect(),
        at,
    ))
}
