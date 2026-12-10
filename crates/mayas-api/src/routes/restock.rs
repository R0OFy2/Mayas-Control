//! Sugestão de compra (ES-07) e consumo fora do padrão por profissional
//! (ES-08).
//!
//! A sugestão olha o saldo de todas as unidades, o consumo médio do período
//! de histórico, o estoque mínimo e o que já está pedido (compras em
//! rascunho), e arredonda para embalagens inteiras. Com um clique vira
//! compras em rascunho, uma por fornecedor (o da última compra do produto).
//!
//! O consumo por profissional compara o gasto por serviço de cada uma com o
//! das colegas no mesmo produto; só quem cuida do estoque vê.

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::restock as repo;
use mayas_domain::access::{Action, Module};
use mayas_domain::restock::{self as dom, Settings, Status, Stock, Usage};
use mayas_domain::settings::NotificationEvent;
use mayas_domain::stock::qty_label;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use super::reports::{Period, PeriodQuery, period};
use super::stock::{ItemInput, PurchaseInput, insert_purchase};
use super::stock_ops::notify_users;
use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct SuggestionRow {
    pub product_id: Uuid,
    pub name: String,
    pub measure: String,
    pub content_milli: i64,
    pub balance_milli: i64,
    pub min_stock_milli: i64,
    pub incoming_milli: i64,
    /// Consumo médio por dia, na unidade de consumo.
    pub daily_milli: i64,
    pub days_left: Option<i64>,
    #[serde(with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub runs_out_on: Option<Date>,
    /// Embalagens sugeridas (1000 = 1).
    pub packages_milli: i64,
    /// Custo de uma embalagem e total estimado.
    pub cost_cents: i64,
    pub total_cents: i64,
    #[schema(value_type = String)]
    pub status: Status,
    pub supplier_id: Option<Uuid>,
    pub supplier_name: Option<String>,
    /// Texto curto de por que comprar.
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RestockView {
    pub rows: Vec<SuggestionRow>,
    #[schema(value_type = Object)]
    pub settings: Settings,
    pub total_cents: i64,
    pub can_order: bool,
    pub can_configure: bool,
}

fn reason(p: &repo::ProductStock, s: &dom::Suggestion) -> String {
    let m = &p.measure;
    match s.status {
        Status::Critical if p.balance_milli <= 0 => "Acabou.".into(),
        Status::Critical => format!("Abaixo do mínimo de {}.", qty_label(p.min_stock_milli, m)),
        Status::Soon => format!(
            "Acaba em {} dia{} no ritmo atual.",
            s.days_left.unwrap_or(0),
            if s.days_left == Some(1) { "" } else { "s" }
        ),
        Status::Ok if s.packages_milli > 0 => "Repor para o próximo período.".into(),
        Status::Ok => "Estoque suficiente.".into(),
    }
}

async fn rows(tx: &mut TenantTx, today: Date, cfg: &Settings) -> ApiResult<Vec<SuggestionRow>> {
    let since = today - Duration::days(i64::from(cfg.lookback_days));
    let mut out = Vec::new();
    for p in repo::products(tx, since).await? {
        if p.out_milli <= 0 && p.min_stock_milli <= 0 {
            continue;
        }
        let s = dom::suggest(
            &Stock {
                balance_milli: p.balance_milli,
                out_milli: p.out_milli,
                min_milli: p.min_stock_milli,
                incoming_milli: p.incoming_milli,
                content_milli: p.content_milli,
            },
            cfg,
        );
        out.push(SuggestionRow {
            product_id: p.id,
            reason: reason(&p, &s),
            name: p.name,
            measure: p.measure,
            content_milli: p.content_milli,
            balance_milli: p.balance_milli,
            min_stock_milli: p.min_stock_milli,
            incoming_milli: p.incoming_milli,
            daily_milli: s.daily_milli,
            days_left: s.days_left,
            runs_out_on: s.days_left.map(|d| today + Duration::days(d)),
            packages_milli: s.packages_milli,
            cost_cents: p.cost_cents,
            total_cents: p.cost_cents * s.packages_milli / 1000,
            status: s.status,
            supplier_id: p.supplier_id,
            supplier_name: p.supplier_name,
        });
    }
    let rank = |s: Status| match s {
        Status::Critical => 0,
        Status::Soon => 1,
        Status::Ok => 2,
    };
    out.sort_by(|a, b| {
        rank(a.status)
            .cmp(&rank(b.status))
            .then(
                a.days_left
                    .unwrap_or(i64::MAX)
                    .cmp(&b.days_left.unwrap_or(i64::MAX)),
            )
            .then(a.name.cmp(&b.name))
    });
    Ok(out)
}

#[utoipa::path(get, path = "/api/stock/restock", tag = "stock",
    responses((status = 200, body = RestockView)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<RestockView>> {
    ctx.require(Module::Stock, Action::Access)?;
    let cfg = repo::settings(&mut ctx.tx).await?;
    let today = super::stock_ops::today(&mut ctx.tx).await?;
    let rows = rows(&mut ctx.tx, today, &cfg).await?;
    let total_cents = rows.iter().map(|r| r.total_cents).sum();
    let can_order = ctx.can(Module::Stock, Action::Create);
    let can_configure = ctx.can(Module::Stock, Action::Edit);
    ctx.commit().await?;
    Ok(Json(RestockView {
        rows,
        settings: cfg,
        total_cents,
        can_order,
        can_configure,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderLine {
    pub product_id: Uuid,
    /// Embalagens (1000 = 1).
    pub packages_milli: i64,
    /// Fornecedor; vazio = o da última compra do produto.
    pub supplier_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderInput {
    pub items: Vec<OrderLine>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedPurchase {
    pub id: Uuid,
    pub number: i32,
    pub supplier_name: Option<String>,
    pub items: usize,
    pub total_cents: i64,
}

#[utoipa::path(post, path = "/api/stock/restock/order", tag = "stock", request_body = OrderInput,
    responses((status = 201, body = [CreatedPurchase]), (status = 400)))]
pub async fn order(
    mut ctx: Ctx,
    Json(i): Json<OrderInput>,
) -> ApiResult<(StatusCode, Json<Vec<CreatedPurchase>>)> {
    ctx.require(Module::Stock, Action::Create)?;
    if i.items.is_empty() {
        return Err(ApiError::invalid("items", "Escolha ao menos um produto."));
    }
    if i.items.len() > 300 {
        return Err(ApiError::invalid(
            "items",
            "No máximo 300 produtos por vez.",
        ));
    }
    let today = super::stock_ops::today(&mut ctx.tx).await?;
    let known: BTreeMap<Uuid, repo::ProductStock> = repo::products(&mut ctx.tx, today)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let mut groups: BTreeMap<Option<Uuid>, Vec<ItemInput>> = BTreeMap::new();
    for l in &i.items {
        let p = known
            .get(&l.product_id)
            .ok_or_else(|| ApiError::invalid("items", "Produto não encontrado ou inativo."))?;
        if l.packages_milli <= 0 || l.packages_milli % 1000 != 0 || l.packages_milli > 1_000_000 {
            return Err(ApiError::invalid(
                "items",
                format!("{}: use embalagens inteiras (1 a 1000).", p.name),
            ));
        }
        if groups
            .values()
            .flatten()
            .any(|x| x.product_id == l.product_id)
        {
            return Err(ApiError::invalid(
                "items",
                format!("{} aparece duas vezes.", p.name),
            ));
        }
        groups
            .entry(l.supplier_id.or(p.supplier_id))
            .or_default()
            .push(ItemInput {
                product_id: p.id,
                qty_milli: l.packages_milli,
                unit_cost_cents: p.cost_cents,
                lot: String::new(),
                expires_on: None,
            });
    }
    let mut out = Vec::new();
    for (supplier, items) in groups {
        let d = insert_purchase(
            &mut ctx,
            &PurchaseInput {
                unit_id: None,
                supplier_id: supplier,
                document: String::new(),
                issued_on: None,
                freight_cents: 0,
                other_cents: 0,
                discount_cents: 0,
                update_cost: true,
                notes: "Criada pela sugestão de compra.".into(),
                items,
                version: None,
            },
        )
        .await?;
        out.push(CreatedPurchase {
            id: d.purchase.id,
            number: d.purchase.number,
            supplier_name: d.purchase.supplier_name.clone(),
            items: d.items.len(),
            total_cents: d.purchase.total_cents,
        });
    }
    ctx.audit(
        "stock.restock_ordered",
        "purchase",
        None,
        NONE,
        Some(&serde_json::json!({
            "purchases": out.iter().map(|p| p.number).collect::<Vec<_>>(),
            "products": i.items.len(),
        })),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SettingsInput {
    pub lookback_days: u32,
    pub lead_days: u32,
    pub cover_days: u32,
    pub tolerance_bp: u32,
    pub min_services: u32,
}

#[utoipa::path(put, path = "/api/stock/restock/settings", tag = "stock", request_body = SettingsInput,
    responses((status = 200, body = Object), (status = 400)))]
pub async fn put_settings(mut ctx: Ctx, Json(i): Json<SettingsInput>) -> ApiResult<Json<Settings>> {
    ctx.require(Module::Stock, Action::Edit)?;
    let s = Settings {
        lookback_days: i.lookback_days,
        lead_days: i.lead_days,
        cover_days: i.cover_days,
        tolerance_bp: i.tolerance_bp,
        min_services: i.min_services,
    };
    s.validate().map_err(|(f, m)| ApiError::invalid(f, m))?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit(
        "stock.restock_settings",
        "tenant",
        None,
        Some(&before),
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

// ---- Consumo por profissional (ES-08) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct UsageView {
    pub professional_id: Uuid,
    pub professional_name: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub measure: String,
    pub qty_milli: i64,
    pub services: i64,
    /// Gasto por serviço dela e das colegas (sem ela).
    pub rate_milli: Option<i64>,
    pub team_rate_milli: Option<i64>,
    pub over_bp: Option<i64>,
    pub excess_milli: i64,
    pub excess_cost_cents: i64,
    pub flagged: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConsumptionView {
    pub period: Period,
    pub rows: Vec<UsageView>,
    pub flagged: usize,
    pub excess_cost_cents: i64,
    #[schema(value_type = Object)]
    pub settings: Settings,
}

struct Analysis {
    rows: Vec<UsageView>,
}

async fn analyse(
    tx: &mut TenantTx,
    tz: &str,
    from: Date,
    to: Date,
    cfg: &Settings,
) -> ApiResult<Analysis> {
    let usage = repo::usage(tx, tz, from, to).await?;
    let products: BTreeMap<Uuid, repo::ProductStock> = repo::products(tx, to)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let input: Vec<Usage> = usage
        .iter()
        .map(|u| Usage {
            professional_id: u.professional_id,
            product_id: u.product_id,
            qty_milli: u.qty_milli,
            services: u.services,
        })
        .collect();
    // Ruído: menos de 10% de uma embalagem a mais não vira alerta.
    let flagged = dom::outliers(&input, cfg, |p| {
        products.get(&p).map_or(1, |x| x.content_milli / 10)
    });
    let min = i64::from(cfg.min_services);
    let mut rows: Vec<UsageView> = usage
        .into_iter()
        .filter_map(|u| {
            let p = products.get(&u.product_id)?;
            let f = flagged
                .iter()
                .find(|o| o.professional_id == u.professional_id && o.product_id == u.product_id);
            let peers: Vec<&Usage> = input
                .iter()
                .filter(|o| {
                    o.product_id == u.product_id
                        && o.professional_id != u.professional_id
                        && o.services >= min
                })
                .collect();
            let ps: i64 = peers.iter().map(|o| o.services).sum();
            let team = (ps > 0).then(|| peers.iter().map(|o| o.qty_milli).sum::<i64>() / ps);
            let rate = (u.services > 0).then(|| u.qty_milli / u.services);
            let excess = f.map_or(0, |o| o.excess_milli);
            Some(UsageView {
                professional_id: u.professional_id,
                professional_name: u.professional_name,
                product_id: u.product_id,
                product_name: p.name.clone(),
                measure: p.measure.clone(),
                qty_milli: u.qty_milli,
                services: u.services,
                rate_milli: rate,
                team_rate_milli: team,
                over_bp: match (rate, team) {
                    (Some(r), Some(t)) if t > 0 && u.services >= min => Some((r - t) * 10_000 / t),
                    _ => None,
                },
                excess_milli: excess,
                excess_cost_cents: excess * p.cost_cents / p.content_milli.max(1),
                flagged: f.is_some(),
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.flagged
            .cmp(&a.flagged)
            .then(
                b.over_bp
                    .unwrap_or(i64::MIN)
                    .cmp(&a.over_bp.unwrap_or(i64::MIN)),
            )
            .then(a.product_name.cmp(&b.product_name))
            .then(a.professional_name.cmp(&b.professional_name))
    });
    Ok(Analysis { rows })
}

#[utoipa::path(get, path = "/api/stock/consumption", tag = "stock", params(PeriodQuery),
    responses((status = 200, body = ConsumptionView), (status = 403)))]
pub async fn consumption(
    mut ctx: Ctx,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<ConsumptionView>> {
    // Compara colegas: só quem cuida do estoque.
    ctx.require(Module::Stock, Action::Edit)?;
    let (tz, mut p) = period(&mut ctx, q.from, q.to).await?;
    p.to = p.to.min(p.today).max(p.from);
    let cfg = repo::settings(&mut ctx.tx).await?;
    let a = analyse(&mut ctx.tx, &tz, p.from, p.to, &cfg).await?;
    let flagged = a.rows.iter().filter(|r| r.flagged).count();
    let excess_cost_cents = a.rows.iter().map(|r| r.excess_cost_cents).sum();
    ctx.commit().await?;
    Ok(Json(ConsumptionView {
        period: p,
        rows: a.rows,
        flagged,
        excess_cost_cents,
        settings: cfg,
    }))
}

// ---- Avisos (rotina diária de estoque) ----

/// Produto que acaba antes de uma compra chegar e consumo fora do padrão nos
/// últimos 30 dias. Um aviso por produto (volta a avisar depois de
/// normalizar) e um por profissional/produto/mês.
pub(crate) async fn alerts(tx: &mut TenantTx, today: Date, keepers: &[Uuid]) -> ApiResult<usize> {
    let cfg = repo::settings(tx).await?;
    let mut sent = 0;
    for r in rows(tx, today, &cfg).await? {
        let key = format!("restock:{}", r.product_id);
        // Abaixo do mínimo já tem o aviso de estoque mínimo.
        let warn =
            r.status == Status::Soon || (r.status == Status::Critical && r.min_stock_milli == 0);
        if !warn || r.packages_milli == 0 {
            mayas_db::repo::stock_ops::release_alert(tx, &key).await?;
            continue;
        }
        if mayas_db::repo::stock_ops::claim_alert(tx, &key).await? {
            let title = match r.days_left {
                Some(0) | None => format!("{} está acabando", r.name),
                Some(d) => format!(
                    "{} acaba em {d} dia{}",
                    r.name,
                    if d == 1 { "" } else { "s" }
                ),
            };
            let body = format!(
                "Sugestão: {} embalage{}{}.",
                r.packages_milli / 1000,
                if r.packages_milli == 1000 { "m" } else { "ns" },
                r.supplier_name
                    .as_deref()
                    .map(|s| format!(" de {s}"))
                    .unwrap_or_default()
            );
            notify_users(
                tx,
                keepers,
                NotificationEvent::LowStock,
                &title,
                &body,
                "/estoque?visao=sugestao",
            )
            .await?;
            sent += 1;
        }
    }
    let tz = mayas_db::repo::agenda::timezone(tx).await?;
    let from = today - Duration::days(29);
    let a = analyse(tx, &tz, from, today, &cfg).await?;
    for r in a.rows.iter().filter(|r| r.flagged) {
        let key = format!(
            "usage:{}:{}:{}-{:02}",
            r.professional_id,
            r.product_id,
            today.year(),
            u8::from(today.month())
        );
        if !mayas_db::repo::stock_ops::claim_alert(tx, &key).await? {
            continue;
        }
        let title = format!(
            "{} gastou {}% a mais de {}",
            r.professional_name,
            r.over_bp.unwrap_or(0) / 100,
            r.product_name
        );
        let body = format!(
            "{} por serviço contra {} das colegas nos últimos 30 dias ({} a mais).",
            qty_label(r.rate_milli.unwrap_or(0), &r.measure),
            qty_label(r.team_rate_milli.unwrap_or(0), &r.measure),
            qty_label(r.excess_milli, &r.measure)
        );
        notify_users(
            tx,
            keepers,
            NotificationEvent::LowStock,
            &title,
            &body,
            "/estoque?visao=consumo",
        )
        .await?;
        sent += 1;
    }
    Ok(sent)
}
