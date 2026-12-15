//! Comissões (CO-02 a CO-06): regras do salão e da profissional, extrato
//! com a conta explicada, bonificações e descontos, fechamento em lote com
//! vales, pagamento com trava de duplicidade e recibo assinado.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::commissions::{
    self as repo, AdvanceRow, Closing, ClosingFilter, Line, LineFilter, PendingRow, Signature,
};
use mayas_db::repo::finance::{self, NewTransaction};
use mayas_db::repo::professionals;
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::commission::{self as dom, Advance, Overrides, Rules};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Date, Duration};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

pub(crate) async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

fn rules_error(e: dom::RulesError) -> ApiError {
    match e {
        dom::RulesError::AdminFee => ApiError::invalid("admin_fee_bp", e.to_string()),
        dom::RulesError::Assistant => ApiError::invalid("assistant_bp", e.to_string()),
    }
}

/// Profissional que o usuário pode ver: com escopo "somente os seus", só a
/// própria; sem profissional ligado, nenhuma.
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

fn period(from: Option<Date>, to: Option<Date>, today: Date) -> ApiResult<(Date, Date)> {
    let to = to.unwrap_or(today);
    let from = from.unwrap_or_else(|| to.replace_day(1).unwrap_or(to));
    if from > to {
        return Err(ApiError::invalid("from", "O início vem antes do fim."));
    }
    if (to - from).whole_days() > 366 {
        return Err(ApiError::invalid(
            "from",
            "Escolha um período de até um ano.",
        ));
    }
    Ok((from, to))
}

// ---- Regras (CO-02) ----

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RulesBody {
    #[schema(value_type = Object)]
    pub rules: Rules,
}

#[utoipa::path(get, path = "/api/commissions/settings", tag = "commissions", responses((status = 200, body = RulesBody)))]
pub async fn get_settings(mut ctx: Ctx) -> ApiResult<Json<RulesBody>> {
    if !ctx.can(Module::Commissions, Action::Access) && !ctx.can(Module::Settings, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(RulesBody {
        rules: repo::rules(&mut ctx.tx).await?,
    }))
}

#[utoipa::path(put, path = "/api/commissions/settings", tag = "commissions", request_body = RulesBody,
    responses((status = 200, body = RulesBody)))]
pub async fn put_settings(mut ctx: Ctx, Json(i): Json<RulesBody>) -> ApiResult<Json<RulesBody>> {
    ctx.require(Module::Settings, Action::Edit)?;
    i.rules.validate().map_err(rules_error)?;
    let before = repo::rules(&mut ctx.tx).await?;
    repo::set_rules(&mut ctx.tx, &i.rules).await?;
    ctx.audit(
        "commissions.settings_updated",
        "tenant",
        None,
        Some(&before),
        Some(&i.rules),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(i))
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ProRules {
    #[schema(value_type = Object)]
    pub overrides: Overrides,
    /// Regras que valem para ela (salão + próprias).
    #[serde(default)]
    #[schema(value_type = Object)]
    pub effective: Option<Rules>,
}

#[utoipa::path(get, path = "/api/commissions/professionals/{id}/rules", tag = "commissions",
    responses((status = 200, body = ProRules)))]
pub async fn get_pro_rules(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ProRules>> {
    if !ctx.can(Module::Settings, Action::Access) && !ctx.can(Module::Team, Action::Access) {
        visible_pro(&ctx, Some(id))?;
        ctx.require(Module::Commissions, Action::Access)?;
    }
    let o = repo::overrides(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let base = repo::rules(&mut ctx.tx).await?;
    Ok(Json(ProRules {
        overrides: o,
        effective: Some(base.with(&o)),
    }))
}

#[utoipa::path(put, path = "/api/commissions/professionals/{id}/rules", tag = "commissions", request_body = ProRules,
    responses((status = 200, body = ProRules)))]
pub async fn put_pro_rules(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ProRules>,
) -> ApiResult<Json<ProRules>> {
    ctx.require(Module::Settings, Action::Edit)?;
    i.overrides.validate().map_err(rules_error)?;
    let before = repo::overrides(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::set_overrides(&mut ctx.tx, id, &i.overrides).await?;
    let base = repo::rules(&mut ctx.tx).await?;
    ctx.audit(
        "commissions.professional_rules_updated",
        "professional",
        Some(id),
        Some(&before),
        Some(&i.overrides),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(ProRules {
        overrides: i.overrides,
        effective: Some(base.with(&i.overrides)),
    }))
}

// ---- Extrato ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LinesQuery {
    pub professional_id: Option<Uuid>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub to: Option<Date>,
    pub status: Option<String>,
    pub closing_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/commissions/lines", tag = "commissions", params(LinesQuery),
    responses((status = 200, body = [Line])))]
pub async fn lines(mut ctx: Ctx, Query(q): Query<LinesQuery>) -> ApiResult<Json<Vec<Line>>> {
    ctx.require(Module::Commissions, Action::Access)?;
    let pro = visible_pro(&ctx, q.professional_id)?;
    Ok(Json(
        repo::lines(
            &mut ctx.tx,
            &LineFilter {
                professional_id: pro,
                from: q.from,
                to: q.to,
                status: q.status.filter(|s| !s.is_empty()),
                closing_id: q.closing_id,
            },
        )
        .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeriodQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub to: Option<Date>,
    pub professional_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SummaryRow {
    #[serde(flatten)]
    pub pending: PendingRow,
    /// Vales ainda não descontados, dados até o fim do período.
    pub advances_open_cents: i64,
    /// Vales que caberiam neste fechamento.
    pub advances_cents: i64,
    pub total_cents: i64,
    /// Último fechamento que cobre o período (o que já foi fechado).
    pub closed: Option<ClosedRef>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClosedRef {
    pub id: Uuid,
    pub number: i32,
    pub status: String,
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub advances_cents: i64,
    pub total_cents: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommissionSummary {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub to: Date,
    pub rows: Vec<SummaryRow>,
}

#[utoipa::path(get, path = "/api/commissions/summary", tag = "commissions", params(PeriodQuery),
    responses((status = 200, body = CommissionSummary)))]
pub async fn summary(
    mut ctx: Ctx,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<CommissionSummary>> {
    ctx.require(Module::Commissions, Action::Access)?;
    let pro = visible_pro(&ctx, q.professional_id)?;
    let today = today(&mut ctx.tx).await?;
    let (from, to) = period(q.from, q.to, today)?;
    let pending = repo::pending(&mut ctx.tx, from, to, pro).await?;
    let advances = repo::open_advances(&mut ctx.tx, pro, to).await?;
    let existing = repo::closings(
        &mut ctx.tx,
        &ClosingFilter {
            professional_id: pro,
            from: Some(from),
            to: Some(to),
            ..ClosingFilter::default()
        },
    )
    .await?;
    let rows = pending
        .into_iter()
        .map(|p| {
            let adv: Vec<Advance<Uuid>> = advances
                .iter()
                .filter(|a| a.professional_id == p.professional_id)
                .map(|a| Advance {
                    id: a.id,
                    cents: a.amount_cents,
                })
                .collect();
            let c = dom::close(p.commissions_cents, p.bonus_cents, p.deduction_cents, &adv);
            let mine: Vec<&Closing> = existing
                .iter()
                .filter(|e| e.professional_id == p.professional_id)
                .collect();
            let closed = (!mine.is_empty()).then(|| ClosedRef {
                id: mine[0].id,
                number: mine[0].number,
                status: mine[0].status.clone(),
                commissions_cents: mine.iter().map(|e| e.commissions_cents).sum(),
                bonus_cents: mine.iter().map(|e| e.bonus_cents).sum(),
                deduction_cents: mine.iter().map(|e| e.deduction_cents).sum(),
                advances_cents: mine.iter().map(|e| e.advances_cents).sum(),
                total_cents: mine.iter().map(|e| e.total_cents).sum(),
            });
            SummaryRow {
                advances_open_cents: adv.iter().map(|a| a.cents).sum(),
                advances_cents: c.advances_cents,
                total_cents: c.total_cents,
                closed,
                pending: p,
            }
        })
        .collect();
    Ok(Json(CommissionSummary { from, to, rows }))
}

// ---- Simulador (CO-04) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct Simulation {
    pub professional_id: Uuid,
    pub professional_name: String,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub to: Date,
    #[schema(value_type = Object)]
    pub rules: Rules,
    pub lines: Vec<Line>,
    pub advances: Vec<AdvanceRow>,
    /// Vales que entram neste fechamento.
    pub advances_taken: Vec<Uuid>,
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub advances_cents: i64,
    pub advances_left_cents: i64,
    pub total_cents: i64,
}

async fn simulate_tx(
    tx: &mut TenantTx,
    pro: Uuid,
    from: Date,
    to: Date,
) -> ApiResult<(Simulation, dom::Closing<Uuid>)> {
    let p = professionals::get(tx, pro.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    let rules = repo::effective(tx, pro).await?;
    let lines = repo::lines(
        tx,
        &LineFilter {
            professional_id: Some(pro),
            from: Some(from),
            to: Some(to),
            status: Some("pending".into()),
            closing_id: None,
        },
    )
    .await?;
    let advances = repo::open_advances(tx, Some(pro), to).await?;
    let (mut c, mut b, mut d) = (0, 0, 0);
    for l in &lines {
        match l.kind.as_str() {
            "bonus" => b += l.amount_cents,
            "deduction" => d += l.amount_cents,
            _ => c += l.amount_cents,
        }
    }
    let adv: Vec<Advance<Uuid>> = advances
        .iter()
        .map(|a| Advance {
            id: a.id,
            cents: a.amount_cents,
        })
        .collect();
    let closing = dom::close(c, b, d, &adv);
    Ok((
        Simulation {
            professional_id: pro,
            professional_name: p.display_name,
            from,
            to,
            rules,
            lines,
            advances,
            advances_taken: closing.advances.clone(),
            commissions_cents: closing.commissions_cents,
            bonus_cents: closing.bonus_cents,
            deduction_cents: closing.deduction_cents,
            advances_cents: closing.advances_cents,
            advances_left_cents: closing.advances_left_cents,
            total_cents: closing.total_cents,
        },
        closing,
    ))
}

#[utoipa::path(get, path = "/api/commissions/simulate", tag = "commissions", params(PeriodQuery),
    responses((status = 200, body = Simulation)))]
pub async fn simulate(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<Simulation>> {
    ctx.require(Module::Commissions, Action::Access)?;
    let pro = visible_pro(&ctx, q.professional_id)?
        .ok_or_else(|| ApiError::invalid("professional_id", "Escolha a profissional."))?;
    let today = today(&mut ctx.tx).await?;
    let (from, to) = period(q.from, q.to, today)?;
    Ok(Json(simulate_tx(&mut ctx.tx, pro, from, to).await?.0))
}

// ---- Bonificações e descontos ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdjustmentInput {
    pub professional_id: Uuid,
    /// `bonus` ou `deduction`.
    pub kind: String,
    pub amount_cents: i64,
    #[schema(value_type = Option<String>)]
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub competence_on: Option<Date>,
    pub notes: String,
}

#[utoipa::path(post, path = "/api/commissions/adjustments", tag = "commissions", request_body = AdjustmentInput,
    responses((status = 201, body = Line)))]
pub async fn create_adjustment(
    mut ctx: Ctx,
    Json(i): Json<AdjustmentInput>,
) -> ApiResult<(StatusCode, Json<Line>)> {
    ctx.require(Module::Commissions, Action::Edit)?;
    if i.kind != "bonus" && i.kind != "deduction" {
        return Err(ApiError::invalid(
            "kind",
            "Escolha bonificação ou desconto.",
        ));
    }
    if i.amount_cents <= 0 {
        return Err(ApiError::invalid(
            "amount_cents",
            "Informe um valor maior que zero.",
        ));
    }
    let notes = i.notes.trim();
    if notes.is_empty() || notes.chars().count() > 200 {
        return Err(ApiError::invalid(
            "notes",
            "Diga o motivo (até 200 caracteres).",
        ));
    }
    professionals::get(&mut ctx.tx, i.professional_id.into())
        .await?
        .ok_or_else(|| ApiError::invalid("professional_id", "Profissional não encontrada."))?;
    let today = today(&mut ctx.tx).await?;
    let id = Uuid::now_v7();
    let by = Some(ctx.user.id.into_uuid());
    repo::add_manual(
        &mut ctx.tx,
        id,
        i.professional_id,
        &i.kind,
        i.amount_cents,
        i.competence_on.unwrap_or(today),
        notes,
        by,
    )
    .await?;
    let l = repo::line(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "commissions.adjustment_created",
        "commission_entry",
        Some(id),
        NONE,
        Some(&l),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(l)))
}

#[utoipa::path(post, path = "/api/commissions/lines/{id}/reverse", tag = "commissions", responses((status = 204)))]
pub async fn reverse_line(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Commissions, Action::Edit)?;
    let l = repo::line(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if l.kind != "bonus" && l.kind != "deduction" {
        return Err(ApiError::rule(
            "Comissão de comanda sai pela comanda: reabra a comanda para corrigir.",
        ));
    }
    if !repo::reverse_manual(&mut ctx.tx, id).await? {
        return Err(ApiError::rule(
            "Este lançamento já está num fechamento: cancele o fechamento primeiro.",
        ));
    }
    ctx.audit(
        "commissions.adjustment_reversed",
        "commission_entry",
        Some(id),
        Some(&l),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Fechamento (CO-05) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct CloseInput {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub to: Date,
    pub professional_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Skipped {
    pub professional_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CloseResult {
    pub created: Vec<Closing>,
    pub skipped: Vec<Skipped>,
}

#[utoipa::path(post, path = "/api/commissions/closings", tag = "commissions", request_body = CloseInput,
    responses((status = 201, body = CloseResult)))]
pub async fn close(
    mut ctx: Ctx,
    Json(i): Json<CloseInput>,
) -> ApiResult<(StatusCode, Json<CloseResult>)> {
    ctx.require(Module::Commissions, Action::Special)?;
    let today = today(&mut ctx.tx).await?;
    let (from, to) = period(Some(i.from), Some(i.to), today)?;
    if i.professional_ids.is_empty() {
        return Err(ApiError::invalid(
            "professional_ids",
            "Escolha quem vai fechar.",
        ));
    }
    let by = Some(ctx.user.id.into_uuid());
    let mut created = Vec::new();
    let mut skipped = Vec::new();
    let mut ids = i.professional_ids.clone();
    ids.sort_unstable();
    ids.dedup();
    for pro in ids {
        let (sim, totals) = simulate_tx(&mut ctx.tx, pro, from, to).await?;
        if sim.lines.is_empty() && sim.advances_taken.is_empty() {
            skipped.push(Skipped {
                professional_id: pro,
                reason: "Nada pendente no período.".into(),
            });
            continue;
        }
        let id = Uuid::now_v7();
        repo::insert_closing(&mut ctx.tx, id, pro, from, to, &sim.rules, by).await?;
        // O que vale é o que o UPDATE prendeu: se outra pessoa fechou no
        // meio, os lançamentos já não estão pendentes e não entram de novo.
        let (c, b, d) = repo::take_lines(&mut ctx.tx, id, pro, from, to).await?;
        if (c, b, d)
            != (
                totals.commissions_cents,
                totals.bonus_cents,
                totals.deduction_cents,
            )
        {
            return Err(ApiError::Conflict);
        }
        repo::take_advances(&mut ctx.tx, id, &totals.advances).await?;
        repo::set_totals(&mut ctx.tx, id, &totals).await?;
        let cl = repo::closing(&mut ctx.tx, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        ctx.audit("commissions.closed", "commission_closing", Some(id), NONE, Some(&serde_json::json!({
            "number": cl.number, "professional": cl.professional_name, "from": from, "to": to,
            "commissions_cents": cl.commissions_cents, "bonus_cents": cl.bonus_cents,
            "deduction_cents": cl.deduction_cents, "advances_cents": cl.advances_cents, "total_cents": cl.total_cents
        })))
        .await?;
        created.push(cl);
    }
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(CloseResult { created, skipped })))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ClosingsQuery {
    pub professional_id: Option<Uuid>,
    pub status: Option<String>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub to: Option<Date>,
}

#[utoipa::path(get, path = "/api/commissions/closings", tag = "commissions", params(ClosingsQuery),
    responses((status = 200, body = [Closing])))]
pub async fn closings(
    mut ctx: Ctx,
    Query(q): Query<ClosingsQuery>,
) -> ApiResult<Json<Vec<Closing>>> {
    ctx.require(Module::Commissions, Action::Access)?;
    let pro = visible_pro(&ctx, q.professional_id)?;
    Ok(Json(
        repo::closings(
            &mut ctx.tx,
            &ClosingFilter {
                professional_id: pro,
                status: q.status.filter(|s| !s.is_empty()),
                from: q.from,
                to: q.to,
            },
        )
        .await?,
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClosingDetail {
    #[serde(flatten)]
    pub closing: Closing,
    pub lines: Vec<Line>,
    pub advances: Vec<AdvanceRow>,
    /// Hash do conteúdo atual; difere de `content_hash` se algo mudou
    /// depois da assinatura.
    pub current_hash: String,
}

/// Hash do que a profissional assina: número, período, totais, cada
/// lançamento e cada vale.
fn content_hash(c: &Closing, lines: &[Line], advances: &[AdvanceRow]) -> String {
    let doc = serde_json::json!({
        "number": c.number, "professional_id": c.professional_id,
        "from": c.period_from.to_string(), "to": c.period_to.to_string(),
        "commissions_cents": c.commissions_cents, "bonus_cents": c.bonus_cents,
        "deduction_cents": c.deduction_cents, "advances_cents": c.advances_cents, "total_cents": c.total_cents,
        "lines": lines.iter().map(|l| (l.id, l.amount_cents)).collect::<Vec<_>>(),
        "advances": advances.iter().map(|a| (a.id, a.amount_cents)).collect::<Vec<_>>(),
    });
    hex::encode(Sha256::digest(doc.to_string().as_bytes()))
}

async fn detail_tx(tx: &mut TenantTx, id: Uuid) -> ApiResult<ClosingDetail> {
    let closing = repo::closing(tx, id).await?.ok_or(ApiError::NotFound)?;
    let status = if closing.status == "cancelled" {
        Some("reversed".to_string())
    } else {
        None
    };
    let lines = repo::lines(
        tx,
        &LineFilter {
            closing_id: Some(id),
            status,
            ..LineFilter::default()
        },
    )
    .await?;
    let advances = repo::closing_advances(tx, id).await?;
    let current_hash = content_hash(&closing, &lines, &advances);
    Ok(ClosingDetail {
        closing,
        lines,
        advances,
        current_hash,
    })
}

async fn load_visible(ctx: &mut Ctx, id: Uuid) -> ApiResult<ClosingDetail> {
    ctx.require(Module::Commissions, Action::Access)?;
    let d = detail_tx(&mut ctx.tx, id).await?;
    if ctx.scope(Module::Commissions) == Scope::Own
        && ctx.professional_id.map(|p| p.into_uuid()) != Some(d.closing.professional_id)
    {
        return Err(ApiError::NotFound);
    }
    Ok(d)
}

#[utoipa::path(get, path = "/api/commissions/closings/{id}", tag = "commissions",
    responses((status = 200, body = ClosingDetail)))]
pub async fn closing(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ClosingDetail>> {
    Ok(Json(load_visible(&mut ctx, id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PayInput {
    pub ids: Vec<Uuid>,
    pub account_id: Uuid,
    #[schema(value_type = Option<String>)]
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    pub paid_on: Option<Date>,
}

#[utoipa::path(post, path = "/api/commissions/closings/pay", tag = "commissions", request_body = PayInput,
    responses((status = 200, body = [Closing])))]
pub async fn pay(mut ctx: Ctx, Json(i): Json<PayInput>) -> ApiResult<Json<Vec<Closing>>> {
    ctx.require(Module::Commissions, Action::Special)?;
    if i.ids.is_empty() {
        return Err(ApiError::invalid("ids", "Escolha os fechamentos a pagar."));
    }
    let today = today(&mut ctx.tx).await?;
    let paid_on = i.paid_on.unwrap_or(today);
    let frules = finance::rules(&mut ctx.tx).await?;
    frules
        .check_date(today, paid_on, ctx.can(Module::Finance, Action::Special))
        .map_err(super::finance::fin_error)?;
    let account = finance::accounts(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|a| a.id == i.account_id && a.active)
        .ok_or_else(|| ApiError::invalid("account_id", "Conta não encontrada."))?;
    let session = super::finance::cash_link(&mut ctx, Some(account.id), true, &frules).await?;
    let by = Some(ctx.user.id.into_uuid());
    if !mayas_db::repo::payouts::live_closings(&mut ctx.tx, &i.ids)
        .await?
        .is_empty()
    {
        return Err(ApiError::rule(
            "Um dos fechamentos tem um Pix em andamento. Aguarde o banco confirmar.",
        ));
    }
    let mut out = Vec::new();
    for id in &i.ids {
        let c = repo::closing(&mut ctx.tx, *id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if c.status != "closed" {
            return Err(ApiError::rule(format!(
                "O fechamento nº {} de {} {}.",
                c.number,
                c.professional_name,
                if c.status == "paid" {
                    "já foi pago"
                } else {
                    "está cancelado"
                }
            )));
        }
        settle(&mut ctx.tx, &c, account.id, paid_on, session, by, "").await?;
        let paid = repo::closing(&mut ctx.tx, *id)
            .await?
            .ok_or(ApiError::NotFound)?;
        ctx.audit("commissions.paid", "commission_closing", Some(*id), NONE, Some(&serde_json::json!({
            "number": paid.number, "professional": paid.professional_name, "total_cents": paid.total_cents,
            "account": account.name, "paid_on": paid_on
        })))
        .await?;
        out.push(paid);
    }
    ctx.commit().await?;
    Ok(Json(out))
}

/// Baixa um fechamento: lança a saída em Comissões na conta e marca como pago.
/// A trava contra pagamento duplicado é o `mark_paid` só valer para `closed`.
pub(crate) async fn settle(
    tx: &mut TenantTx,
    c: &repo::Closing,
    account_id: Uuid,
    paid_on: Date,
    session: Option<Uuid>,
    by: Option<Uuid>,
    document: &str,
) -> ApiResult<Option<Uuid>> {
    let id = &c.id;
    let category = finance::category_by_key(tx, "commissions").await?;
    let txn = if c.total_cents > 0 {
        let tid = Uuid::now_v7();
        let unit = professionals::get(tx, c.professional_id.into())
            .await?
            .map(|p| p.unit_id.into_uuid())
            .ok_or(ApiError::NotFound)?;
        finance::insert_transaction(
            tx,
            &NewTransaction {
                id: tid,
                unit_id: unit,
                direction: "out",
                description: &format!(
                    "Comissões nº {} · {} · {} a {}",
                    c.number,
                    c.professional_name,
                    br_date(c.period_from),
                    br_date(c.period_to)
                ),
                category_id: category,
                account_id: Some(account_id),
                method_id: None,
                gross_cents: c.total_cents,
                fee_cents: 0,
                due_on: paid_on,
                competence_on: c.period_to,
                settled_on: Some(paid_on),
                order_id: None,
                payment_id: None,
                installment: 1,
                installments: 1,
                client_id: None,
                professional_id: Some(c.professional_id),
                created_by: by,
                kind: "entry",
                counterparty: &c.professional_name,
                notes: "",
                document,
                recurrence_id: None,
                transfer_id: None,
                cash_session_id: session,
            },
        )
        .await?;
        Some(tid)
    } else {
        None
    };
    // Trava: só paga se ainda estiver fechado neste instante.
    if !repo::mark_paid(tx, *id, paid_on, Some(account_id), txn, by).await? {
        return Err(ApiError::rule(format!(
            "O fechamento nº {} acabou de ser pago por outra pessoa.",
            c.number
        )));
    }
    Ok(txn)
}

fn br_date(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReasonInput {
    pub reason: String,
}

fn reason(r: &str) -> ApiResult<&str> {
    let r = r.trim();
    if r.is_empty() || r.chars().count() > 200 {
        return Err(ApiError::invalid(
            "reason",
            "Diga o motivo (até 200 caracteres).",
        ));
    }
    Ok(r)
}

#[utoipa::path(post, path = "/api/commissions/closings/{id}/unpay", tag = "commissions", request_body = ReasonInput,
    responses((status = 200, body = ClosingDetail)))]
pub async fn unpay(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReasonInput>,
) -> ApiResult<Json<ClosingDetail>> {
    ctx.require(Module::Commissions, Action::Special)?;
    let why = reason(&i.reason)?.to_owned();
    let before = detail_tx(&mut ctx.tx, id).await?;
    if !mayas_db::repo::payouts::live_closings(&mut ctx.tx, &[id])
        .await?
        .is_empty()
    {
        return Err(ApiError::rule(
            "Pago por Pix: o dinheiro já saiu da conta. Para desfazer, combine a devolução com a profissional e lance no Financeiro.",
        ));
    }
    let Some(txn) = repo::unpay(&mut ctx.tx, id).await? else {
        return Err(ApiError::rule("Este fechamento não está pago."));
    };
    if let Some(t) = txn {
        finance::cancel_entry(&mut ctx.tx, t).await?;
    }
    ctx.audit("commissions.unpaid", "commission_closing", Some(id),
        Some(&serde_json::json!({"number": before.closing.number, "paid_on": before.closing.paid_on, "total_cents": before.closing.total_cents})),
        Some(&serde_json::json!({"reason": why})))
    .await?;
    let d = detail_tx(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/commissions/closings/{id}/cancel", tag = "commissions", request_body = ReasonInput,
    responses((status = 200, body = ClosingDetail)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReasonInput>,
) -> ApiResult<Json<ClosingDetail>> {
    ctx.require(Module::Commissions, Action::Special)?;
    let why = reason(&i.reason)?.to_owned();
    let before = detail_tx(&mut ctx.tx, id).await?;
    if before.closing.status == "paid" {
        return Err(ApiError::rule(
            "Fechamento pago: desfaça o pagamento antes de cancelar.",
        ));
    }
    if !repo::cancel(&mut ctx.tx, id, &why).await? {
        return Err(ApiError::rule("Este fechamento já está cancelado."));
    }
    ctx.audit("commissions.closing_cancelled", "commission_closing", Some(id),
        Some(&serde_json::json!({"number": before.closing.number, "total_cents": before.closing.total_cents})),
        Some(&serde_json::json!({"reason": why})))
    .await?;
    let d = detail_tx(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Recibo assinado (CO-06) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceiptLink {
    pub url: String,
    /// Mensagem entrou na fila do WhatsApp (há celular cadastrado).
    pub queued: bool,
}

#[utoipa::path(post, path = "/api/commissions/closings/{id}/receipt", tag = "commissions",
    responses((status = 200, body = ReceiptLink)))]
pub async fn send_receipt(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ReceiptLink>> {
    ctx.require(Module::Commissions, Action::Special)?;
    let d = detail_tx(&mut ctx.tx, id).await?;
    if d.closing.status == "cancelled" {
        return Err(ApiError::rule("Fechamento cancelado não tem recibo."));
    }
    let token = crate::auth::new_token()?;
    let expires = time::OffsetDateTime::now_utc() + Duration::days(90);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        "commission_receipt",
        id,
        expires,
    )
    .await?;
    let url = format!(
        "https://{}/comissao/{token}",
        ctx.state.config.public_domain
    );
    let queued = if let Some(phone) = d.closing.professional_phone.as_deref() {
        let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
        let first = d
            .closing
            .professional_name
            .split_whitespace()
            .next()
            .unwrap_or("");
        let body = format!(
            "Oi, {first}! Seu recibo de comissões nº {} do {salon} ({} a {}, {}) está pronto para conferir e assinar: {url}",
            d.closing.number,
            br_date(d.closing.period_from),
            br_date(d.closing.period_to),
            mayas_domain::catalog::brl(d.closing.total_cents)
        );
        agenda_repo::enqueue_message(
            &mut ctx.tx,
            "whatsapp",
            phone,
            None,
            "commission_receipt",
            &body,
            Some(("commission_closing", id)),
        )
        .await?;
        true
    } else {
        false
    };
    ctx.audit(
        "commissions.receipt_sent",
        "commission_closing",
        Some(id),
        NONE,
        Some(&serde_json::json!({"queued": queued})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(ReceiptLink { url, queued }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SignInput {
    /// Nome completo digitado.
    pub name: String,
    /// Traço da assinatura: atributo `d` de um `<path>` SVG.
    pub signature: String,
}

pub(crate) fn check_signature(i: &SignInput) -> ApiResult<(String, String)> {
    let name = i.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() < 3 || name.chars().count() > 120 {
        return Err(ApiError::invalid("name", "Digite seu nome completo."));
    }
    let sig = i.signature.trim();
    let ok = sig.len() >= 20
        && sig.len() <= 40_000
        && sig
            .chars()
            .all(|c| c.is_ascii_digit() || " .,-MLQZmlqz".contains(c));
    if !ok {
        return Err(ApiError::invalid(
            "signature",
            "Assine no quadro antes de confirmar.",
        ));
    }
    Ok((name, sig.to_owned()))
}

pub(crate) fn client_meta(h: &HeaderMap) -> (Option<String>, Option<String>) {
    let ip = h
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().chars().take(64).collect());
    let agent = h
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.chars().take(300).collect());
    (ip, agent)
}

async fn sign_tx(
    tx: &mut TenantTx,
    id: Uuid,
    i: &SignInput,
    h: &HeaderMap,
) -> ApiResult<ClosingDetail> {
    let (name, sig) = check_signature(i)?;
    let d = detail_tx(tx, id).await?;
    if d.closing.status == "cancelled" {
        return Err(ApiError::NotFound);
    }
    if d.closing.signed_at.is_some() {
        return Err(ApiError::rule("Este recibo já foi assinado."));
    }
    let (ip, agent) = client_meta(h);
    let ok = repo::sign(
        tx,
        id,
        &Signature {
            name: &name,
            ip: ip.as_deref(),
            agent: agent.as_deref(),
            svg: &sig,
            hash: &d.current_hash,
        },
    )
    .await?;
    if !ok {
        return Err(ApiError::rule("Este recibo já foi assinado."));
    }
    mayas_db::repo::audit::log(
        tx,
        None,
        "commissions.receipt_signed",
        "commission_closing",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name, "ip": ip, "hash": d.current_hash})),
    )
    .await?;
    detail_tx(tx, id).await
}

#[utoipa::path(post, path = "/api/commissions/closings/{id}/sign", tag = "commissions", request_body = SignInput,
    responses((status = 200, body = ClosingDetail)))]
pub async fn sign(
    mut ctx: Ctx,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(i): Json<SignInput>,
) -> ApiResult<Json<ClosingDetail>> {
    let d = load_visible(&mut ctx, id).await?;
    // Só a própria profissional assina.
    if ctx.professional_id.map(|p| p.into_uuid()) != Some(d.closing.professional_id) {
        return Err(ApiError::Forbidden);
    }
    let out = sign_tx(&mut ctx.tx, id, &i, &headers).await?;
    ctx.commit().await?;
    Ok(Json(out))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicLine {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub date: Date,
    pub kind: String,
    pub description: String,
    pub amount_cents: i64,
    #[schema(value_type = Object)]
    pub steps: serde_json::Value,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicClosing {
    pub salon: String,
    pub number: i32,
    pub professional_name: String,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub period_from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub period_to: Date,
    pub status: String,
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub advances_cents: i64,
    pub total_cents: i64,
    pub lines: Vec<PublicLine>,
    pub advances: Vec<AdvanceRow>,
    pub signed_at: Option<String>,
    pub signed_name: Option<String>,
    pub signature: Option<String>,
    pub content_hash: String,
}

fn public_view(salon: String, d: ClosingDetail) -> PublicClosing {
    let c = d.closing;
    PublicClosing {
        salon,
        number: c.number,
        professional_name: c.professional_name,
        period_from: c.period_from,
        period_to: c.period_to,
        status: c.status,
        commissions_cents: c.commissions_cents,
        bonus_cents: c.bonus_cents,
        deduction_cents: c.deduction_cents,
        advances_cents: c.advances_cents,
        total_cents: c.total_cents,
        lines: d
            .lines
            .into_iter()
            .map(|l| PublicLine {
                date: l.competence_on,
                description: match (l.kind.as_str(), l.order_number) {
                    ("bonus" | "deduction", _) => l.notes.clone(),
                    (_, Some(n)) => format!(
                        "Comanda nº {n} · {}",
                        l.detail
                            .0
                            .get("item")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Gorjeta")
                    ),
                    _ => String::new(),
                },
                kind: l.kind,
                amount_cents: l.amount_cents,
                steps: l.detail.0.get("steps").cloned().unwrap_or_default(),
            })
            .collect(),
        advances: d.advances,
        signed_at: c.signed_at.and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        }),
        signed_name: c.signed_name,
        signature: c.signature_svg,
        content_hash: c.content_hash.unwrap_or(d.current_hash),
    }
}

async fn public_tx(state: &AppState, token: &str) -> ApiResult<(TenantTx, Uuid)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, "commission_receipt")
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, id))
}

#[utoipa::path(get, path = "/api/public/commission-receipt/{token}", tag = "public",
    responses((status = 200, body = PublicClosing)))]
pub async fn public_receipt(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicClosing>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let d = detail_tx(&mut tx, id).await?;
    if d.closing.status == "cancelled" {
        return Err(ApiError::NotFound);
    }
    let salon = agenda_repo::salon_name(&mut tx).await?;
    Ok(Json(public_view(salon, d)))
}

#[utoipa::path(post, path = "/api/public/commission-receipt/{token}/sign", tag = "public", request_body = SignInput,
    responses((status = 200, body = PublicClosing)))]
pub async fn public_sign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(i): Json<SignInput>,
) -> ApiResult<Json<PublicClosing>> {
    let (mut tx, id) = public_tx(&state, &token).await?;
    let d = sign_tx(&mut tx, id, &i, &headers).await?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(public_view(salon, d)))
}
