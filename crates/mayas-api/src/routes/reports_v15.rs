//! Relatórios V1.5: profissionais (RL-05); vendas, estoque e mensagens
//! (RL-06); favoritos e envio agendado por e-mail (RL-07). A exportação em
//! CSV de cada relatório usa `reports::export` (auditoria + permissão).

use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::reports::{self as base, Count, Ranked};
use mayas_db::repo::reports_v15::{
    self as repo, Favorite, InboxStats, MessageKind, NewSchedule, ProPerf, Schedule, Slice,
    StockNow, TopClient,
};
use mayas_db::{PgPool, TenantTx};
use mayas_domain::access::{Action, Module};
use mayas_domain::catalog::brl;
use mayas_domain::people::Email;
use mayas_domain::report as dom;
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime, PrimitiveDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::reports::{Period, PeriodQuery, period, require_all};
use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

// ---- Profissionais (RL-05) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ProRow {
    #[serde(flatten)]
    pub perf: ProPerf,
    /// Venda por comanda em que ela atendeu.
    pub ticket_cents: i64,
    /// Clientes que voltaram para ela, sobre as atendidas (pontos-base).
    pub loyalty_bp: i64,
    pub available_min: i64,
    pub busy_min: i64,
    pub occupancy_bp: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProReport {
    pub period: Period,
    pub rows: Vec<ProRow>,
    /// Escopo "somente os seus": só a própria linha.
    pub own_only: bool,
}

#[utoipa::path(get, path = "/api/reports/professionals", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = ProReport)))]
pub async fn professionals(
    mut ctx: Ctx,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<ProReport>> {
    ctx.require(Module::Reports, Action::Access)?;
    let pro = ctx.own_professional_filter(Module::Reports);
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let perf = repo::professionals(&mut ctx.tx, &tz, p.from, p.to, pro).await?;
    let occ = super::reports::occupancy(&mut ctx, &tz, p.from, p.to, pro).await?;
    let rows = perf
        .into_iter()
        .map(|perf| {
            let o = occ
                .iter()
                .find(|o| o.professional_id == perf.professional_id);
            ProRow {
                ticket_cents: dom::ticket(perf.services_cents + perf.products_cents, perf.orders),
                loyalty_bp: dom::share_bp(perf.returning_clients, perf.clients),
                available_min: o.map_or(0, |o| o.available_min),
                busy_min: o.map_or(0, |o| o.busy_min),
                occupancy_bp: o.map_or(0, |o| o.occupancy_bp),
                perf,
            }
        })
        .collect();
    ctx.commit().await?;
    Ok(Json(ProReport {
        period: p,
        rows,
        own_only: pro.is_some(),
    }))
}

// ---- Vendas e rankings (RL-06) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct WeekdayValue {
    /// 0 = domingo.
    pub weekday: i32,
    pub cents: i64,
    pub orders: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesReport {
    pub period: Period,
    pub by_category: Vec<Slice>,
    pub by_method: Vec<Slice>,
    pub by_weekday: Vec<WeekdayValue>,
    /// Comandas por dia da semana (linha) e hora (coluna, 0 a 23).
    pub heat: Vec<Vec<i64>>,
    pub top_services: Vec<Ranked>,
    pub top_products: Vec<Ranked>,
    pub top_professionals: Vec<Ranked>,
    pub top_clients: Vec<TopClient>,
}

#[utoipa::path(get, path = "/api/reports/sales", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = SalesReport)))]
pub async fn sales(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<SalesReport>> {
    require_all(&ctx)?;
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let wh = repo::by_weekday_hour(&mut ctx.tx, &tz, p.from, p.to).await?;
    let mut heat = vec![vec![0_i64; 24]; 7];
    let mut by_weekday: Vec<WeekdayValue> = (0..7)
        .map(|weekday| WeekdayValue {
            weekday,
            cents: 0,
            orders: 0,
        })
        .collect();
    for (d, h, cents, n) in wh {
        let (Ok(di), Ok(hi)) = (usize::try_from(d), usize::try_from(h)) else {
            continue;
        };
        if di < 7 && hi < 24 {
            heat[di][hi] += n;
            by_weekday[di].cents += cents;
            by_weekday[di].orders += n;
        }
    }
    let r = SalesReport {
        by_category: repo::by_category(&mut ctx.tx, &tz, p.from, p.to).await?,
        by_method: repo::by_method(&mut ctx.tx, &tz, p.from, p.to).await?,
        by_weekday,
        heat,
        top_services: base::top_items(&mut ctx.tx, &tz, p.from, p.to, None, "service", 20).await?,
        top_products: base::top_items(&mut ctx.tx, &tz, p.from, p.to, None, "product", 20).await?,
        top_professionals: base::top_professionals(&mut ctx.tx, &tz, p.from, p.to, 20).await?,
        top_clients: repo::top_clients(&mut ctx.tx, &tz, p.from, p.to, 20).await?,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Estoque (RL-06) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct StockReport {
    pub period: Period,
    pub now: StockNow,
    /// Movimentos por motivo (sale, consumption, purchase, adjust, loss...).
    pub moves: Vec<Slice>,
    pub top_outflow: Vec<Slice>,
}

#[utoipa::path(get, path = "/api/reports/stock", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = StockReport)))]
pub async fn stock(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<StockReport>> {
    require_all(&ctx)?;
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let r = StockReport {
        now: repo::stock_now(&mut ctx.tx, p.today).await?,
        moves: repo::stock_moves(&mut ctx.tx, &tz, p.from, p.to).await?,
        top_outflow: repo::top_outflow(&mut ctx.tx, &tz, p.from, p.to, 15).await?,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Mensagens (RL-06) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct MessagesReport {
    pub period: Period,
    pub by_kind: Vec<MessageKind>,
    pub inbox: InboxStats,
}

#[utoipa::path(get, path = "/api/reports/messages", tag = "reports", params(PeriodQuery),
    responses((status = 200, body = MessagesReport)))]
pub async fn messages(
    mut ctx: Ctx,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<MessagesReport>> {
    require_all(&ctx)?;
    let (tz, p) = period(&mut ctx, q.from, q.to).await?;
    let r = MessagesReport {
        by_kind: repo::messages_by_kind(&mut ctx.tx, &tz, p.from, p.to).await?,
        inbox: repo::inbox_stats(&mut ctx.tx, &tz, p.from, p.to).await?,
        period: p,
    };
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Favoritos (RL-07) ----

fn check_report(key: &str) -> ApiResult<&'static str> {
    dom::report_name(key).ok_or_else(|| ApiError::invalid("report", "Relatório inválido."))
}

#[utoipa::path(get, path = "/api/reports/favorites", tag = "reports",
    responses((status = 200, body = [Favorite])))]
pub async fn favorites(mut ctx: Ctx) -> ApiResult<Json<Vec<Favorite>>> {
    ctx.require(Module::Reports, Action::Access)?;
    let me = ctx.user.id.into_uuid();
    let f = repo::favorites(&mut ctx.tx, me).await?;
    ctx.commit().await?;
    Ok(Json(f))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FavoriteInput {
    pub report: String,
    pub name: String,
    /// Período relativo e filtros da tela.
    #[serde(default)]
    pub params: serde_json::Value,
}

#[utoipa::path(post, path = "/api/reports/favorites", tag = "reports", request_body = FavoriteInput,
    responses((status = 201, body = [Favorite]), (status = 400)))]
pub async fn add_favorite(
    mut ctx: Ctx,
    Json(i): Json<FavoriteInput>,
) -> ApiResult<(StatusCode, Json<Vec<Favorite>>)> {
    ctx.require(Module::Reports, Action::Access)?;
    check_report(&i.report)?;
    let name = i.name.trim();
    if name.chars().count() < 2 || name.chars().count() > 60 {
        return Err(ApiError::invalid("name", "Dê um nome de 2 a 60 letras."));
    }
    if !i.params.is_object() && !i.params.is_null() {
        return Err(ApiError::invalid("params", "Filtros inválidos."));
    }
    if i.params.to_string().len() > 2000 {
        return Err(ApiError::invalid("params", "Filtros grandes demais."));
    }
    let me = ctx.user.id.into_uuid();
    let list = repo::favorites(&mut ctx.tx, me).await?;
    if list.len() >= 30 {
        return Err(ApiError::rule("Limite de 30 favoritos. Tire algum antes."));
    }
    if list.iter().any(|f| f.name.eq_ignore_ascii_case(name)) {
        return Err(ApiError::invalid(
            "name",
            "Você já tem um favorito com este nome.",
        ));
    }
    let params = if i.params.is_null() {
        serde_json::json!({})
    } else {
        i.params.clone()
    };
    let id = repo::add_favorite(&mut ctx.tx, me, &i.report, name, &params).await?;
    ctx.audit(
        "report.favorited",
        "report_favorite",
        Some(id),
        NONE,
        Some(&serde_json::json!({"report": i.report, "name": name})),
    )
    .await?;
    let list = repo::favorites(&mut ctx.tx, me).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(delete, path = "/api/reports/favorites/{id}", tag = "reports",
    responses((status = 204), (status = 404)))]
pub async fn delete_favorite(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Reports, Action::Access)?;
    let me = ctx.user.id.into_uuid();
    if !repo::delete_favorite(&mut ctx.tx, me, id).await? {
        return Err(ApiError::NotFound);
    }
    ctx.audit(
        "report.unfavorited",
        "report_favorite",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Envio agendado por e-mail (RL-07) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ScheduleList {
    pub items: Vec<Schedule>,
    /// [chave, nome] dos relatórios e dos períodos aceitos.
    pub reports: Vec<(String, String)>,
    pub periods: Vec<(String, String)>,
}

/// Quem vê todos os envios do salão: o dono e quem gerencia relatórios inteiros.
fn sees_all(ctx: &Ctx) -> bool {
    ctx.grants.is_owner() || ctx.can(Module::Settings, Action::Edit)
}

#[utoipa::path(get, path = "/api/reports/schedules", tag = "reports",
    responses((status = 200, body = ScheduleList)))]
pub async fn schedules(mut ctx: Ctx) -> ApiResult<Json<ScheduleList>> {
    ctx.require(Module::Reports, Action::Special)?;
    let only = (!sees_all(&ctx)).then(|| ctx.user.id.into_uuid());
    let items = repo::schedules(&mut ctx.tx, only).await?;
    ctx.commit().await?;
    Ok(Json(ScheduleList {
        items,
        reports: dom::REPORTS
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect(),
        periods: dom::PRESETS
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScheduleInput {
    pub report: String,
    pub name: String,
    pub period: String,
    pub frequency: String,
    pub day: i32,
    pub hour: i32,
    pub recipients: Vec<String>,
    #[serde(default = "yes")]
    pub active: bool,
    pub version: Option<i64>,
}

const fn yes() -> bool {
    true
}

async fn local_now(tx: &mut TenantTx) -> ApiResult<(String, PrimitiveDateTime)> {
    let tz = agenda_repo::timezone(tx).await?;
    let now: PrimitiveDateTime = sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)")
        .bind(&tz)
        .fetch_one(tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    Ok((tz, now))
}

async fn to_utc(
    tx: &mut TenantTx,
    tz: &str,
    local: PrimitiveDateTime,
) -> ApiResult<OffsetDateTime> {
    Ok(sqlx::query_scalar("SELECT ($1::timestamp AT TIME ZONE $2)")
        .bind(local)
        .bind(tz)
        .fetch_one(tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?)
}

struct Clean {
    report: String,
    name: String,
    period: String,
    frequency: String,
    day: i32,
    hour: i32,
    recipients: Vec<String>,
}

fn clean(i: &ScheduleInput) -> ApiResult<Clean> {
    check_report(&i.report)?;
    let name = i.name.trim();
    if name.chars().count() < 2 || name.chars().count() > 60 {
        return Err(ApiError::invalid("name", "Dê um nome de 2 a 60 letras."));
    }
    if !dom::PRESETS.iter().any(|(k, _)| *k == i.period) {
        return Err(ApiError::invalid("period", "Escolha o período."));
    }
    dom::check_schedule(&i.frequency, i.day, i.hour).map_err(|(f, m)| ApiError::invalid(f, m))?;
    let mut recipients: Vec<String> = Vec::new();
    for r in &i.recipients {
        let r = r.trim();
        if r.is_empty() {
            continue;
        }
        let e = Email::parse(r)
            .map_err(|_| ApiError::invalid("recipients", format!("E-mail inválido: {r}")))?;
        let s = e.as_str().to_owned();
        if !recipients.contains(&s) {
            recipients.push(s);
        }
    }
    if recipients.is_empty() {
        return Err(ApiError::invalid(
            "recipients",
            "Informe ao menos um e-mail.",
        ));
    }
    if recipients.len() > 10 {
        return Err(ApiError::invalid("recipients", "No máximo 10 e-mails."));
    }
    Ok(Clean {
        report: i.report.clone(),
        name: name.to_owned(),
        period: i.period.clone(),
        frequency: i.frequency.clone(),
        day: i.day,
        hour: i.hour,
        recipients,
    })
}

#[utoipa::path(post, path = "/api/reports/schedules", tag = "reports", request_body = ScheduleInput,
    responses((status = 201, body = Schedule), (status = 400)))]
pub async fn create_schedule(
    mut ctx: Ctx,
    Json(i): Json<ScheduleInput>,
) -> ApiResult<(StatusCode, Json<Schedule>)> {
    ctx.require(Module::Reports, Action::Special)?;
    let c = clean(&i)?;
    let (tz, now) = local_now(&mut ctx.tx).await?;
    let next = to_utc(
        &mut ctx.tx,
        &tz,
        dom::next_run(&c.frequency, c.day, c.hour, now),
    )
    .await?;
    let me = ctx.user.id.into_uuid();
    let id = repo::insert_schedule(
        &mut ctx.tx,
        me,
        &NewSchedule {
            report: &c.report,
            name: &c.name,
            period: &c.period,
            frequency: &c.frequency,
            day: c.day,
            hour: c.hour,
            recipients: &c.recipients,
            active: i.active,
            next_run_at: next,
        },
    )
    .await?;
    let s = repo::schedule(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "report.schedule_created",
        "report_schedule",
        Some(id),
        NONE,
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(s)))
}

#[utoipa::path(put, path = "/api/reports/schedules/{id}", tag = "reports", request_body = ScheduleInput,
    responses((status = 200, body = Schedule), (status = 400), (status = 409)))]
pub async fn update_schedule(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ScheduleInput>,
) -> ApiResult<Json<Schedule>> {
    ctx.require(Module::Reports, Action::Special)?;
    let cur = repo::schedule(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if cur.user_id != ctx.user.id.into_uuid() && !sees_all(&ctx) {
        return Err(ApiError::NotFound);
    }
    if i.version.is_some_and(|v| v != cur.version) {
        return Err(ApiError::Conflict);
    }
    let c = clean(&i)?;
    let (tz, now) = local_now(&mut ctx.tx).await?;
    let next = to_utc(
        &mut ctx.tx,
        &tz,
        dom::next_run(&c.frequency, c.day, c.hour, now),
    )
    .await?;
    repo::update_schedule(
        &mut ctx.tx,
        id,
        &NewSchedule {
            report: &c.report,
            name: &c.name,
            period: &c.period,
            frequency: &c.frequency,
            day: c.day,
            hour: c.hour,
            recipients: &c.recipients,
            active: i.active,
            next_run_at: next,
        },
    )
    .await?;
    let s = repo::schedule(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        if cur.active && !i.active {
            "report.schedule_paused"
        } else {
            "report.schedule_updated"
        },
        "report_schedule",
        Some(id),
        Some(&cur),
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

#[utoipa::path(post, path = "/api/reports/schedules/{id}/send", tag = "reports",
    responses((status = 200, body = Schedule)))]
/// Envia agora (para conferir como chega), sem mudar o próximo envio.
pub async fn send_now(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Schedule>> {
    ctx.require(Module::Reports, Action::Special)?;
    let s = repo::schedule(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if s.user_id != ctx.user.id.into_uuid() && !sees_all(&ctx) {
        return Err(ApiError::NotFound);
    }
    let domain = ctx.state.config.public_domain.clone();
    let n = deliver(&mut ctx.tx, &s, &domain).await?;
    ctx.audit(
        "report.sent",
        "report_schedule",
        Some(id),
        NONE,
        Some(&serde_json::json!({"recipients": n, "manual": true})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

fn date_br(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

/// Linhas do resumo de cada relatório (texto do e-mail).
async fn summary(
    tx: &mut TenantTx,
    report: &str,
    tz: &str,
    from: Date,
    to: Date,
    today: Date,
) -> ApiResult<Vec<(String, String)>> {
    let mut l: Vec<(String, String)> = Vec::new();
    let mut push = |k: &str, v: String| l.push((k.to_owned(), v));
    match report {
        "financeiro" => {
            let s = base::sales(tx, tz, from, to, None).await?;
            let inc: i64 = base::receipts(tx, from, to)
                .await?
                .iter()
                .map(|m| m.net_cents)
                .sum();
            let out: i64 = base::expenses(tx, from, to)
                .await?
                .iter()
                .map(|m| m.gross_cents)
                .sum();
            push("Vendas", brl(s.sales_cents));
            push("Serviços", brl(s.services_cents));
            push("Produtos", brl(s.products_cents));
            push("Comandas", s.orders.to_string());
            push("Ticket médio", brl(dom::ticket(s.sales_cents, s.orders)));
            push("Recebido (líquido)", brl(inc));
            push("Despesas pagas", brl(out));
            push("Saldo do período", brl(inc - out));
        }
        "agendamentos" => {
            let rows: Vec<Count> = base::appointments_by_status(tx, tz, from, to, None).await?;
            let total: i64 = rows.iter().map(|c| c.count).sum();
            push("Agendamentos", total.to_string());
            for c in rows {
                let label = match c.key.as_str() {
                    "billed" => "Atendidos e faturados",
                    "cancelled" => "Cancelados",
                    "no_show" => "Faltas",
                    "confirmed" => "Confirmados",
                    "unconfirmed" => "Sem confirmação",
                    "waiting" => "Aguardando",
                    _ => "Em atendimento",
                };
                push(label, c.count.to_string());
            }
        }
        "clientes" => {
            let served = base::served(tx, tz, from, to).await?;
            let (novas, voltaram) = base::came_back(tx, tz, from, to).await?;
            push("Clientes atendidas", served.len().to_string());
            push("Clientes novas", novas.to_string());
            push("Novas que já voltaram", voltaram.to_string());
            for c in served.iter().take(5) {
                push(&format!("  {}", c.full_name), brl(c.spent_cents));
            }
        }
        "profissionais" => {
            for p in repo::professionals(tx, tz, from, to, None).await? {
                push(
                    &p.display_name,
                    format!(
                        "{} · {} serviços · {} clientes",
                        brl(p.services_cents + p.products_cents),
                        p.services,
                        p.clients
                    ),
                );
            }
        }
        "vendas" => {
            for m in repo::by_method(tx, tz, from, to).await? {
                push(&m.key, brl(m.cents));
            }
            push("", String::new());
            for (i, r) in base::top_items(tx, tz, from, to, None, "service", 5)
                .await?
                .into_iter()
                .enumerate()
            {
                push(
                    &format!("{}º {}", i + 1, r.name),
                    format!("{} · {}×", brl(r.cents), r.count),
                );
            }
        }
        "estoque" => {
            let n = repo::stock_now(tx, today).await?;
            push("Valor em estoque (custo)", brl(n.value_cents));
            push("Abaixo do mínimo", n.below_min.to_string());
            push("Lotes vencendo em 30 dias", n.lots_expiring_30d.to_string());
            push("Lotes vencidos com saldo", n.lots_expired.to_string());
            for m in repo::stock_moves(tx, tz, from, to).await? {
                let label = match m.key.as_str() {
                    "sale" => "Vendido",
                    "consumption" => "Consumido em serviços",
                    "purchase" => "Comprado",
                    "loss" => "Perdas",
                    "adjust" => "Ajustes",
                    "transfer" => "Transferências",
                    "internal_sale" => "Venda interna",
                    _ => "Estornos",
                };
                push(label, brl(m.cents));
            }
        }
        _ => {
            let kinds = repo::messages_by_kind(tx, tz, from, to).await?;
            let total: i64 = kinds.iter().map(|k| k.total).sum();
            let failed: i64 = kinds.iter().map(|k| k.failed).sum();
            let inbox = repo::inbox_stats(tx, tz, from, to).await?;
            push("Mensagens enviadas", total.to_string());
            push("Falhas", failed.to_string());
            push("Conversas recebidas", inbox.conversations.to_string());
            push("Respostas da equipe", inbox.replies.to_string());
            if let Some(m) = inbox.avg_response_min {
                push("Tempo médio de resposta", format!("{m} min"));
            }
        }
    }
    Ok(l)
}

/// Monta e enfileira o e-mail para cada destinatário. Devolve quantos.
async fn deliver(tx: &mut TenantTx, s: &Schedule, domain: &str) -> ApiResult<usize> {
    let tz = agenda_repo::timezone(tx).await?;
    let (today, _) = agenda_repo::local_now(tx, &tz).await?;
    let (from, to) = dom::preset_period(&s.period, today).unwrap_or((today, today));
    let lines = summary(tx, &s.report, &tz, from, to, today).await?;
    let salon = mayas_db::repo::tenants::company(tx).await?.settings.name;
    let title = dom::report_name(&s.report).unwrap_or("Relatório");
    let label = if from == to {
        date_br(from)
    } else {
        format!("{} a {}", date_br(from), date_br(to))
    };
    let body = dom::email_body(
        &salon,
        &format!("{title} ({})", s.name),
        &label,
        &lines,
        &format!(
            "https://{domain}/relatorios?visao={}&de={from}&ate={to}",
            s.report
        ),
    );
    for r in &s.recipients {
        agenda_repo::enqueue_message(
            tx,
            "email",
            r,
            None,
            "report",
            &body,
            Some(("report_schedule", s.id)),
        )
        .await?;
    }
    Ok(s.recipients.len())
}

/// Rotina de 15 min: envia os relatórios agendados que venceram.
pub async fn send_due(tx: &mut TenantTx, domain: &str) -> ApiResult<usize> {
    let now = OffsetDateTime::now_utc();
    let due = repo::due(tx, now).await?;
    let mut n = 0;
    for s in due {
        deliver(tx, &s, domain).await?;
        let (tz, local) = local_now(tx).await?;
        let next = to_utc(tx, &tz, dom::next_run(&s.frequency, s.day, s.hour, local)).await?;
        repo::mark_sent(tx, s.id, next).await?;
        n += 1;
    }
    Ok(n)
}

pub async fn send_due_all(pool: &PgPool, domain: &str) -> ApiResult<usize> {
    let mut n = 0;
    for t in repo::tenants_due(pool).await? {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += send_due(&mut tx, domain).await?;
        tx.commit().await?;
    }
    Ok(n)
}
