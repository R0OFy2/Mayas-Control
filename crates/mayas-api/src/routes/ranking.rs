//! Ranking da equipe (CO-10). Usa as mesmas contas dos relatórios de
//! profissionais (RL-05): ocupação da agenda, ticket médio, clientes que
//! voltaram e a média das avaliações, com os pesos do salão.
//!
//! Quem vê os relatórios do salão vê tudo. A profissional (acesso às próprias
//! comissões ou relatórios "somente os seus") vê a própria
//! linha completa e, se o salão liberar, a posição e a pontuação das colegas
//! (sem os valores delas).

use mayas_db::repo::ranking as repo;
use mayas_db::repo::reports_v15 as perf_repo;
use mayas_domain::access::{Action, Module};
use mayas_domain::ranking::{self as dom, Input, Metric, Settings, Weights};
use mayas_domain::report as rdom;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::reports::{Period, PeriodQuery, period};
use crate::auth::Ctx;
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct RankRow {
    pub professional_id: Uuid,
    pub display_name: String,
    pub color: String,
    pub position: Option<u32>,
    /// Posições ganhas (+) ou perdidas (−) desde o período anterior.
    pub movement: Option<i64>,
    pub score: i64,
    #[schema(value_type = Vec<String>)]
    pub leads: Vec<Metric>,
    /// Valores: só para quem vê o salão todo ou na própria linha.
    pub orders: Option<i64>,
    pub occupancy_bp: Option<i64>,
    pub ticket_cents: Option<i64>,
    pub retention_bp: Option<i64>,
    pub rating_x100: Option<i64>,
    pub reviews: Option<i64>,
    /// Comandas que faltam para entrar no ranking.
    pub missing_orders: i64,
    pub me: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RankingView {
    pub period: Period,
    pub rows: Vec<RankRow>,
    #[schema(value_type = Object)]
    pub settings: Settings,
    /// Vê o salão inteiro (e pode mudar as regras, se tiver Equipe > Editar).
    pub full: bool,
    pub can_configure: bool,
}

async fn compute(
    ctx: &mut Ctx,
    tz: &str,
    from: time::Date,
    to: time::Date,
) -> ApiResult<(Vec<Input>, Vec<perf_repo::ProPerf>)> {
    let perf = perf_repo::professionals(&mut ctx.tx, tz, from, to, None).await?;
    let occ = super::reports::occupancy(ctx, tz, from, to, None).await?;
    let ratings = repo::ratings(&mut ctx.tx, tz, from, to).await?;
    let inputs = perf
        .iter()
        .map(|p| {
            let o = occ.iter().find(|o| o.professional_id == p.professional_id);
            let r = ratings.iter().find(|r| r.0 == p.professional_id);
            Input {
                id: p.professional_id,
                name: p.display_name.clone(),
                orders: p.orders,
                occupancy_bp: o.filter(|o| o.available_min > 0).map(|o| o.occupancy_bp),
                ticket_cents: rdom::ticket(p.services_cents + p.products_cents, p.orders),
                retention_bp: rdom::share_bp(p.returning_clients, p.clients),
                rating_x100: r.map_or(0, |r| r.1),
                reviews: r.map_or(0, |r| r.2),
            }
        })
        .collect();
    Ok((inputs, perf))
}

#[utoipa::path(get, path = "/api/team/ranking", tag = "team", params(PeriodQuery),
    responses((status = 200, body = RankingView)))]
pub async fn get(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<RankingView>> {
    // Salão inteiro: relatórios com "ver todos". A profissional entra pelo
    // acesso às próprias comissões e vê a própria linha.
    let full = ctx.can(Module::Reports, Action::Access)
        && ctx.own_professional_filter(Module::Reports).is_none();
    let own = if full {
        None
    } else if ctx.can(Module::Commissions, Action::Access)
        || ctx.can(Module::Reports, Action::Access)
    {
        Some(
            ctx.professional_id
                .map(|p| p.into_uuid())
                .ok_or(ApiError::Forbidden)?,
        )
    } else {
        return Err(ApiError::Forbidden);
    };
    let (tz, mut p) = period(&mut ctx, q.from, q.to).await?;
    // Comparação com o período anterior pedido (mês corrente → mês passado inteiro).
    let (pf, pt) = rdom::previous(p.from, p.to);
    // Dias que ainda não chegaram não contam (derrubariam a ocupação).
    p.to = p.to.min(p.today).max(p.from);
    let s = repo::settings(&mut ctx.tx).await?;
    let (inputs, perf) = compute(&mut ctx, &tz, p.from, p.to).await?;
    let ranked = dom::rank(&inputs, &s);
    let (prev_in, _) = compute(&mut ctx, &tz, pf, pt).await?;
    let prev = dom::rank(&prev_in, &s);
    let mut rows: Vec<RankRow> = inputs
        .iter()
        .zip(ranked)
        .zip(perf.iter())
        .map(|((i, r), pp)| {
            let me = own == Some(i.id);
            let show = full || me;
            let before = prev.iter().find(|x| x.id == i.id).and_then(|x| x.position);
            RankRow {
                professional_id: i.id,
                display_name: i.name.clone(),
                color: pp.color.clone(),
                position: r.position,
                movement: dom::movement(r.position, before),
                score: r.score,
                leads: r.leads,
                orders: show.then_some(i.orders),
                occupancy_bp: if show { i.occupancy_bp } else { None },
                ticket_cents: show.then_some(i.ticket_cents),
                retention_bp: show.then_some(i.retention_bp),
                rating_x100: (show && i.reviews > 0).then_some(i.rating_x100),
                reviews: show.then_some(i.reviews),
                missing_orders: (i64::from(s.min_orders) - i.orders).max(0),
                me,
            }
        })
        .collect();
    rows.sort_by(|a, b| match (a.position, b.position) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.display_name.cmp(&b.display_name),
    });
    if !full && !s.show_team {
        rows.retain(|r| r.me);
    }
    let can_configure = ctx.can(Module::Team, Action::Edit) && full;
    ctx.commit().await?;
    Ok(Json(RankingView {
        period: p,
        rows,
        settings: s,
        full,
        can_configure,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SettingsInput {
    pub occupancy: u8,
    pub ticket: u8,
    pub retention: u8,
    pub rating: u8,
    pub min_orders: u32,
    pub min_reviews: u32,
    pub show_team: bool,
}

#[utoipa::path(put, path = "/api/team/ranking/settings", tag = "team", request_body = SettingsInput,
    responses((status = 200, body = Object), (status = 400)))]
pub async fn put_settings(mut ctx: Ctx, Json(i): Json<SettingsInput>) -> ApiResult<Json<Settings>> {
    ctx.require(Module::Team, Action::Edit)?;
    let s = Settings {
        weights: Weights {
            occupancy: i.occupancy,
            ticket: i.ticket,
            retention: i.retention,
            rating: i.rating,
        },
        min_orders: i.min_orders,
        min_reviews: i.min_reviews,
        show_team: i.show_team,
    };
    s.validate().map_err(|(f, m)| ApiError::invalid(f, m))?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit(
        "team.ranking_settings",
        "tenant",
        None,
        Some(&before),
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}
