//! Relatórios V1.5: profissionais (RL-05), vendas, estoque e mensagens
//! (RL-06), favoritos e envio agendado por e-mail (RL-07).

use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, PgPool, TenantTx};

// ---- Profissionais (RL-05) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProPerf {
    pub professional_id: Uuid,
    pub display_name: String,
    pub color: String,
    pub services: i64,
    pub services_cents: i64,
    pub products: i64,
    pub products_cents: i64,
    pub orders: i64,
    pub clients: i64,
    /// Clientes do período que já vieram ao menos duas vezes com ela (antes ou no período).
    pub returning_clients: i64,
    /// Clientes cuja primeira visita ao salão foi no período.
    pub new_clients: i64,
    pub commission_cents: i64,
}

pub async fn professionals(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Vec<ProPerf>> {
    Ok(sqlx::query_as!(
        ProPerf,
        r#"WITH it AS (
               SELECT i.professional_id AS pid, o.id AS oid, o.client_id AS cid, i.kind, i.net_cents, i.qty_milli
               FROM orders o JOIN order_items i ON i.order_id = o.id
               WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
                 AND i.professional_id IS NOT NULL AND ($4::uuid IS NULL OR i.professional_id = $4)
           ), cl AS (SELECT DISTINCT pid, cid FROM it WHERE cid IS NOT NULL)
           SELECT p.id AS "professional_id!", p.display_name AS "display_name!", p.color AS "color!",
                  coalesce((SELECT sum(qty_milli) / 1000 FROM it WHERE it.pid = p.id AND it.kind = 'service'), 0)::bigint AS "services!",
                  coalesce((SELECT sum(net_cents) FROM it WHERE it.pid = p.id AND it.kind = 'service'), 0)::bigint AS "services_cents!",
                  coalesce((SELECT sum(qty_milli) / 1000 FROM it WHERE it.pid = p.id AND it.kind = 'product'), 0)::bigint AS "products!",
                  coalesce((SELECT sum(net_cents) FROM it WHERE it.pid = p.id AND it.kind = 'product'), 0)::bigint AS "products_cents!",
                  (SELECT count(DISTINCT oid) FROM it WHERE it.pid = p.id) AS "orders!",
                  (SELECT count(*) FROM cl WHERE cl.pid = p.id) AS "clients!",
                  (SELECT count(*) FROM cl WHERE cl.pid = p.id AND (
                       SELECT count(DISTINCT o2.id) FROM orders o2 JOIN order_items i2 ON i2.order_id = o2.id
                       WHERE o2.status = 'billed' AND o2.client_id = cl.cid AND i2.professional_id = p.id
                         AND (o2.billed_at AT TIME ZONE $1)::date <= $3) >= 2) AS "returning_clients!",
                  (SELECT count(*) FROM cl WHERE cl.pid = p.id AND NOT EXISTS (
                       SELECT 1 FROM orders o3
                       WHERE o3.status = 'billed' AND o3.client_id = cl.cid
                         AND (o3.billed_at AT TIME ZONE $1)::date < $2)) AS "new_clients!",
                  coalesce((SELECT sum(c.amount_cents) FROM commission_entries c
                            WHERE c.professional_id = p.id AND c.status <> 'reversed'
                              AND c.competence_on BETWEEN $2 AND $3), 0)::bigint AS "commission_cents!"
           FROM professionals p
           WHERE p.deleted_at IS NULL AND ($4::uuid IS NULL OR p.id = $4)
             AND (p.active OR EXISTS (SELECT 1 FROM it WHERE it.pid = p.id))
           ORDER BY 5 DESC, 2"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Vendas (RL-06) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Slice {
    pub key: String,
    pub cents: i64,
    pub count: i64,
}

/// Vendas por categoria do catálogo (serviços e produtos separados).
pub async fn by_category(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<Slice>> {
    Ok(sqlx::query_as!(
        Slice,
        r#"SELECT (CASE i.kind WHEN 'service' THEN 'Serviços' WHEN 'product' THEN 'Produtos' ELSE 'Pacotes' END
                   || ' · ' || coalesce(c.name, 'Sem categoria')) AS "key!",
                  sum(i.net_cents)::bigint AS "cents!", (sum(i.qty_milli) / 1000)::bigint AS "count!"
           FROM orders o JOIN order_items i ON i.order_id = o.id
           LEFT JOIN services s ON s.id = i.service_id
           LEFT JOIN products pr ON pr.id = i.product_id
           LEFT JOIN catalog_categories c ON c.id = coalesce(s.category_id, pr.category_id)
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY 1 ORDER BY 2 DESC"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Recebido por forma de pagamento.
pub async fn by_method(tx: &mut TenantTx, tz: &str, from: Date, to: Date) -> DbResult<Vec<Slice>> {
    Ok(sqlx::query_as!(
        Slice,
        r#"SELECT coalesce(m.name, CASE p.kind WHEN 'credit' THEN 'Crédito da cliente' WHEN 'cashback' THEN 'Cashback'
                                               WHEN 'debt' THEN 'Fiado' ELSE p.kind END) AS "key!",
                  sum(p.amount_cents)::bigint AS "cents!", count(*) AS "count!"
           FROM orders o JOIN order_payments p ON p.order_id = o.id
           LEFT JOIN payment_methods m ON m.id = p.method_id
           WHERE o.status = 'billed' AND p.voided_at IS NULL
             AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY 1 ORDER BY 2 DESC"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Comandas e valor por dia da semana (0 = domingo) e por hora.
pub async fn by_weekday_hour(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<(i32, i32, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT extract(dow FROM o.billed_at AT TIME ZONE $1)::int AS "dow!",
                  extract(hour FROM o.billed_at AT TIME ZONE $1)::int AS "hour!",
                  sum(o.total_cents)::bigint AS "cents!", count(*) AS "n!"
           FROM orders o
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY 1, 2"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.dow, r.hour, r.cents, r.n))
        .collect())
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TopClient {
    pub client_id: Uuid,
    pub name: String,
    pub cents: i64,
    pub orders: i64,
}

pub async fn top_clients(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    limit: i64,
) -> DbResult<Vec<TopClient>> {
    Ok(sqlx::query_as!(
        TopClient,
        r#"SELECT c.id AS client_id, c.full_name AS name, sum(o.total_cents)::bigint AS "cents!", count(*) AS "orders!"
           FROM orders o JOIN clients c ON c.id = o.client_id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY c.id, c.full_name ORDER BY 3 DESC, 2 LIMIT $4"#,
        tz,
        from,
        to,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Estoque (RL-06) ----

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct StockNow {
    /// Valor do estoque a custo.
    pub value_cents: i64,
    pub products: i64,
    pub below_min: i64,
    pub lots_expiring_30d: i64,
    pub lots_expired: i64,
}

pub async fn stock_now(tx: &mut TenantTx, today: Date) -> DbResult<StockNow> {
    let r = sqlx::query!(
        r#"SELECT coalesce(sum(CASE WHEN b.qty_milli > 0
                                    THEN b.qty_milli * p.cost_cents / greatest(p.content_milli, 1) END), 0)::bigint AS "value!",
                  count(DISTINCT p.id) FILTER (WHERE b.qty_milli > 0) AS "products!",
                  (SELECT count(*) FROM products p2
                   WHERE p2.deleted_at IS NULL AND p2.active AND p2.min_stock_milli > 0
                     AND coalesce((SELECT sum(qty_milli) FROM stock_balances b2 WHERE b2.product_id = p2.id), 0) < p2.min_stock_milli) AS "below!"
           FROM stock_balances b JOIN products p ON p.id = b.product_id
           WHERE p.deleted_at IS NULL"#
    )
    .fetch_one(tx.conn())
    .await?;
    let lots = sqlx::query!(
        r#"SELECT count(*) FILTER (WHERE expires_on >= $1 AND expires_on <= $1 + 30) AS "soon!",
                  count(*) FILTER (WHERE expires_on < $1) AS "expired!"
           FROM (SELECT product_id, lot, expires_on FROM stock_movements
                 WHERE expires_on IS NOT NULL GROUP BY unit_id, product_id, lot, expires_on
                 HAVING sum(qty_milli) > 0) l"#,
        today
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(StockNow {
        value_cents: r.value,
        products: r.products,
        below_min: r.below,
        lots_expiring_30d: lots.soon,
        lots_expired: lots.expired,
    })
}

/// Movimentos do período por motivo, valorizados a custo.
pub async fn stock_moves(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<Slice>> {
    Ok(sqlx::query_as!(
        Slice,
        r#"SELECT m.reason AS "key!",
                  sum(abs(m.qty_milli) * m.unit_cost_cents / greatest(p.content_milli, 1))::bigint AS "cents!",
                  count(*) AS "count!"
           FROM stock_movements m JOIN products p ON p.id = m.product_id
           WHERE (m.created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY 1 ORDER BY 2 DESC"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Produtos que mais saíram (venda, consumo e perda), a custo.
pub async fn top_outflow(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    limit: i64,
) -> DbResult<Vec<Slice>> {
    Ok(sqlx::query_as!(
        Slice,
        r#"SELECT p.name AS "key!",
                  sum(-m.qty_milli * m.unit_cost_cents / greatest(p.content_milli, 1))::bigint AS "cents!",
                  (sum(-m.qty_milli) / 1000)::bigint AS "count!"
           FROM stock_movements m JOIN products p ON p.id = m.product_id
           WHERE m.reason IN ('sale', 'consumption', 'loss', 'internal_sale')
             AND (m.created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY p.id, p.name ORDER BY 2 DESC, 1 LIMIT $4"#,
        tz,
        from,
        to,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Mensagens (RL-06) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessageKind {
    pub kind: String,
    pub total: i64,
    pub delivered: i64,
    pub read: i64,
    pub failed: i64,
    pub simulated: i64,
}

pub async fn messages_by_kind(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<MessageKind>> {
    Ok(sqlx::query_as!(
        MessageKind,
        r#"SELECT kind AS "kind!", count(*) AS "total!",
                  count(*) FILTER (WHERE status IN ('delivered', 'read')) AS "delivered!",
                  count(*) FILTER (WHERE status = 'read') AS "read!",
                  count(*) FILTER (WHERE status = 'failed') AS "failed!",
                  count(*) FILTER (WHERE status = 'simulated') AS "simulated!"
           FROM outbound_messages
           WHERE (created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY kind ORDER BY 2 DESC"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct InboxStats {
    pub conversations: i64,
    pub received: i64,
    pub replies: i64,
    /// Tempo médio até a primeira resposta da equipe, em minutos.
    pub avg_response_min: Option<i64>,
}

pub async fn inbox_stats(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<InboxStats> {
    let r = sqlx::query!(
        r#"WITH inb AS (
               SELECT i.conversation_id, i.received_at, c.phone
               FROM inbound_messages i JOIN conversations c ON c.id = i.conversation_id
               WHERE (i.received_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           ), firsts AS (
               SELECT (SELECT min(o.created_at) FROM outbound_messages o
                       WHERE o.kind = 'inbox_reply' AND o.recipient = inb.phone AND o.created_at >= inb.received_at)
                      - inb.received_at AS wait
               FROM inb
               WHERE NOT EXISTS (SELECT 1 FROM inbound_messages p
                                 WHERE p.conversation_id = inb.conversation_id
                                   AND p.received_at < inb.received_at
                                   AND p.received_at > coalesce((SELECT max(o2.created_at) FROM outbound_messages o2
                                                                 WHERE o2.kind = 'inbox_reply' AND o2.recipient = inb.phone
                                                                   AND o2.created_at < inb.received_at), '-infinity'))
           )
           SELECT (SELECT count(DISTINCT conversation_id) FROM inb) AS "conversations!",
                  (SELECT count(*) FROM inb) AS "received!",
                  (SELECT count(*) FROM outbound_messages WHERE kind = 'inbox_reply'
                     AND (created_at AT TIME ZONE $1)::date BETWEEN $2 AND $3) AS "replies!",
                  (SELECT (extract(epoch FROM avg(wait)) / 60)::bigint FROM firsts WHERE wait IS NOT NULL) AS avg_min"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(InboxStats {
        conversations: r.conversations,
        received: r.received,
        replies: r.replies,
        avg_response_min: r.avg_min,
    })
}

// ---- Favoritos e envio agendado (RL-07) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Favorite {
    pub id: Uuid,
    pub report: String,
    pub name: String,
    /// Período relativo (this_month, last_month, last_7, last_30, this_year) e filtros.
    #[schema(value_type = Object)]
    pub params: Json<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn favorites(tx: &mut TenantTx, user: Uuid) -> DbResult<Vec<Favorite>> {
    Ok(sqlx::query_as!(
        Favorite,
        r#"SELECT id, report, name, params AS "params: Json<serde_json::Value>", created_at
           FROM report_favorites WHERE user_id = $1 ORDER BY created_at"#,
        user
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn add_favorite(
    tx: &mut TenantTx,
    user: Uuid,
    report: &str,
    name: &str,
    params: &serde_json::Value,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO report_favorites (tenant_id, id, user_id, report, name, params) VALUES ($1, $2, $3, $4, $5, $6)",
        tenant,
        id,
        user,
        report,
        name,
        params
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn delete_favorite(tx: &mut TenantTx, user: Uuid, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "DELETE FROM report_favorites WHERE id = $1 AND user_id = $2",
        id,
        user
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Schedule {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_name: String,
    pub report: String,
    pub name: String,
    pub period: String,
    /// weekly ou monthly.
    pub frequency: String,
    /// Dia da semana (0 = domingo) no semanal; dia do mês (1 a 28) no mensal.
    pub day: i32,
    pub hour: i32,
    pub recipients: Vec<String>,
    pub active: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub next_run_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_sent_at: Option<OffsetDateTime>,
    pub version: i64,
}

pub async fn schedules(tx: &mut TenantTx, user: Option<Uuid>) -> DbResult<Vec<Schedule>> {
    Ok(sqlx::query_as!(
        Schedule,
        r#"SELECT s.id, s.user_id, u.full_name AS user_name, s.report, s.name, s.period, s.frequency, s.day, s.hour,
                  s.recipients, s.active, s.next_run_at, s.last_sent_at, s.version
           FROM report_schedules s JOIN users u ON u.id = s.user_id
           WHERE ($1::uuid IS NULL OR s.user_id = $1)
           ORDER BY s.active DESC, s.created_at"#,
        user
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn schedule(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Schedule>> {
    Ok(sqlx::query_as!(
        Schedule,
        r#"SELECT s.id, s.user_id, u.full_name AS user_name, s.report, s.name, s.period, s.frequency, s.day, s.hour,
                  s.recipients, s.active, s.next_run_at, s.last_sent_at, s.version
           FROM report_schedules s JOIN users u ON u.id = s.user_id WHERE s.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub struct NewSchedule<'a> {
    pub report: &'a str,
    pub name: &'a str,
    pub period: &'a str,
    pub frequency: &'a str,
    pub day: i32,
    pub hour: i32,
    pub recipients: &'a [String],
    pub active: bool,
    pub next_run_at: OffsetDateTime,
}

pub async fn insert_schedule(tx: &mut TenantTx, user: Uuid, s: &NewSchedule<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO report_schedules (tenant_id, id, user_id, report, name, period, frequency, day, hour,
                                         recipients, active, next_run_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
        tenant,
        id,
        user,
        s.report,
        s.name,
        s.period,
        s.frequency,
        s.day,
        s.hour,
        s.recipients,
        s.active,
        s.next_run_at
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn update_schedule(tx: &mut TenantTx, id: Uuid, s: &NewSchedule<'_>) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE report_schedules SET report = $2, name = $3, period = $4, frequency = $5, day = $6, hour = $7,
                  recipients = $8, active = $9, next_run_at = $10
           WHERE id = $1"#,
        id,
        s.report,
        s.name,
        s.period,
        s.frequency,
        s.day,
        s.hour,
        s.recipients,
        s.active,
        s.next_run_at
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Envios vencidos do salão, travados para esta rodada.
pub async fn due(tx: &mut TenantTx, now: OffsetDateTime) -> DbResult<Vec<Schedule>> {
    Ok(sqlx::query_as!(
        Schedule,
        r#"SELECT s.id, s.user_id, u.full_name AS user_name, s.report, s.name, s.period, s.frequency, s.day, s.hour,
                  s.recipients, s.active, s.next_run_at, s.last_sent_at, s.version
           FROM report_schedules s JOIN users u ON u.id = s.user_id
           WHERE s.active AND s.next_run_at <= $1 AND u.active AND u.deleted_at IS NULL
           ORDER BY s.next_run_at LIMIT 20
           FOR UPDATE OF s SKIP LOCKED"#,
        now
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn mark_sent(tx: &mut TenantTx, id: Uuid, next: OffsetDateTime) -> DbResult<()> {
    sqlx::query!(
        "UPDATE report_schedules SET last_sent_at = now(), next_run_at = $2 WHERE id = $1",
        id,
        next
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Salões com envio vencido (rotina de 15 min).
pub async fn tenants_due(pool: &PgPool) -> DbResult<Vec<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT tenant_id FROM tenant_directory")
            .fetch_all(pool)
            .await?,
    )
}
