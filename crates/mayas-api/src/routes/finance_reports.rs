//! Resultado gerencial (FN-09): DRE, ponto de equilíbrio e fluxo de caixa
//! realizado e projetado; exportação contábil (FN-10).

use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::fiscal as fiscal_repo;
use mayas_db::repo::reports::{self as repo, DreLine, FlowDay};
use mayas_domain::access::{Action, Module};
use mayas_domain::fiscal::{self as dom, Dre, DreGroup, DreInput};
use mayas_domain::report;
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RangeQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

async fn today(ctx: &mut Ctx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    Ok(agenda_repo::local_now(&mut ctx.tx, &tz).await?.0)
}

/// Visão do salão inteiro: Financeiro com "ver todos" (o contador tem).
fn require_view(ctx: &Ctx) -> ApiResult<()> {
    ctx.require(Module::Finance, Action::ViewAll)
}

fn check(from: Date, to: Date) -> ApiResult<()> {
    report::check_period(from, to).map_err(|(f, m)| ApiError::invalid(f, m))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DreReport {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub to: Date,
    #[schema(value_type = Object)]
    pub dre: Dre,
    #[schema(value_type = Object)]
    pub previous: Dre,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub previous_from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub previous_to: Date,
    pub card_fees_cents: i64,
    /// Comissões apuradas no período (custo).
    pub commissions_cents: i64,
    /// Custo dos produtos vendidos e dos insumos dos serviços.
    pub cogs_cents: i64,
    pub lines: Vec<DreLine>,
}

fn to_inputs(lines: &[DreLine], accrued: (i64, i64)) -> Vec<DreInput> {
    let mut v: Vec<DreInput> = lines
        .iter()
        .map(|l| DreInput {
            group: DreGroup::parse(&l.dre_group).unwrap_or(DreGroup::None),
            fixed: l.fixed,
            cents: l.cents,
        })
        .collect();
    for cents in [accrued.0, accrued.1] {
        v.push(DreInput {
            group: DreGroup::Cost,
            fixed: false,
            cents,
        });
    }
    v
}

#[utoipa::path(get, path = "/api/finance/dre", tag = "finance", params(RangeQuery),
    responses((status = 200, body = DreReport)))]
pub async fn dre(mut ctx: Ctx, Query(q): Query<RangeQuery>) -> ApiResult<Json<DreReport>> {
    require_view(&ctx)?;
    let today = today(&mut ctx).await?;
    let from = q
        .from
        .unwrap_or_else(|| today.replace_day(1).unwrap_or(today));
    let to = q.to.unwrap_or(today);
    check(from, to)?;
    let (pf, pt) = report::previous(from, to);
    let lines = repo::dre_lines(&mut ctx.tx, from, to).await?;
    let fees = repo::card_fees(&mut ctx.tx, from, to).await?;
    let acc = repo::accrued_costs(&mut ctx.tx, from, to).await?;
    let plines = repo::dre_lines(&mut ctx.tx, pf, pt).await?;
    let pfees = repo::card_fees(&mut ctx.tx, pf, pt).await?;
    let pacc = repo::accrued_costs(&mut ctx.tx, pf, pt).await?;
    Ok(Json(DreReport {
        from,
        to,
        dre: dom::dre(&to_inputs(&lines, acc), fees),
        previous: dom::dre(&to_inputs(&plines, pacc), pfees),
        previous_from: pf,
        previous_to: pt,
        card_fees_cents: fees,
        commissions_cents: acc.0,
        cogs_cents: acc.1,
        lines,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FlowPoint {
    #[serde(flatten)]
    pub day: FlowDay,
    /// Saldo no fim do dia: realizado até hoje, projetado depois.
    pub balance_cents: i64,
    pub projected: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashFlow {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub from: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub to: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
    pub opening_cents: i64,
    /// Em aberto e vencido antes de hoje: entra na projeção de hoje.
    pub late_in_cents: i64,
    pub late_out_cents: i64,
    pub closing_cents: i64,
    /// Menor saldo projetado e o dia (alerta de caixa negativo).
    pub lowest_cents: i64,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub lowest_on: Date,
    pub days: Vec<FlowPoint>,
}

#[utoipa::path(get, path = "/api/finance/cash-flow", tag = "finance", params(RangeQuery),
    responses((status = 200, body = CashFlow)))]
pub async fn cash_flow(mut ctx: Ctx, Query(q): Query<RangeQuery>) -> ApiResult<Json<CashFlow>> {
    require_view(&ctx)?;
    let today = today(&mut ctx).await?;
    let from = q.from.unwrap_or(today - Duration::days(30));
    let to = q.to.unwrap_or(today + Duration::days(60));
    check(from, to)?;
    let (opening, _, _) = repo::balance_before(&mut ctx.tx, from).await?;
    let (_, late_in, late_out) = repo::balance_before(&mut ctx.tx, today.min(to).max(from)).await?;
    let raw = repo::cash_flow(&mut ctx.tx, from, to).await?;
    let mut bal = opening;
    let mut lowest = (i64::MAX, from);
    let mut days = Vec::with_capacity(raw.len());
    for d in raw {
        let projected = d.day > today;
        bal += d.in_cents - d.out_cents;
        if d.day >= today {
            bal += d.planned_in_cents - d.planned_out_cents;
            if d.day == today {
                bal += late_in - late_out;
            }
        }
        if d.day >= today && bal < lowest.0 {
            lowest = (bal, d.day);
        }
        days.push(FlowPoint {
            day: d,
            balance_cents: bal,
            projected,
        });
    }
    if lowest.0 == i64::MAX {
        lowest = (bal, to);
    }
    Ok(Json(CashFlow {
        from,
        to,
        today,
        opening_cents: opening,
        late_in_cents: late_in,
        late_out_cents: late_out,
        closing_cents: bal,
        lowest_cents: lowest.0,
        lowest_on: lowest.1,
        days,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LedgerExport {
    pub rows: Vec<fiscal_repo::LedgerRow>,
    /// Categorias e contas usadas sem código contábil.
    pub missing_codes: Vec<String>,
}

/// Lançamentos baixados no período com os códigos do plano de contas, para
/// o escritório de contabilidade. O arquivo (CSV) é montado na tela; a
/// exportação fica registrada na auditoria.
#[utoipa::path(get, path = "/api/finance/accounting-export", tag = "finance", params(RangeQuery),
    responses((status = 200, body = LedgerExport)))]
pub async fn accounting_export(
    mut ctx: Ctx,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Json<LedgerExport>> {
    require_view(&ctx)?;
    let today = today(&mut ctx).await?;
    let from = q
        .from
        .unwrap_or_else(|| today.replace_day(1).unwrap_or(today));
    let to = q.to.unwrap_or(today);
    check(from, to)?;
    let rows = fiscal_repo::ledger(&mut ctx.tx, from, to).await?;
    let mut missing: Vec<String> = Vec::new();
    for r in &rows {
        for (name, code) in [
            (&r.account_name, &r.account_code),
            (&r.category_name, &r.category_code),
        ] {
            if let Some(n) = name
                && code.as_deref().unwrap_or("").is_empty()
                && !missing.contains(n)
            {
                missing.push(n.clone());
            }
        }
    }
    ctx.audit(
        "finance.accounting_exported",
        "finance",
        None,
        NONE,
        Some(&serde_json::json!({"from": from.to_string(), "to": to.to_string(), "rows": rows.len()})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(LedgerExport {
        rows,
        missing_codes: missing,
    }))
}
