//! Consultas do painel e dos relatórios (RL-01 a RL-04). Datas são do fuso
//! do salão (`AT TIME ZONE`); `pro` restringe ao escopo "somente os seus".

use serde::Serialize;
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

// ---- Painel (RL-01) ----

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct Sales {
    pub sales_cents: i64,
    pub services_cents: i64,
    pub products_cents: i64,
    pub orders: i64,
    pub clients: i64,
}

pub async fn sales(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Sales> {
    Ok(sqlx::query_as!(
        Sales,
        r#"SELECT coalesce(sum(i.net_cents), 0)::bigint AS "sales_cents!",
                  coalesce(sum(i.net_cents) FILTER (WHERE i.kind = 'service'), 0)::bigint AS "services_cents!",
                  coalesce(sum(i.net_cents) FILTER (WHERE i.kind = 'product'), 0)::bigint AS "products_cents!",
                  count(DISTINCT o.id) AS "orders!",
                  count(DISTINCT o.client_id) AS "clients!"
           FROM orders o JOIN order_items i ON i.order_id = o.id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::uuid IS NULL OR i.professional_id = $4)"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct OrderCounts {
    pub open: i64,
    pub billed: i64,
    pub cancelled: i64,
}

pub async fn order_counts(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<OrderCounts> {
    Ok(sqlx::query_as!(
        OrderCounts,
        r#"SELECT count(*) FILTER (WHERE o.status = 'open') AS "open!",
                  count(*) FILTER (WHERE o.status = 'billed') AS "billed!",
                  count(*) FILTER (WHERE o.status = 'cancelled') AS "cancelled!"
           FROM orders o
           WHERE (coalesce(o.billed_at, o.cancelled_at, o.created_at) AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM order_items i WHERE i.order_id = o.id AND i.professional_id = $4))"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Count {
    pub key: String,
    pub count: i64,
}

/// Agendamentos (não excluídos) pelo dia do primeiro serviço, por status.
pub async fn appointments_by_status(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Vec<Count>> {
    Ok(sqlx::query_as!(
        Count,
        r#"SELECT a.status AS "key!", count(*) AS "count!"
           FROM appointments a
           JOIN LATERAL (SELECT min(starts_at) AS s FROM appointment_items WHERE appointment_id = a.id) f ON true
           WHERE a.deleted_at IS NULL AND (f.s AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM appointment_items x WHERE x.appointment_id = a.id AND x.professional_id = $4))
           GROUP BY a.status ORDER BY 2 DESC"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DayValue {
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    pub cents: i64,
    pub count: i64,
}

pub async fn daily_sales(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Vec<DayValue>> {
    Ok(sqlx::query_as!(
        DayValue,
        r#"SELECT d::date AS "day!",
                  coalesce(s.cents, 0)::bigint AS "cents!", coalesce(s.n, 0)::bigint AS "count!"
           FROM generate_series($2::date, $3::date, interval '1 day') d
           LEFT JOIN (
               SELECT (o.billed_at AT TIME ZONE $1)::date AS day, sum(i.net_cents) AS cents, count(DISTINCT o.id) AS n
               FROM orders o JOIN order_items i ON i.order_id = o.id
               WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
                 AND ($4::uuid IS NULL OR i.professional_id = $4)
               GROUP BY 1
           ) s ON s.day = d::date
           ORDER BY 1"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Ranked {
    pub id: Option<Uuid>,
    pub name: String,
    pub cents: i64,
    pub count: i64,
}

/// Serviços ou produtos que mais venderam.
pub async fn top_items(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
    kind: &str,
    limit: i64,
) -> DbResult<Vec<Ranked>> {
    Ok(sqlx::query_as!(
        Ranked,
        r#"SELECT coalesce(i.service_id, i.product_id) AS id, min(i.description) AS "name!",
                  sum(i.net_cents)::bigint AS "cents!", (sum(i.qty_milli) / 1000)::bigint AS "count!"
           FROM orders o JOIN order_items i ON i.order_id = o.id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::uuid IS NULL OR i.professional_id = $4) AND i.kind = $5
           GROUP BY 1 ORDER BY 3 DESC, 2 LIMIT $6"#,
        tz,
        from,
        to,
        pro,
        kind,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn top_professionals(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    limit: i64,
) -> DbResult<Vec<Ranked>> {
    Ok(sqlx::query_as!(
        Ranked,
        r#"SELECT p.id AS "id?", p.display_name AS "name!",
                  sum(i.net_cents)::bigint AS "cents!", count(DISTINCT o.id) AS "count!"
           FROM orders o JOIN order_items i ON i.order_id = o.id
           JOIN professionals p ON p.id = i.professional_id
           WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           GROUP BY p.id, p.display_name ORDER BY 3 DESC, 2 LIMIT $4"#,
        tz,
        from,
        to,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Financeiro (RL-02) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MoneyLine {
    pub name: String,
    pub gross_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    pub count: i64,
}

/// Recebimentos baixados no período, por forma de pagamento.
pub async fn receipts(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<MoneyLine>> {
    Ok(sqlx::query_as!(
        MoneyLine,
        r#"SELECT coalesce(m.name, 'Sem forma') AS "name!", sum(t.gross_cents)::bigint AS "gross_cents!",
                  sum(t.fee_cents)::bigint AS "fee_cents!", sum(t.net_cents)::bigint AS "net_cents!", count(*) AS "count!"
           FROM transactions t LEFT JOIN payment_methods m ON m.id = t.method_id
           WHERE t.direction = 'in' AND t.status = 'settled' AND t.kind NOT IN ('transfer', 'supply', 'bleed')
             AND t.settled_on BETWEEN $1 AND $2
           GROUP BY 1 ORDER BY 2 DESC"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Despesas pagas no período, por categoria.
pub async fn expenses(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<MoneyLine>> {
    Ok(sqlx::query_as!(
        MoneyLine,
        r#"SELECT coalesce(c.name, 'Sem categoria') AS "name!", sum(t.gross_cents)::bigint AS "gross_cents!",
                  sum(t.fee_cents)::bigint AS "fee_cents!", sum(t.net_cents)::bigint AS "net_cents!", count(*) AS "count!"
           FROM transactions t LEFT JOIN finance_categories c ON c.id = t.category_id
           WHERE t.direction = 'out' AND t.status = 'settled' AND t.kind NOT IN ('transfer', 'supply', 'bleed')
             AND t.settled_on BETWEEN $1 AND $2
           GROUP BY 1 ORDER BY 2 DESC"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DayFlow {
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    pub in_cents: i64,
    pub out_cents: i64,
}

pub async fn daily_flow(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<DayFlow>> {
    Ok(sqlx::query_as!(
        DayFlow,
        r#"SELECT d::date AS "day!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.direction = 'in'), 0)::bigint AS "in_cents!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.direction = 'out'), 0)::bigint AS "out_cents!"
           FROM generate_series($1::date, $2::date, interval '1 day') d
           LEFT JOIN transactions t ON t.settled_on = d::date AND t.status = 'settled'
                AND t.kind NOT IN ('transfer', 'supply', 'bleed')
           GROUP BY 1 ORDER BY 1"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CashRow {
    pub id: Uuid,
    pub account: String,
    pub operator: String,
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub opened_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub closed_at: Option<OffsetDateTime>,
    pub opening_cents: i64,
    pub expected_cents: i64,
    pub diff_cents: i64,
    pub checked: bool,
}

/// Histórico de caixa: sessões abertas no período.
pub async fn cash_history(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
) -> DbResult<Vec<CashRow>> {
    Ok(sqlx::query_as!(
        CashRow,
        r#"SELECT s.id, a.name AS "account!", u.full_name AS "operator!", s.status, s.opened_at, s.closed_at,
                  s.opening_cents,
                  coalesce((SELECT sum((l->>'expected_cents')::bigint) FROM jsonb_array_elements(s.lines) l), 0)::bigint AS "expected_cents!",
                  s.diff_cents, s.checked_at IS NOT NULL AS "checked!"
           FROM cash_sessions s
           JOIN finance_accounts a ON a.id = s.account_id
           JOIN users u ON u.id = s.operator_id
           WHERE (s.opened_at AT TIME ZONE $1)::date BETWEEN $2 AND $3
           ORDER BY s.opened_at DESC LIMIT 500"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Agendamentos (RL-03) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ApptRow {
    pub id: Uuid,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    pub start_min: i32,
    pub client_name: Option<String>,
    pub services: String,
    pub professionals: String,
    pub status: String,
    pub origin: String,
    /// Quem criou (nulo = a própria cliente, pela página ou pelo link).
    pub created_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    pub cancel_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub deleted_at: Option<OffsetDateTime>,
    pub price_cents: i64,
}

pub struct ApptFilter<'a> {
    pub status: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub created_by: Option<Uuid>,
    /// Só os excluídos (true) ou só os não excluídos (false).
    pub deleted: bool,
    pub pro: Option<Uuid>,
}

pub async fn appointments(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    f: &ApptFilter<'_>,
) -> DbResult<Vec<ApptRow>> {
    Ok(sqlx::query_as!(
        ApptRow,
        r#"SELECT a.id, (x.s AT TIME ZONE $1)::date AS "day!",
                  (extract(epoch FROM (x.s AT TIME ZONE $1)::time) / 60)::int AS "start_min!",
                  c.full_name AS "client_name?", x.services AS "services!", x.pros AS "professionals!",
                  a.status, a.origin, u.full_name AS "created_by?", a.created_at, a.cancel_reason, a.deleted_at,
                  x.price AS "price_cents!"
           FROM appointments a
           JOIN LATERAL (
               SELECT min(i.starts_at) AS s, string_agg(sv.name, ' + ' ORDER BY i.starts_at) AS services,
                      string_agg(DISTINCT p.display_name, ', ') AS pros, sum(i.price_cents)::bigint AS price
               FROM appointment_items i JOIN services sv ON sv.id = i.service_id JOIN professionals p ON p.id = i.professional_id
               WHERE i.appointment_id = a.id
           ) x ON x.s IS NOT NULL
           LEFT JOIN clients c ON c.id = a.client_id
           LEFT JOIN users u ON u.id = a.created_by
           WHERE (x.s AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::text IS NULL OR a.status = $4)
             AND ($5::text IS NULL OR a.origin = $5)
             AND ($6::uuid IS NULL OR a.created_by = $6)
             AND (a.deleted_at IS NOT NULL) = $7
             AND ($8::uuid IS NULL OR EXISTS (SELECT 1 FROM appointment_items y WHERE y.appointment_id = a.id AND y.professional_id = $8))
           ORDER BY x.s DESC LIMIT 2000"#,
        tz,
        from,
        to,
        f.status,
        f.origin,
        f.created_by,
        f.deleted,
        f.pro
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Por origem (agendamentos não excluídos do período).
pub async fn appointments_by_origin(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Vec<Count>> {
    Ok(sqlx::query_as!(
        Count,
        r#"SELECT a.origin AS "key!", count(*) AS "count!"
           FROM appointments a
           JOIN LATERAL (SELECT min(starts_at) AS s FROM appointment_items WHERE appointment_id = a.id) f ON true
           WHERE a.deleted_at IS NULL AND (f.s AT TIME ZONE $1)::date BETWEEN $2 AND $3
             AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM appointment_items x WHERE x.appointment_id = a.id AND x.professional_id = $4))
           GROUP BY a.origin ORDER BY 2 DESC"#,
        tz,
        from,
        to,
        pro
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Creator {
    pub id: Uuid,
    pub name: String,
}

/// Usuários que criaram agendamentos (para o filtro "quem criou").
pub async fn creators(tx: &mut TenantTx) -> DbResult<Vec<Creator>> {
    Ok(sqlx::query_as!(
        Creator,
        r#"SELECT u.id, u.full_name AS name FROM users u
           WHERE EXISTS (SELECT 1 FROM appointments a WHERE a.created_by = u.id)
           ORDER BY 2"#
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Clientes (RL-04) ----

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ClientRow {
    pub id: Uuid,
    pub full_name: String,
    pub phone: Option<String>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub birthday: Option<Date>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub last_visit: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub first_visit: Option<OffsetDateTime>,
    pub visits: i64,
    pub spent_cents: i64,
    pub debt_cents: i64,
    pub marketing: bool,
}

/// Aniversariantes do mês (1 a 12), pelo dia.
pub async fn birthdays(tx: &mut TenantTx, month: i32) -> DbResult<Vec<ClientRow>> {
    Ok(sqlx::query_as!(
        ClientRow,
        r#"SELECT c.id, c.full_name, c.phone, c.birthday,
                  v.last AS last_visit, v.first AS first_visit, coalesce(v.n, 0)::bigint AS "visits!",
                  coalesce(v.spent, 0)::bigint AS "spent_cents!", 0::bigint AS "debt_cents!",
                  mayas_can_message(c, true) AS "marketing!"
           FROM clients c
           LEFT JOIN LATERAL (SELECT max(visited_at) AS last, min(visited_at) AS first, count(DISTINCT order_id) AS n, sum(amount_cents) AS spent
                              FROM client_visits WHERE client_id = c.id) v ON true
           WHERE c.anonymized_at IS NULL AND c.birthday IS NOT NULL AND extract(month FROM c.birthday)::int = $1
           ORDER BY extract(day FROM c.birthday), c.full_name LIMIT 2000"#,
        month
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Clientes que já vieram e não voltam há `days` dias (inativos).
pub async fn inactive(tx: &mut TenantTx, days: i32) -> DbResult<Vec<ClientRow>> {
    Ok(sqlx::query_as!(
        ClientRow,
        r#"SELECT c.id, c.full_name, c.phone, c.birthday,
                  v.last AS last_visit, v.first AS first_visit, v.n AS "visits!",
                  v.spent::bigint AS "spent_cents!", 0::bigint AS "debt_cents!",
                  mayas_can_message(c, true) AS "marketing!"
           FROM clients c
           JOIN LATERAL (SELECT max(visited_at) AS last, min(visited_at) AS first, count(DISTINCT order_id) AS n, coalesce(sum(amount_cents), 0) AS spent
                         FROM client_visits WHERE client_id = c.id) v ON v.n > 0
           WHERE c.anonymized_at IS NULL AND NOT c.blocked AND v.last < now() - make_interval(days => $1)
             AND NOT EXISTS (SELECT 1 FROM appointments a JOIN appointment_items i ON i.appointment_id = a.id
                             WHERE a.client_id = c.id AND a.deleted_at IS NULL AND i.starts_at > now()
                               AND a.status NOT IN ('cancelled', 'no_show'))
           ORDER BY v.spent DESC, v.last LIMIT 2000"#,
        days
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Inadimplentes: saldo devedor (fiado) acima de zero.
pub async fn debtors(tx: &mut TenantTx) -> DbResult<Vec<ClientRow>> {
    Ok(sqlx::query_as!(
        ClientRow,
        r#"SELECT c.id, c.full_name, c.phone, c.birthday,
                  v.last AS last_visit, v.first AS first_visit, coalesce(v.n, 0)::bigint AS "visits!",
                  coalesce(v.spent, 0)::bigint AS "spent_cents!", d.debt::bigint AS "debt_cents!",
                  mayas_can_message(c, false) AS "marketing!"
           FROM clients c
           JOIN (SELECT client_id, sum(amount_cents) AS debt FROM client_ledger WHERE wallet = 'debt'
                 GROUP BY client_id HAVING sum(amount_cents) > 0) d ON d.client_id = c.id
           LEFT JOIN LATERAL (SELECT max(visited_at) AS last, min(visited_at) AS first, count(DISTINCT order_id) AS n, sum(amount_cents) AS spent
                              FROM client_visits WHERE client_id = c.id) v ON true
           ORDER BY d.debt DESC LIMIT 2000"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Clientes atendidas no período com a primeira visita e o total de visitas
/// (para separar novas de recorrentes e medir o retorno).
pub async fn served(tx: &mut TenantTx, tz: &str, from: Date, to: Date) -> DbResult<Vec<ClientRow>> {
    Ok(sqlx::query_as!(
        ClientRow,
        r#"SELECT c.id, c.full_name, c.phone, c.birthday,
                  v.last AS last_visit, v.first AS first_visit, v.n AS "visits!",
                  p.spent::bigint AS "spent_cents!", 0::bigint AS "debt_cents!",
                  mayas_can_message(c, true) AS "marketing!"
           FROM (SELECT client_id, sum(amount_cents) AS spent FROM client_visits
                 WHERE (visited_at AT TIME ZONE $1)::date BETWEEN $2 AND $3 GROUP BY client_id) p
           JOIN clients c ON c.id = p.client_id
           JOIN LATERAL (SELECT max(visited_at) AS last, min(visited_at) AS first, count(DISTINCT order_id) AS n
                         FROM client_visits WHERE client_id = c.id) v ON true
           ORDER BY p.spent DESC, c.full_name LIMIT 5000"#,
        tz,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Das clientes novas do período anterior, quantas voltaram depois.
pub async fn came_back(tx: &mut TenantTx, tz: &str, from: Date, to: Date) -> DbResult<(i64, i64)> {
    let r = sqlx::query!(
        r#"WITH firsts AS (
               SELECT client_id, min(visited_at) AS first FROM client_visits GROUP BY client_id
           ), novas AS (
               SELECT client_id, first FROM firsts WHERE (first AT TIME ZONE $1)::date BETWEEN $2 AND $3
           )
           SELECT count(*) AS "novas!",
                  count(*) FILTER (WHERE EXISTS (SELECT 1 FROM client_visits v WHERE v.client_id = n.client_id AND v.visited_at > n.first)) AS "voltaram!"
           FROM novas n"#,
        tz,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.novas, r.voltaram))
}

// ---- DRE gerencial e fluxo de caixa (FN-09) ----

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct DreLine {
    pub category_id: Uuid,
    pub name: String,
    pub direction: String,
    pub dre_group: String,
    pub fixed: bool,
    pub cents: i64,
}

/// Soma por categoria pela competência (lançamentos em aberto entram:
/// é a visão gerencial do período).
pub async fn dre_lines(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<DreLine>> {
    Ok(sqlx::query_as!(
        DreLine,
        r#"SELECT c.id AS category_id, c.name, c.direction, c.dre_group, c.fixed,
                  sum(t.gross_cents)::bigint AS "cents!"
           FROM transactions t JOIN finance_categories c ON c.id = t.category_id
           WHERE t.status <> 'cancelled' AND t.competence_on BETWEEN $1 AND $2 AND t.direction = c.direction
           GROUP BY c.id, c.name, c.direction, c.dre_group, c.fixed
           ORDER BY c.direction, sum(t.gross_cents) DESC"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Taxas de cartão das receitas do período.
pub async fn card_fees(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(sum(t.fee_cents), 0)::bigint AS "n!"
           FROM transactions t LEFT JOIN finance_categories c ON c.id = t.category_id
           WHERE t.status <> 'cancelled' AND t.direction = 'in' AND t.competence_on BETWEEN $1 AND $2
             AND coalesce(c.dre_group, 'revenue') IN ('revenue', 'other_in')"#,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct FlowDay {
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    /// Recebido/pago (baixado) no dia.
    pub in_cents: i64,
    pub out_cents: i64,
    /// Em aberto com vencimento no dia (previsto).
    pub planned_in_cents: i64,
    pub planned_out_cents: i64,
}

/// Movimento diário pelo líquido; transferências entre contas não contam.
pub async fn cash_flow(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<Vec<FlowDay>> {
    Ok(sqlx::query_as!(
        FlowDay,
        r#"SELECT d::date AS "day!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.status = 'settled' AND t.settled_on = d::date AND t.direction = 'in'), 0)::bigint AS "in_cents!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.status = 'settled' AND t.settled_on = d::date AND t.direction = 'out'), 0)::bigint AS "out_cents!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.status = 'open' AND t.due_on = d::date AND t.direction = 'in'), 0)::bigint AS "planned_in_cents!",
                  coalesce(sum(t.net_cents) FILTER (WHERE t.status = 'open' AND t.due_on = d::date AND t.direction = 'out'), 0)::bigint AS "planned_out_cents!"
           FROM generate_series($1::date, $2::date, interval '1 day') d
           LEFT JOIN transactions t ON t.kind <> 'transfer' AND t.status <> 'cancelled'
                AND ((t.status = 'settled' AND t.settled_on = d::date) OR (t.status = 'open' AND t.due_on = d::date))
           GROUP BY d ORDER BY d"#,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Saldo das contas no fim do dia anterior a `day` (o que já foi baixado),
/// e o que está vencido em aberto (entra na projeção como hoje).
pub async fn balance_before(tx: &mut TenantTx, day: Date) -> DbResult<(i64, i64, i64)> {
    let r = sqlx::query!(
        r#"SELECT (coalesce((SELECT sum(opening_cents) FROM finance_accounts WHERE deleted_at IS NULL), 0)
                 + coalesce((SELECT sum(CASE WHEN direction = 'in' THEN net_cents ELSE -net_cents END) FROM transactions
                             WHERE status = 'settled' AND settled_on < $1), 0))::bigint AS "balance!",
                  coalesce((SELECT sum(net_cents) FROM transactions WHERE status = 'open' AND due_on < $1 AND direction = 'in' AND kind <> 'transfer'), 0)::bigint AS "late_in!",
                  coalesce((SELECT sum(net_cents) FROM transactions WHERE status = 'open' AND due_on < $1 AND direction = 'out' AND kind <> 'transfer'), 0)::bigint AS "late_out!""#,
        day
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.balance, r.late_in, r.late_out))
}

/// Custos apurados pela competência: comissões (sem gorjeta e sem
/// estornadas) e custo dos itens das comandas faturadas no período
/// (produtos vendidos e insumos dos serviços).
pub async fn accrued_costs(tx: &mut TenantTx, from: Date, to: Date) -> DbResult<(i64, i64)> {
    let r = sqlx::query!(
        r#"SELECT
             coalesce((SELECT sum(e.amount_cents) FROM commission_entries e
                       WHERE e.kind <> 'tip' AND e.status <> 'reversed' AND e.competence_on BETWEEN $1 AND $2), 0)::bigint AS "commissions!",
             coalesce((SELECT sum(i.cost_cents) FROM order_items i JOIN orders o ON o.id = i.order_id
                       JOIN tenants t ON t.id = o.tenant_id
                       WHERE o.status = 'billed' AND (o.billed_at AT TIME ZONE t.timezone)::date BETWEEN $1 AND $2), 0)::bigint AS "cogs!""#,
        from,
        to
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.commissions, r.cogs))
}
