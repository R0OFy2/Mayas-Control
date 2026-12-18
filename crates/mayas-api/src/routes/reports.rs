//! Painel e relatórios (RL-01 a RL-04). Leitura pura: nada aqui altera dados,
//! exceto o registro de exportação na auditoria.

use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::professionals;
use mayas_db::repo::reports::{
    self as repo, ApptFilter, ApptRow, CashRow, ClientRow, Count, Creator, DayFlow, DayValue,
    MoneyLine, OrderCounts, Ranked, Sales,
};
use mayas_domain::access::{Action, Module};
use mayas_domain::agenda::Status;
use mayas_domain::report as dom;
use mayas_domain::schedule::{self, Interval};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::Ctx;
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeriodQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Period {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub to: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
}

/// Período pedido (padrão: do dia 1 até hoje) e o fuso do salão.
pub(crate) async fn period(
    ctx: &mut Ctx,
    from: Option<Date>,
    to: Option<Date>,
) -> ApiResult<(String, Period)> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let (today, _) = agenda_repo::local_now(&mut ctx.tx, &tz).await?;
    let from = from.unwrap_or_else(|| today.replace_day(1).unwrap_or(today));
    let to = to.unwrap_or(today);
    dom::check_period(from, to).map_err(|(f, m)| ApiError::invalid(f, m))?;
    Ok((tz, Period { from, to, today }))
}

/// Escopo "somente os seus": relatórios do salão inteiro pedem "ver todos".
pub(crate) fn require_all(ctx: &Ctx) -> ApiResult<()> {
    ctx.require(Module::Reports, Action::Access)?;
    if ctx.own_professional_filter(Module::Reports).is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

// ---- Painel (RL-01) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct Kpi {
    pub value: i64,
    pub previous: i64,
    /// Variação em pontos-base; nulo sem base de comparação.
    pub delta_bp: Option<i64>,
}

fn kpi(value: i64, previous: i64) -> Kpi {
    Kpi {
        value,
        previous,
        delta_bp: dom::delta_bp(value, previous),
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Dashboard {
    pub period: Period,
    pub previous: Period,
    pub sales: Kpi,
    pub clients: Kpi,
    pub orders: Kpi,
    pub ticket: Kpi,
    pub services_cents: i64,
    pub products_cents: i64,
    pub order_counts: OrderCounts,
    pub appointments: Vec<Count>,
    pub daily: Vec<DayValue>,
    pub top_services: Vec<Ranked>,
    pub top_products: Vec<Ranked>,
    /// Vazio no escopo "somente os seus".
    pub top_professionals: Vec<Ranked>,
    /// Painel restrito às vendas e agendamentos da própria profissional.
    pub own_only: bool,
}

#[utoipa::path(get, path = "/api/reports/dashboard", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = Dashboard)))]
pub async fn dashboard(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<Dashboard>> {
    ctx.require(Module::Reports, Action::Access)?;
    let pro = ctx.own_professional_filter(Module::Reports);
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let (pfrom, pto) = dom::previous(p.from, p.to);
    let cur: Sales = repo::sales(&mut ctx.tx, &tz, p.from, p.to, pro).await?;
    let prev: Sales = repo::sales(&mut ctx.tx, &tz, pfrom, pto, pro).await?;
    let d = Dashboard {
        sales: kpi(cur.sales_cents, prev.sales_cents),
        clients: kpi(cur.clients, prev.clients),
        orders: kpi(cur.orders, prev.orders),
        ticket: kpi(
            dom::ticket(cur.sales_cents, cur.orders),
            dom::ticket(prev.sales_cents, prev.orders),
        ),
        services_cents: cur.services_cents,
        products_cents: cur.products_cents,
        order_counts: repo::order_counts(&mut ctx.tx, &tz, p.from, p.to, pro).await?,
        appointments: repo::appointments_by_status(&mut ctx.tx, &tz, p.from, p.to, pro).await?,
        daily: repo::daily_sales(&mut ctx.tx, &tz, p.from, p.to, pro).await?,
        top_services: repo::top_items(&mut ctx.tx, &tz, p.from, p.to, pro, "service", 5).await?,
        top_products: repo::top_items(&mut ctx.tx, &tz, p.from, p.to, pro, "product", 5).await?,
        top_professionals: if pro.is_some() {
            Vec::new()
        } else {
            repo::top_professionals(&mut ctx.tx, &tz, p.from, p.to, 5).await?
        },
        own_only: pro.is_some(),
        previous: Period {
            from: pfrom,
            to: pto,
            today: p.today,
        },
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Financeiro (RL-02) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct FinanceReport {
    pub period: Period,
    pub receipts: Vec<MoneyLine>,
    pub expenses: Vec<MoneyLine>,
    pub daily: Vec<DayFlow>,
    pub cash: Vec<CashRow>,
    pub in_cents: i64,
    pub out_cents: i64,
    pub fees_cents: i64,
}

#[utoipa::path(get, path = "/api/reports/finance", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = FinanceReport)))]
pub async fn finance(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<FinanceReport>> {
    require_all(&ctx)?;
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let receipts = repo::receipts(&mut ctx.tx, p.from, p.to).await?;
    let expenses = repo::expenses(&mut ctx.tx, p.from, p.to).await?;
    let r = FinanceReport {
        in_cents: receipts.iter().map(|x| x.net_cents).sum(),
        out_cents: expenses.iter().map(|x| x.net_cents).sum(),
        fees_cents: receipts.iter().map(|x| x.fee_cents).sum(),
        daily: repo::daily_flow(&mut ctx.tx, p.from, p.to).await?,
        cash: repo::cash_history(&mut ctx.tx, &tz, p.from, p.to).await?,
        receipts,
        expenses,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Agendamentos (RL-03) ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ApptQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    pub status: Option<String>,
    pub origin: Option<String>,
    pub created_by: Option<Uuid>,
    /// true = só os excluídos.
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Occupancy {
    pub professional_id: Uuid,
    pub display_name: String,
    pub color: String,
    /// Minutos de expediente e minutos ocupados no período.
    pub available_min: i64,
    pub busy_min: i64,
    pub occupancy_bp: i64,
    pub appointments: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ApptReport {
    pub period: Period,
    pub rows: Vec<ApptRow>,
    pub by_status: Vec<Count>,
    pub by_origin: Vec<Count>,
    pub occupancy: Vec<Occupancy>,
    pub creators: Vec<Creator>,
    /// A lista para em 2.000 linhas.
    pub truncated: bool,
}

const STATUSES: [&str; 7] = [
    "unconfirmed",
    "confirmed",
    "waiting",
    "in_service",
    "billed",
    "cancelled",
    "no_show",
];
const ORIGINS: [&str; 8] = [
    "reception",
    "online",
    "whatsapp",
    "phone",
    "waitlist",
    "recurrence",
    "google",
    "instagram",
];

#[utoipa::path(get, path = "/api/reports/appointments", tag = "reports", params(ApptQuery),
    responses((status = 200, body = ApptReport)))]
pub async fn appointments(mut ctx: Ctx, Query(q): Query<ApptQuery>) -> ApiResult<Json<ApptReport>> {
    ctx.require(Module::Reports, Action::Access)?;
    let pro = ctx.own_professional_filter(Module::Reports);
    let status = q.status.as_deref().filter(|s| !s.is_empty());
    let origin = q.origin.as_deref().filter(|s| !s.is_empty());
    if status.is_some_and(|s| !STATUSES.contains(&s)) {
        return Err(ApiError::invalid("status", "Status inválido."));
    }
    if origin.is_some_and(|s| !ORIGINS.contains(&s)) {
        return Err(ApiError::invalid("origin", "Origem inválida."));
    }
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let f = ApptFilter {
        status,
        origin,
        created_by: q.created_by,
        deleted: q.deleted,
        pro,
    };
    let rows = repo::appointments(&mut ctx.tx, &tz, p.from, p.to, &f).await?;
    let occupancy = occupancy(&mut ctx, &tz, p.from, p.to, pro).await?;
    let r = ApptReport {
        truncated: rows.len() >= 2000,
        rows,
        by_status: repo::appointments_by_status(&mut ctx.tx, &tz, p.from, p.to, pro).await?,
        by_origin: repo::appointments_by_origin(&mut ctx.tx, &tz, p.from, p.to, pro).await?,
        creators: if pro.is_some() {
            Vec::new()
        } else {
            repo::creators(&mut ctx.tx).await?
        },
        occupancy,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

/// Ocupação: tempo agendado dentro do expediente sobre o expediente total.
pub(crate) async fn occupancy(
    ctx: &mut Ctx,
    tz: &str,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> ApiResult<Vec<Occupancy>> {
    let items = agenda_repo::items(&mut ctx.tx, tz, from, to, pro, None, None, None).await?;
    let pros = professionals::list(&mut ctx.tx).await?;
    let mut out = Vec::new();
    for p in pros
        .into_iter()
        .filter(|p| p.active && p.takes_appointments)
    {
        let pid = p.id.into_uuid();
        if pro.is_some_and(|o| o != pid) {
            continue;
        }
        let mine: Vec<_> = items
            .iter()
            .filter(|i| {
                i.professional_id == pid && Status::parse(&i.status).is_some_and(Status::occupies)
            })
            .collect();
        let (mut avail, mut busy) = (0_i64, 0_i64);
        let mut d = from;
        loop {
            let shifts = p
                .schedule
                .shifts(usize::from(d.weekday().number_days_from_sunday()));
            let shifts = schedule::merge(shifts);
            let total: i64 = shifts.iter().map(|i| i.len()).sum();
            let day_busy: Vec<Interval> = mine
                .iter()
                .filter(|i| i.day == d)
                .map(|i| {
                    Interval::new(
                        i64::from(i.start_min),
                        i64::from(i.start_min + i.duration_min),
                    )
                })
                .collect();
            avail += total;
            let free: i64 = schedule::subtract(&shifts, &schedule::merge(day_busy))
                .iter()
                .map(|i| i.len())
                .sum();
            busy += total - free;
            match d.next_day() {
                Some(n) if n <= to => d = n,
                _ => break,
            }
        }
        let mut appts: Vec<Uuid> = mine.iter().map(|i| i.appointment_id).collect();
        appts.sort_unstable();
        appts.dedup();
        out.push(Occupancy {
            professional_id: pid,
            display_name: p.display_name,
            color: p.color,
            available_min: avail,
            busy_min: busy,
            occupancy_bp: dom::share_bp(busy, avail),
            appointments: i64::try_from(appts.len()).unwrap_or(0),
        });
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.occupancy_bp));
    Ok(out)
}

// ---- Clientes (RL-04) ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ClientsQuery {
    /// birthdays, inactive, debtors, returning ou ranking.
    pub kind: String,
    /// Aniversariantes: mês de 1 a 12 (padrão: o atual).
    pub month: Option<i32>,
    /// Inativos: dias sem vir (padrão 90).
    pub days: Option<i32>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct ReturnStats {
    /// Atendidas no período.
    pub served: i64,
    /// Primeira visita no período.
    pub new_clients: i64,
    pub returning: i64,
    /// Novas do período anterior que voltaram depois.
    pub previous_new: i64,
    pub previous_came_back: i64,
    pub return_bp: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClientsReport {
    pub kind: String,
    pub period: Period,
    pub month: i32,
    pub days: i32,
    pub rows: Vec<ClientRow>,
    pub total_cents: i64,
    pub returning: Option<ReturnStats>,
}

#[utoipa::path(get, path = "/api/reports/clients", tag = "reports", params(ClientsQuery),
    responses((status = 200, body = ClientsReport)))]
pub async fn clients(
    mut ctx: Ctx,
    Query(q): Query<ClientsQuery>,
) -> ApiResult<Json<ClientsReport>> {
    require_all(&ctx)?;
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let month = q
        .month
        .unwrap_or_else(|| i32::from(u8::from(p.today.month())));
    if !(1..=12).contains(&month) {
        return Err(ApiError::invalid("month", "Mês de 1 a 12."));
    }
    let days = q.days.unwrap_or(90);
    if !(15..=730).contains(&days) {
        return Err(ApiError::invalid("days", "De 15 a 730 dias."));
    }
    let mut returning = None;
    let rows = match q.kind.as_str() {
        "birthdays" => repo::birthdays(&mut ctx.tx, month).await?,
        "inactive" => repo::inactive(&mut ctx.tx, days).await?,
        "debtors" => repo::debtors(&mut ctx.tx).await?,
        "ranking" => {
            let mut r = repo::served(&mut ctx.tx, &tz, p.from, p.to).await?;
            r.truncate(100);
            r
        }
        "returning" => {
            let rows = repo::served(&mut ctx.tx, &tz, p.from, p.to).await?;
            let (pfrom, pto) = dom::previous(p.from, p.to);
            let (pn, back) = repo::came_back(&mut ctx.tx, &tz, pfrom, pto).await?;
            let (new_clients, _) = repo::came_back(&mut ctx.tx, &tz, p.from, p.to).await?;
            let served = i64::try_from(rows.len()).unwrap_or(0);
            returning = Some(ReturnStats {
                served,
                new_clients,
                returning: served - new_clients,
                previous_new: pn,
                previous_came_back: back,
                return_bp: dom::share_bp(back, pn),
            });
            rows
        }
        _ => return Err(ApiError::invalid("kind", "Relatório inválido.")),
    };
    let r = ClientsReport {
        kind: q.kind,
        total_cents: rows
            .iter()
            .map(|r| {
                if r.debt_cents > 0 {
                    r.debt_cents
                } else {
                    r.spent_cents
                }
            })
            .sum(),
        rows,
        returning,
        month,
        days,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Exportação (RL, ação especial "Exportar relatórios") ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct ExportInput {
    /// Nome do relatório exportado (ex.: "agendamentos").
    pub report: String,
    pub rows: i64,
    #[serde(default)]
    pub filters: serde_json::Value,
}

/// Autoriza e registra a exportação; o arquivo é montado na tela com os
/// dados que a pessoa já está vendo.
#[utoipa::path(post, path = "/api/reports/export", tag = "reports", request_body = ExportInput,
    responses((status = 204), (status = 403)))]
pub async fn export(mut ctx: Ctx, Json(i): Json<ExportInput>) -> ApiResult<StatusCode> {
    ctx.require(Module::Reports, Action::Special)?;
    let report = i.report.trim();
    if report.is_empty() || report.chars().count() > 40 {
        return Err(ApiError::invalid("report", "Relatório inválido."));
    }
    ctx.audit(
        "report.exported",
        "report",
        None,
        crate::auth::NONE,
        Some(&serde_json::json!({"report": report, "rows": i.rows, "filters": i.filters})),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
