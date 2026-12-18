//! Metas por profissional (CO-08): alvo do mês em faturamento, serviços,
//! produtos ou ticket médio, com bônus lançado nas comissões quando bate.
//! A rotina de 15 min marca quem bateu, avisa e, virado o mês, lança o
//! bônus das metas atingidas.

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::commissions as commission_repo;
use mayas_db::repo::goals::{self as repo, Goal, NewGoal, ProTotals};
use mayas_db::repo::{notifications, professionals, users};
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::goal::{self as dom, Metric, Pace, Totals};
use mayas_domain::settings::{Channel, NotificationEvent};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

fn month_str(d: Date) -> String {
    format!("{:04}-{:02}", d.year(), u8::from(d.month()))
}

fn parse_month(s: Option<&str>, today: Date) -> ApiResult<Date> {
    match s.filter(|s| !s.is_empty()) {
        None => Ok(dom::month_bounds(today).0),
        Some(s) => {
            dom::parse_month(s).ok_or_else(|| ApiError::invalid("month", "Mês no formato AAAA-MM."))
        }
    }
}

fn goal_err(e: dom::GoalError) -> ApiError {
    ApiError::invalid(e.field, e.message)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GoalView {
    #[serde(flatten)]
    pub goal: Goal,
    pub metric_label: &'static str,
    pub is_money: bool,
    pub value: i64,
    pub progress_bp: i64,
    pub reached: bool,
    #[schema(value_type = Object)]
    pub pace: Pace,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GoalsReport {
    /// `AAAA-MM`.
    pub month: String,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
    pub goals: Vec<GoalView>,
}

fn totals_for(all: &[ProTotals], pro: Uuid) -> Totals {
    all.iter()
        .find(|t| t.professional_id == pro)
        .map(|t| Totals {
            revenue_cents: t.revenue_cents,
            services: t.services,
            products_cents: t.products_cents,
            orders: t.orders,
        })
        .unwrap_or_default()
}

fn view(g: Goal, all: &[ProTotals], today: Date) -> GoalView {
    let metric = Metric::parse(&g.metric).unwrap_or(Metric::Revenue);
    let value = totals_for(all, g.professional_id).value(metric);
    let pace = dom::pace(metric, value, g.target, g.month, today);
    GoalView {
        metric_label: metric.label(),
        is_money: metric.is_money(),
        progress_bp: dom::progress_bp(value, g.target),
        reached: value >= g.target,
        value,
        pace,
        goal: g,
    }
}

async fn views(
    tx: &mut TenantTx,
    month: Date,
    pro: Option<Uuid>,
    today: Date,
) -> ApiResult<Vec<GoalView>> {
    let goals = repo::list(tx, Some(month), pro, None).await?;
    if goals.is_empty() {
        return Ok(Vec::new());
    }
    let (from, to) = dom::month_bounds(month);
    let all = repo::totals(tx, from, to).await?;
    Ok(goals.into_iter().map(|g| view(g, &all, today)).collect())
}

fn visible_pro(ctx: &Ctx, asked: Option<Uuid>) -> ApiResult<Option<Uuid>> {
    if ctx.scope(Module::Commissions) == Scope::Own {
        let me = ctx
            .professional_id
            .map(|p| p.into_uuid())
            .ok_or(ApiError::Forbidden)?;
        if asked.is_some_and(|a| a != me) {
            return Err(ApiError::Forbidden);
        }
        return Ok(Some(me));
    }
    Ok(asked)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GoalsQuery {
    /// `AAAA-MM`; padrão: mês corrente.
    pub month: Option<String>,
    pub professional_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/goals", tag = "commissions", params(GoalsQuery),
    responses((status = 200, body = GoalsReport)))]
pub async fn list(mut ctx: Ctx, Query(q): Query<GoalsQuery>) -> ApiResult<Json<GoalsReport>> {
    ctx.require(Module::Commissions, Action::Access)?;
    let pro = visible_pro(&ctx, q.professional_id)?;
    let today = today(&mut ctx.tx).await?;
    let month = parse_month(q.month.as_deref(), today)?;
    let goals = views(&mut ctx.tx, month, pro, today).await?;
    Ok(Json(GoalsReport {
        month: month_str(month),
        today,
        goals,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GoalInput {
    /// Uma ou várias profissionais (a mesma meta para cada uma).
    pub professional_ids: Vec<Uuid>,
    /// `revenue`, `services`, `products` ou `ticket`.
    pub metric: String,
    /// `AAAA-MM`.
    pub month: String,
    /// Centavos (dinheiro) ou quantidade (serviços).
    pub target: i64,
    #[serde(default)]
    pub bonus_cents: i64,
    #[serde(default)]
    pub notes: String,
}

fn check_notes(n: &str) -> ApiResult<String> {
    let n = n.trim();
    if n.chars().count() > 200 {
        return Err(ApiError::invalid("notes", "Observação com até 200 letras."));
    }
    Ok(n.to_owned())
}

#[utoipa::path(post, path = "/api/goals", tag = "commissions", request_body = GoalInput,
    responses((status = 201, body = [Goal]), (status = 409)))]
pub async fn create(
    mut ctx: Ctx,
    Json(i): Json<GoalInput>,
) -> ApiResult<(StatusCode, Json<Vec<Goal>>)> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let metric = Metric::parse(&i.metric)
        .ok_or_else(|| ApiError::invalid("metric", "Escolha o tipo de meta."))?;
    dom::check(metric, i.target, i.bonus_cents).map_err(goal_err)?;
    let today = today(&mut ctx.tx).await?;
    let month = parse_month(Some(&i.month), today)?;
    if month < dom::month_bounds(today).0 {
        return Err(ApiError::invalid(
            "month",
            "Meta é para o mês corrente ou os próximos.",
        ));
    }
    if i.professional_ids.is_empty() || i.professional_ids.len() > 100 {
        return Err(ApiError::invalid(
            "professional_ids",
            "Escolha ao menos uma profissional.",
        ));
    }
    let notes = check_notes(&i.notes)?;
    let mut ids = i.professional_ids.clone();
    ids.sort();
    ids.dedup();
    let mut out = Vec::new();
    for pro in ids {
        let p = professionals::get(&mut ctx.tx, pro.into())
            .await?
            .ok_or_else(|| ApiError::invalid("professional_ids", "Profissional não encontrada."))?;
        if repo::list(&mut ctx.tx, Some(month), Some(pro), None)
            .await?
            .iter()
            .any(|g| g.metric == metric.as_str())
        {
            return Err(ApiError::rule(format!(
                "{} já tem meta de {} neste mês. Edite a que existe.",
                p.display_name,
                metric.label().to_lowercase()
            )));
        }
        let id = Uuid::now_v7();
        repo::insert(
            &mut ctx.tx,
            &NewGoal {
                id,
                professional_id: pro,
                metric: metric.as_str(),
                month,
                target: i.target,
                bonus_cents: i.bonus_cents,
                notes: &notes,
                by: Some(ctx.user.id.into_uuid()),
            },
        )
        .await?;
        let g = repo::get(&mut ctx.tx, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        ctx.audit("goals.created", "goal", Some(id), NONE, Some(&g))
            .await?;
        out.push(g);
    }
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GoalUpdate {
    pub target: i64,
    #[serde(default)]
    pub bonus_cents: i64,
    #[serde(default)]
    pub notes: String,
    pub version: i64,
}

#[utoipa::path(put, path = "/api/goals/{id}", tag = "commissions", request_body = GoalUpdate,
    responses((status = 200, body = Goal), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<GoalUpdate>,
) -> ApiResult<Json<Goal>> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let old = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if old.bonus_entry_id.is_some() {
        return Err(ApiError::rule(
            "O bônus desta meta já foi lançado. Ela não muda mais.",
        ));
    }
    let metric = Metric::parse(&old.metric).unwrap_or(Metric::Revenue);
    dom::check(metric, i.target, i.bonus_cents).map_err(goal_err)?;
    let notes = check_notes(&i.notes)?;
    if !repo::update(&mut ctx.tx, id, i.version, i.target, i.bonus_cents, &notes).await? {
        return Err(ApiError::Conflict);
    }
    let g = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit("goals.updated", "goal", Some(id), Some(&old), Some(&g))
        .await?;
    ctx.commit().await?;
    Ok(Json(g))
}

#[utoipa::path(delete, path = "/api/goals/{id}", tag = "commissions", responses((status = 204), (status = 409)))]
pub async fn delete(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let old = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !repo::delete(&mut ctx.tx, id).await? {
        return Err(ApiError::rule(
            "O bônus desta meta já foi lançado. Ela não pode ser excluída.",
        ));
    }
    ctx.audit("goals.deleted", "goal", Some(id), Some(&old), NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CopyInput {
    /// `AAAA-MM` de origem.
    pub from: String,
    /// `AAAA-MM` de destino.
    pub to: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CopyResult {
    pub created: usize,
    pub skipped: usize,
}

/// Repete as metas de um mês em outro (as que já existem no destino ficam).
#[utoipa::path(post, path = "/api/goals/copy", tag = "commissions", request_body = CopyInput,
    responses((status = 200, body = CopyResult)))]
pub async fn copy(mut ctx: Ctx, Json(i): Json<CopyInput>) -> ApiResult<Json<CopyResult>> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let today = today(&mut ctx.tx).await?;
    let from = parse_month(Some(&i.from), today)?;
    let to = parse_month(Some(&i.to), today)?;
    if to < dom::month_bounds(today).0 || to == from {
        return Err(ApiError::invalid(
            "to",
            "Copie para o mês corrente ou um dos próximos.",
        ));
    }
    let src = repo::list(&mut ctx.tx, Some(from), None, None).await?;
    if src.is_empty() {
        return Err(ApiError::rule("Não há metas no mês de origem."));
    }
    let dst = repo::list(&mut ctx.tx, Some(to), None, None).await?;
    let (mut created, mut skipped) = (0, 0);
    for g in src {
        if dst
            .iter()
            .any(|d| d.professional_id == g.professional_id && d.metric == g.metric)
        {
            skipped += 1;
            continue;
        }
        repo::insert(
            &mut ctx.tx,
            &NewGoal {
                id: Uuid::now_v7(),
                professional_id: g.professional_id,
                metric: &g.metric,
                month: to,
                target: g.target,
                bonus_cents: g.bonus_cents,
                notes: &g.notes,
                by: Some(ctx.user.id.into_uuid()),
            },
        )
        .await?;
        created += 1;
    }
    ctx.audit(
        "goals.copied",
        "goal",
        None,
        NONE,
        Some(
            &serde_json::json!({"from": month_str(from), "to": month_str(to), "created": created}),
        ),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(CopyResult { created, skipped }))
}

/// Lança o bônus como bonificação pendente nas comissões. Devolve o id
/// do lançamento, ou `None` se não cabe (sem bônus, não bateu, já lançado).
async fn launch_bonus(
    tx: &mut TenantTx,
    g: &GoalView,
    today: Date,
    by: Option<Uuid>,
) -> ApiResult<Option<Uuid>> {
    if !g.reached || g.goal.bonus_cents <= 0 || g.goal.bonus_entry_id.is_some() {
        return Ok(None);
    }
    let metric = Metric::parse(&g.goal.metric).unwrap_or(Metric::Revenue);
    let (_, last) = dom::month_bounds(g.goal.month);
    let entry = Uuid::now_v7();
    commission_repo::add_manual(
        tx,
        entry,
        g.goal.professional_id,
        "bonus",
        g.goal.bonus_cents,
        last.min(today),
        &dom::bonus_note(metric, g.goal.month),
        by,
    )
    .await?;
    if !repo::set_bonus_entry(tx, g.goal.id, entry).await? {
        return Err(ApiError::rule("O bônus desta meta já foi lançado."));
    }
    Ok(Some(entry))
}

#[utoipa::path(post, path = "/api/goals/{id}/bonus", tag = "commissions",
    responses((status = 200, body = Goal), (status = 409)))]
pub async fn bonus(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Goal>> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let today = today(&mut ctx.tx).await?;
    let g = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let (from, to) = dom::month_bounds(g.month);
    let all = repo::totals(&mut ctx.tx, from, to).await?;
    let v = view(g, &all, today);
    if v.goal.bonus_entry_id.is_some() {
        return Err(ApiError::rule("O bônus desta meta já foi lançado."));
    }
    if v.goal.bonus_cents <= 0 {
        return Err(ApiError::rule("Esta meta não tem bônus."));
    }
    if !v.reached {
        return Err(ApiError::rule("A meta ainda não foi atingida."));
    }
    let by = Some(ctx.user.id.into_uuid());
    let entry = launch_bonus(&mut ctx.tx, &v, today, by).await?;
    let g = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "goals.bonus_launched",
        "goal",
        Some(id),
        NONE,
        Some(
            &serde_json::json!({"entry_id": entry, "bonus_cents": g.bonus_cents, "value": v.value}),
        ),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(g))
}

async fn notify(
    tx: &mut TenantTx,
    to: &[Uuid],
    title: &str,
    body: &str,
    link: &str,
) -> ApiResult<()> {
    for uid in to {
        let Some(u) = users::get(tx, (*uid).into()).await? else {
            continue;
        };
        if u.notification_prefs
            .wants(NotificationEvent::GoalReached, Channel::Web)
        {
            notifications::push(
                tx,
                *uid,
                NotificationEvent::GoalReached.as_str(),
                title,
                body,
                Some(link),
            )
            .await?;
        }
    }
    Ok(())
}

/// Rotina: marca e avisa metas atingidas e, virado o mês, lança os bônus.
pub async fn evaluate(tx: &mut TenantTx) -> ApiResult<usize> {
    let today = today(tx).await?;
    let (cur, _) = dom::month_bounds(today);
    let prev = dom::month_bounds(cur - time::Duration::days(1)).0;
    let mut n = 0;
    let managers = repo::managers(tx).await?;
    for month in repo::months_with_goals(tx, prev).await? {
        if month > cur {
            continue;
        }
        for g in views(tx, month, None, today).await? {
            if g.reached && g.goal.reached_at.is_none() && repo::mark_reached(tx, g.goal.id).await?
            {
                let mut to = managers.clone();
                if let Some(p) = professionals::get(tx, g.goal.professional_id.into()).await?
                    && let Some(u) = p.user_id
                {
                    to.push(u.into_uuid());
                }
                to.sort();
                to.dedup();
                let bonus = if g.goal.bonus_cents > 0 {
                    format!(
                        " Bônus de {}.",
                        mayas_domain::catalog::brl(g.goal.bonus_cents)
                    )
                } else {
                    String::new()
                };
                notify(
                    tx,
                    &to,
                    &format!(
                        "{} bateu a meta de {}",
                        g.goal.professional_name,
                        g.metric_label.to_lowercase()
                    ),
                    &format!("Meta do mês atingida.{bonus}"),
                    &format!("/comissoes?visao=metas&mes={}", month_str(month)),
                )
                .await?;
                n += 1;
            }
            // Mês encerrado: o bônus entra no próximo fechamento.
            if month < cur
                && let Some(entry) = launch_bonus(tx, &g, today, None).await?
            {
                mayas_db::repo::audit::log(
                    tx,
                    None,
                    "goals.bonus_launched",
                    "goal",
                    Some(g.goal.id),
                    NONE,
                    Some(&serde_json::json!({"entry_id": entry, "bonus_cents": g.goal.bonus_cents, "value": g.value, "auto": true})),
                )
                .await?;
                n += 1;
            }
        }
    }
    Ok(n)
}

pub async fn evaluate_all(pool: &mayas_db::PgPool) -> Result<usize, ApiError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += evaluate(&mut tx).await?;
        tx.commit().await?;
    }
    Ok(n)
}
