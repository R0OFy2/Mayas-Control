//! Retrospectiva anual (RL-08): números do ano no fuso do salão.

use mayas_domain::retro::{Ranked, Year};
use time::Date;

use crate::{DbResult, TenantTx};

/// Anos com comandas fechadas (mais recente primeiro).
pub async fn years(tx: &mut TenantTx, tz: &str) -> DbResult<Vec<i32>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT extract(year FROM billed_at AT TIME ZONE $1)::int AS "y!"
           FROM orders WHERE status = 'billed' AND billed_at IS NOT NULL ORDER BY 1 DESC"#,
        tz
    )
    .fetch_all(tx.conn())
    .await?)
}

#[allow(clippy::too_many_lines)]
pub async fn year(tx: &mut TenantTx, tz: &str, year: i32, from: Date, to: Date) -> DbResult<Year> {
    let o = sqlx::query!(
        r#"WITH b AS (
               SELECT id, client_id, total_cents, (billed_at AT TIME ZONE $1)::date AS day
               FROM orders WHERE status = 'billed' AND (billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3)
           SELECT coalesce(sum(total_cents), 0)::bigint AS "revenue!", count(*) AS "orders!",
                  count(DISTINCT client_id) AS "clients!",
                  (SELECT count(*) FROM (SELECT client_id FROM b WHERE client_id IS NOT NULL
                                         GROUP BY client_id HAVING count(*) >= 2) r) AS "returning!",
                  (SELECT array_agg(coalesce(m.c, 0) ORDER BY g) FROM generate_series(1, 12) g
                     LEFT JOIN (SELECT extract(month FROM day)::int AS mo, sum(total_cents)::bigint AS c FROM b GROUP BY 1) m
                       ON m.mo = g) AS "by_month!: Vec<i64>",
                  (SELECT array_agg(coalesce(w.c, 0) ORDER BY g) FROM generate_series(1, 7) g
                     LEFT JOIN (SELECT extract(isodow FROM day)::int AS dw, count(*) AS c FROM b GROUP BY 1) w
                       ON w.dw = g) AS "by_weekday!: Vec<i64>",
                  (SELECT day FROM b GROUP BY day ORDER BY sum(total_cents) DESC, day LIMIT 1) AS best_day,
                  (SELECT sum(total_cents)::bigint FROM b GROUP BY day ORDER BY sum(total_cents) DESC, day LIMIT 1) AS best_cents
           FROM b"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    let new_clients = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM (
               SELECT client_id, min(billed_at) AS first FROM orders
               WHERE status = 'billed' AND client_id IS NOT NULL GROUP BY client_id) f
           WHERE (f.first AT TIME ZONE $1)::date BETWEEN $2 AND $3"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    let a = sqlx::query!(
        r#"WITH x AS (
               SELECT a.id, a.status, a.origin, min(i.starts_at) AS s,
                      sum(extract(epoch FROM i.ends_at - i.starts_at) / 60)::bigint AS mins
               FROM appointments a JOIN appointment_items i ON i.appointment_id = a.id
               WHERE a.deleted_at IS NULL GROUP BY a.id)
           SELECT count(*) FILTER (WHERE status NOT IN ('cancelled', 'no_show')) AS "done!",
                  count(*) FILTER (WHERE status = 'cancelled') AS "cancelled!",
                  count(*) FILTER (WHERE status = 'no_show') AS "no_show!",
                  count(*) FILTER (WHERE status NOT IN ('cancelled', 'no_show')
                                   AND origin IN ('online', 'google', 'instagram', 'whatsapp')) AS "online!",
                  coalesce(sum(mins) FILTER (WHERE status NOT IN ('cancelled', 'no_show')), 0)::bigint AS "mins!"
           FROM x WHERE (s AT TIME ZONE $1)::date BETWEEN $2 AND $3"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    let services = sqlx::query_as!(
        Ranked,
        r#"SELECT s.name AS "name!", count(*) AS "count!", coalesce(sum(i.net_cents), 0)::bigint AS "cents!"
           FROM orders o JOIN order_items i ON i.order_id = o.id JOIN services s ON s.id = i.service_id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3 AND i.kind = 'service'
           GROUP BY s.id, s.name ORDER BY 2 DESC, 3 DESC LIMIT 5"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    let pros = sqlx::query_as!(
        Ranked,
        r#"SELECT p.display_name AS "name!", count(*) AS "count!", coalesce(sum(i.net_cents), 0)::bigint AS "cents!"
           FROM orders o JOIN order_items i ON i.order_id = o.id JOIN professionals p ON p.id = i.professional_id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3 AND i.kind = 'service'
           GROUP BY p.id, p.display_name ORDER BY 2 DESC, 3 DESC LIMIT 5"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    let products = sqlx::query_as!(
        Ranked,
        r#"SELECT pr.name AS "name!", (sum(i.qty_milli) / 1000)::bigint AS "count!",
                  coalesce(sum(i.net_cents), 0)::bigint AS "cents!"
           FROM orders o JOIN order_items i ON i.order_id = o.id JOIN products pr ON pr.id = i.product_id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3 AND i.kind = 'product'
           GROUP BY pr.id, pr.name ORDER BY 2 DESC, 3 DESC LIMIT 5"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    let r = sqlx::query!(
        r#"SELECT count(*) AS "n!", (avg(score) * 10)::bigint AS avg10,
                  count(*) FILTER (WHERE score >= 9) AS "pro!", count(*) FILTER (WHERE score <= 6) AS "det!"
           FROM reviews WHERE (created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(Year {
        year,
        until: None,
        revenue_cents: o.revenue,
        orders: o.orders,
        appointments: a.done,
        cancelled: a.cancelled,
        no_shows: a.no_show,
        online_appointments: a.online,
        minutes_served: a.mins,
        clients: o.clients,
        new_clients,
        returning_clients: o.returning,
        by_month: o.by_month,
        by_weekday: o.by_weekday,
        top_services: services,
        top_professionals: pros,
        top_products: products,
        best_day: o.best_day.zip(o.best_cents),
        reviews: r.n,
        avg_score_x10: r.avg10.filter(|_| r.n > 0),
        promoters: r.pro,
        detractors: r.det,
    })
}
