//! Métricas do negócio (seção 4.5, V1.5): receita recorrente e churn por mês,
//! ativação por safra de cadastro, NPS dos donos e uso por módulo. A leitura
//! entre salões passa por [`StaffRead`]; a pesquisa de NPS, pela transação do
//! salão.

use serde::Serialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbResult, StaffRead, TenantTx};

#[derive(Debug, Clone, Serialize)]
pub struct MonthRevenue {
    #[serde(with = "crate::fmt::date")]
    pub month: Date,
    /// Soma dos planos pagantes no fim do mês.
    pub mrr_cents: i64,
    pub paying: i64,
    pub paying_start: i64,
    pub churned: i64,
    pub churned_cents: i64,
}

/// Últimos 12 meses (o atual incluso). Pagante = assinatura com fatura paga
/// até o fim do mês e não cancelada até lá.
pub async fn revenue(r: &mut StaffRead) -> DbResult<Vec<MonthRevenue>> {
    Ok(sqlx::query_as!(
        MonthRevenue,
        r#"WITH m AS (
               SELECT g AS s, g + interval '1 month' AS e
               FROM generate_series(date_trunc('month', now()) - interval '11 months', date_trunc('month', now()), interval '1 month') g
           ), p AS (
               SELECT s.id, s.price_cents, s.cancelled_at,
                      (SELECT min(i.paid_at) FROM subscription_invoices i
                        WHERE i.subscription_id = s.id AND i.status IN ('paid', 'refunded')) AS first_paid
               FROM subscriptions s
           )
           SELECT m.s::date AS "month!",
                  coalesce((SELECT sum(p.price_cents) FROM p WHERE p.first_paid < m.e AND (p.cancelled_at IS NULL OR p.cancelled_at >= m.e)), 0)::bigint AS "mrr_cents!",
                  (SELECT count(*) FROM p WHERE p.first_paid < m.e AND (p.cancelled_at IS NULL OR p.cancelled_at >= m.e)) AS "paying!",
                  (SELECT count(*) FROM p WHERE p.first_paid < m.s AND (p.cancelled_at IS NULL OR p.cancelled_at >= m.s)) AS "paying_start!",
                  (SELECT count(*) FROM p WHERE p.cancelled_at >= m.s AND p.cancelled_at < m.e AND p.first_paid < p.cancelled_at) AS "churned!",
                  coalesce((SELECT sum(p.price_cents) FROM p WHERE p.cancelled_at >= m.s AND p.cancelled_at < m.e AND p.first_paid < p.cancelled_at), 0)::bigint AS "churned_cents!"
           FROM m ORDER BY 1"#
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct Cohort {
    #[serde(with = "crate::fmt::date")]
    pub month: Date,
    pub signups: i64,
    pub first_appointment: i64,
    pub first_order: i64,
    /// Fez o primeiro agendamento E a primeira comanda.
    pub activated: i64,
    pub paid: i64,
    /// Mediana de dias do cadastro até a primeira comanda.
    pub median_days_to_order: Option<i64>,
}

/// Safras de cadastro dos últimos 6 meses.
pub async fn cohorts(r: &mut StaffRead) -> DbResult<Vec<Cohort>> {
    Ok(sqlx::query_as!(
        Cohort,
        r#"WITH m AS (
               SELECT g AS s FROM generate_series(date_trunc('month', now()) - interval '5 months', date_trunc('month', now()), interval '1 month') g
           ), t AS (
               SELECT t.id, date_trunc('month', t.created_at) AS cm, t.created_at,
                      (SELECT min(a.created_at) FROM appointments a WHERE a.tenant_id = t.id) AS fa,
                      (SELECT min(o.billed_at) FROM orders o WHERE o.tenant_id = t.id AND o.billed_at IS NOT NULL) AS fo,
                      EXISTS (SELECT 1 FROM subscription_invoices i WHERE i.tenant_id = t.id AND i.status IN ('paid', 'refunded')) AS paid
               FROM tenants t
               WHERE t.deleted_at IS NULL AND t.created_at >= date_trunc('month', now()) - interval '5 months'
           )
           SELECT m.s::date AS "month!", count(t.id) AS "signups!", count(t.fa) AS "first_appointment!", count(t.fo) AS "first_order!",
                  count(t.id) FILTER (WHERE t.fa IS NOT NULL AND t.fo IS NOT NULL) AS "activated!",
                  count(t.id) FILTER (WHERE t.paid) AS "paid!",
                  round(percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM t.fo - t.created_at) / 86400))::bigint AS median_days_to_order
           FROM m LEFT JOIN t ON t.cm = m.s
           GROUP BY m.s ORDER BY 1"#
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct NpsAnswer {
    pub tenant_id: Uuid,
    pub tenant_name: String,
    pub score: i32,
    pub comment: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Respostas com nota dos últimos `days` dias, a mais recente de cada pessoa.
pub async fn nps_answers(r: &mut StaffRead, days: i32) -> DbResult<Vec<NpsAnswer>> {
    Ok(sqlx::query_as!(
        NpsAnswer,
        r#"SELECT DISTINCT ON (n.tenant_id, n.user_id) n.tenant_id, t.name AS tenant_name, n.score::int AS "score!", n.comment, n.created_at
           FROM platform_nps n JOIN tenants t ON t.id = n.tenant_id
           WHERE n.score IS NOT NULL AND n.created_at > now() - make_interval(days => $1)
           ORDER BY n.tenant_id, n.user_id, n.created_at DESC"#,
        days
    )
    .fetch_all(r.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleUse {
    pub module: String,
    /// Salões que usaram o módulo no período.
    pub tenants: i64,
    pub events: i64,
}

/// Uso por módulo nos últimos `days` dias, contado nas tabelas de cada um.
/// A última linha (`module = '*'`) traz os salões com qualquer uso.
pub async fn module_usage(r: &mut StaffRead, days: i32) -> DbResult<Vec<ModuleUse>> {
    Ok(sqlx::query_as!(
        ModuleUse,
        r#"WITH x(module, tenant_id) AS (
               SELECT 'agenda', tenant_id FROM appointments WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'online', tenant_id FROM appointments WHERE origin = 'online' AND created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'orders', tenant_id FROM orders WHERE billed_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'clients', tenant_id FROM clients WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'finance', tenant_id FROM transactions WHERE kind <> 'sale' AND created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'cash', tenant_id FROM cash_sessions WHERE opened_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'stock', tenant_id FROM stock_movements WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'packages', tenant_id FROM client_packages WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'commissions', tenant_id FROM commission_closings WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'messages', tenant_id FROM outbound_messages WHERE kind <> 'inbox_reply' AND created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'inbox', tenant_id FROM outbound_messages WHERE kind = 'inbox_reply' AND created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'forms', tenant_id FROM client_forms WHERE created_at > now() - make_interval(days => $1)
               UNION ALL SELECT 'reports', tenant_id FROM audit_events WHERE action LIKE 'report.%' AND occurred_at > now() - make_interval(days => $1)
           )
           SELECT module AS "module!", count(DISTINCT tenant_id) AS "tenants!", count(*) AS "events!"
           FROM x GROUP BY module
           UNION ALL
           SELECT '*', count(DISTINCT tenant_id), count(*) FROM x
           ORDER BY 2 DESC, 3 DESC"#,
        days
    )
    .fetch_all(r.conn())
    .await?)
}

// ---- Pesquisa no app (transação do salão) ----

/// Última resposta com nota e último "agora não" da pessoa.
pub async fn nps_state(
    tx: &mut TenantTx,
    user: Uuid,
) -> DbResult<(Option<OffsetDateTime>, Option<OffsetDateTime>)> {
    let r = sqlx::query!(
        r#"SELECT max(created_at) FILTER (WHERE score IS NOT NULL) AS answered,
                  max(created_at) FILTER (WHERE score IS NULL) AS dismissed
           FROM platform_nps WHERE user_id = $1"#,
        user
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.answered, r.dismissed))
}

pub async fn insert_nps(
    tx: &mut TenantTx,
    user: Uuid,
    score: Option<i32>,
    comment: &str,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    let score = score.and_then(|s| i16::try_from(s).ok());
    sqlx::query!(
        "INSERT INTO platform_nps (tenant_id, id, user_id, score, comment) VALUES ($1, $2, $3, $4, $5)",
        tenant,
        id,
        user,
        score,
        comment
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Quando o salão foi criado (para a regra dos 14 dias).
pub async fn tenant_created(tx: &mut TenantTx) -> DbResult<OffsetDateTime> {
    let tenant = tx.tenant().into_uuid();
    Ok(
        sqlx::query_scalar!("SELECT created_at FROM tenants WHERE id = $1", tenant)
            .fetch_one(tx.conn())
            .await?,
    )
}
