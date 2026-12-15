//! Comandas (CM-01 a CM-05, CM-07, CM-08) e "virar comanda" da agenda (AG-08).
//!
//! Faturar grava, numa única transação de banco, os pagamentos, as
//! transações financeiras (com taxa e parcelas), o uso de crédito e
//! cashback, o débito do cliente, as comissões de cada item, auxiliar e
//! gorjeta, e a baixa de estoque dos produtos vendidos e consumidos.

use std::collections::HashMap;

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::cashback as cashback_repo;
use mayas_db::repo::finance::{self, NewTransaction, PaymentMethod, Transaction};
use mayas_db::repo::memberships as mem_repo;
use mayas_db::repo::orders::{
    self as repo, BillSnapshot, CommissionEntry, ItemFields, NewCommission, Order, OrderFilter,
    OrderItem, OrderPayment, Tip,
};
use mayas_db::repo::packages::{self as pkg_repo, NewMove, NewPackage};
use mayas_db::repo::promotions::{self as promo_repo, Promotion};
use mayas_db::repo::stock::{self, Extra, NewMovement};
use mayas_db::repo::{cash, catalog, clients, commissions, pix, professionals};
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::cashback as cbdom;
use mayas_domain::catalog::Commission;
use mayas_domain::commission as cdom;
use mayas_domain::package as pdom;
use mayas_domain::promo::{self as mdom, Discount, Promo};
use mayas_domain::sales::{self as dom, Line, Payment, Totals};
use serde::{Deserialize, Serialize};
use time::Duration;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

/// Profissional a que a pessoa está restrita ("somente os seus").
fn own_pro(ctx: &Ctx) -> Option<Uuid> {
    match ctx.scope(Module::Sales) {
        Scope::All => None,
        Scope::Own => Some(
            ctx.professional_id
                .map_or_else(Uuid::nil, |p| p.into_uuid()),
        ),
    }
}

pub(crate) async fn load_visible(ctx: &mut Ctx, id: Uuid) -> ApiResult<Order> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let own = own_pro(ctx);
    let me = Some(ctx.user.id.into_uuid());
    repo::list(
        &mut ctx.tx,
        &tz,
        &OrderFilter::default(),
        own,
        if own.is_some() { me } else { None },
        Some(id),
    )
    .await?
    .into_iter()
    .next()
    .filter(|o| ctx.unit_allowed(o.unit_id))
    .ok_or(ApiError::NotFound)
}

fn lines(items: &[OrderItem]) -> Vec<Line> {
    items
        .iter()
        .map(|i| Line {
            gross_cents: dom::line_gross(i.unit_price_cents, i.qty_milli),
            discount_cents: i.discount_cents,
            courtesy: i.courtesy,
        })
        .collect()
}

fn sale_error(e: dom::SaleError) -> ApiError {
    match e {
        dom::SaleError::ItemDiscount(_) => ApiError::invalid("discount_cents", e.to_string()),
        dom::SaleError::GeneralDiscount => ApiError::invalid("discount_cents", e.to_string()),
        dom::SaleError::Installments(_) => ApiError::invalid("installments", e.to_string()),
        dom::SaleError::Overpaid | dom::SaleError::Missing(_) | dom::SaleError::Negative => {
            ApiError::invalid("payments", e.to_string())
        }
    }
}

// ---- Promoções e cupons (MK-08) ----

pub(crate) fn promo_rules(p: &Promotion) -> Promo {
    Promo {
        active: p.active,
        discount: promo_discount(p),
        starts_on: p.starts_on,
        ends_on: p.ends_on,
        weekdays: p.weekdays,
        max_uses: p.max_uses,
        max_per_client: p.max_per_client,
        min_order_cents: p.min_order_cents,
    }
}

pub(crate) fn promo_discount(p: &Promotion) -> Discount {
    if p.discount_kind == "fixed" {
        Discount::Fixed {
            cents: p.discount_cents,
        }
    } else {
        Discount::Percent { bp: p.discount_bp }
    }
}

/// Cupom da comanda: valor ao vivo e a parte de cada item.
struct CouponCalc {
    promo: Promotion,
    cents: i64,
    shares: Vec<i64>,
}

async fn coupon_calc(
    ctx: &mut Ctx,
    order: &Order,
    items: &[OrderItem],
) -> ApiResult<Option<Result<CouponCalc, mdom::PromoError>>> {
    let Some(cid) = order.coupon_id else {
        return Ok(None);
    };
    let Some(promo) = promo_repo::get(&mut ctx.tx, cid).await? else {
        return Ok(Some(Err(mdom::PromoError::NotFound)));
    };
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let mut eligible = Vec::with_capacity(items.len());
    for it in items {
        let net = if it.courtesy {
            0
        } else {
            dom::line_gross(it.unit_price_cents, it.qty_milli) - it.discount_cents
        };
        let ok = it.kind != "package"
            && it.package_item_id.is_none()
            && promo_repo::covers(&mut ctx.tx, cid, it.service_id, it.product_id).await?;
        eligible.push((net, ok));
    }
    let (total, by_client) = promo_repo::usage(&mut ctx.tx, cid, order.client_id, order.id).await?;
    Ok(Some(
        mdom::coupon_value(
            &promo_rules(&promo),
            today,
            mdom::Usage { total, by_client },
            order.client_id.is_some(),
            &eligible,
        )
        .map(|(cents, shares)| CouponCalc {
            promo,
            cents,
            shares,
        }),
    ))
}

/// Promoção automática de maior desconto que vale hoje para o item.
async fn auto_promo(ctx: &mut Ctx, kind: &str, f: &mut ItemFieldsOwned) -> ApiResult<()> {
    if kind == "package" || f.package_item_id.is_some() || f.courtesy || f.discount_cents > 0 {
        return Ok(());
    }
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let gross = dom::line_gross(f.unit_price_cents, f.qty_milli);
    let best = promo_repo::auto_for(&mut ctx.tx, f.service_id, f.product_id)
        .await?
        .into_iter()
        .filter(|p| promo_rules(p).valid_on(today))
        .map(|p| (promo_discount(&p).on(gross), p.id))
        .max_by_key(|x| x.0);
    if let Some((d, id)) = best
        && d > 0
    {
        f.discount_cents = d;
        f.promotion_id = Some(id);
    }
    Ok(())
}

// ---- Leitura ----

#[derive(Debug, Serialize, ToSchema)]
pub struct Wallet {
    pub credit_cents: i64,
    pub cashback_cents: i64,
    pub debt_cents: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderDetail {
    #[serde(flatten)]
    pub order: Order,
    pub items: Vec<OrderItem>,
    pub tips: Vec<Tip>,
    pub payments: Vec<OrderPayment>,
    /// Totais ao vivo (comanda aberta) ou do faturamento.
    #[schema(value_type = Object)]
    pub totals: Option<Totals>,
    pub wallet: Option<Wallet>,
    pub transactions: Vec<Transaction>,
    pub commissions: Vec<CommissionEntry>,
    /// Agendamentos ligados a esta comanda.
    pub appointment_ids: Vec<Uuid>,
    /// Cupom aplicado que deixou de valer (motivo).
    pub coupon_error: Option<String>,
    /// Cashback por item (MK-10).
    pub cashback: CashbackInfo,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashbackInfo {
    pub enabled: bool,
    /// Quanto dá para usar nesta comanda pela regra do salão (sem contar o saldo).
    pub limit_cents: Option<i64>,
    /// Valor mínimo da comanda para usar.
    pub min_order_cents: i64,
    /// O que esta comanda gerou (faturada).
    pub earned_cents: i64,
}

async fn detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<OrderDetail> {
    let mut order = load_visible(ctx, id).await?;
    let items = repo::items(&mut ctx.tx, id).await?;
    let mut coupon_error = None;
    let mut shares = Vec::new();
    if order.status == "open" {
        match coupon_calc(ctx, &order, &items).await? {
            Some(Ok(c)) => {
                order.coupon_cents = c.cents;
                shares = c.shares;
            }
            Some(Err(e)) => {
                order.coupon_cents = 0;
                coupon_error = Some(e.to_string());
            }
            None => {}
        }
    } else if order.coupon_cents > 0 {
        // Faturada: reparte o cupom gravado pelos itens alcançados.
        let mut w = Vec::with_capacity(items.len());
        for it in &items {
            let ok = match order.coupon_id {
                Some(c) => {
                    it.kind != "package"
                        && it.package_item_id.is_none()
                        && promo_repo::covers(&mut ctx.tx, c, it.service_id, it.product_id).await?
                }
                None => false,
            };
            w.push(if ok && !it.courtesy {
                dom::line_gross(it.unit_price_cents, it.qty_milli) - it.discount_cents
            } else {
                0
            });
        }
        shares = dom::allocate(order.coupon_cents, &w);
    }
    let totals = dom::totals_with(&lines(&items), order.discount_cents, &shares).ok();
    let wallet = match order.client_id {
        Some(c) => {
            let b = clients::balances(&mut ctx.tx, c).await?;
            Some(Wallet {
                credit_cents: b.credit_cents,
                cashback_cents: b.cashback_cents,
                debt_cents: b.debt_cents,
            })
        }
        None => None,
    };
    let transactions =
        if ctx.can(Module::Finance, Action::Access) || ctx.can(Module::Cash, Action::Access) {
            finance::order_transactions(&mut ctx.tx, id).await?
        } else {
            Vec::new()
        };
    let mut commissions = if ctx.can(Module::Commissions, Action::Access) {
        repo::order_commissions(&mut ctx.tx, id).await?
    } else {
        Vec::new()
    };
    if ctx.scope(Module::Commissions) == Scope::Own {
        let me = ctx.professional_id.map(|p| p.into_uuid());
        commissions.retain(|c| Some(c.professional_id) == me);
    }
    let appointment_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM appointments WHERE order_id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    let cb = cashback_repo::settings(&mut ctx.tx).await?;
    let cashback = CashbackInfo {
        enabled: cb.enabled,
        limit_cents: (cb.enabled)
            .then(|| totals.as_ref().map(|t| cb.max_use(t.total_cents)))
            .flatten(),
        min_order_cents: cb.min_order_cents,
        earned_cents: cashback_repo::earned(&mut ctx.tx, id).await?,
    };
    Ok(OrderDetail {
        cashback,
        tips: repo::tips(&mut ctx.tx, id).await?,
        payments: repo::payments(&mut ctx.tx, id).await?,
        order,
        items,
        totals,
        wallet,
        transactions,
        commissions,
        appointment_ids,
        coupon_error,
    })
}

#[utoipa::path(get, path = "/api/orders", tag = "orders", params(OrderFilter), responses((status = 200, body = [Order])))]
pub async fn list(mut ctx: Ctx, Query(mut f): Query<OrderFilter>) -> ApiResult<Json<Vec<Order>>> {
    ctx.require(Module::Sales, Action::Access)?;
    f.unit_id = ctx.unit_filter(f.unit_id).await?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let own = own_pro(&ctx);
    let me = own.map(|_| ctx.user.id.into_uuid());
    Ok(Json(repo::list(&mut ctx.tx, &tz, &f, own, me, None).await?))
}

#[utoipa::path(get, path = "/api/orders/{id}", tag = "orders", responses((status = 200, body = OrderDetail), (status = 404)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Access)?;
    Ok(Json(detail(&mut ctx, id).await?))
}

// ---- Abrir e editar ----

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ItemInput {
    pub id: Option<Uuid>,
    /// `service`, `product` ou `package` (venda de pacote).
    pub kind: String,
    pub service_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    /// Modelo de pacote vendido (`kind = package`).
    #[serde(default)]
    pub package_template_id: Option<Uuid>,
    /// Sessão de pacote do cliente que paga este serviço (CM-02).
    #[serde(default)]
    pub package_item_id: Option<Uuid>,
    /// Assinatura do cliente que cobre este serviço (PC-04).
    #[serde(default)]
    pub membership_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub assistant_id: Option<Uuid>,
    /// Milésimos (1000 = 1 unidade). Padrão 1.
    pub qty_milli: Option<i64>,
    /// Ausente = preço do catálogo (com a personalização da profissional).
    pub unit_price_cents: Option<i64>,
    #[serde(default)]
    pub discount_cents: i64,
    /// Cortesia ou permuta: registra o valor, mas não cobra.
    #[serde(default)]
    pub courtesy: bool,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderInput {
    pub id: Option<Uuid>,
    pub client_id: Option<Uuid>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub items: Vec<ItemInput>,
}

async fn check_pro(ctx: &mut Ctx, id: Option<Uuid>, field: &'static str) -> ApiResult<()> {
    if let Some(p) = id {
        professionals::get(&mut ctx.tx, p.into())
            .await?
            .filter(|x| x.active)
            .ok_or_else(|| ApiError::invalid(field, "Profissional não encontrada."))?;
    }
    Ok(())
}

async fn check_client(ctx: &mut Ctx, client: Option<Uuid>) -> ApiResult<()> {
    if let Some(c) = client {
        let cl = clients::get(&mut ctx.tx, c)
            .await?
            .ok_or_else(|| ApiError::invalid("client_id", "Cliente não encontrado."))?;
        if cl.anonymized_at.is_some() {
            return Err(ApiError::invalid("client_id", "Cliente anonimizado."));
        }
    }
    Ok(())
}

/// Valida o item e completa com os dados do catálogo.
async fn item_fields(
    ctx: &mut Ctx,
    i: &ItemInput,
    appointment_item: Option<Uuid>,
    client: Option<Uuid>,
) -> ApiResult<(String, ItemFieldsOwned)> {
    let qty = i.qty_milli.unwrap_or(1000);
    if !(1..=1_000_000).contains(&qty) {
        return Err(ApiError::invalid("qty_milli", "Quantidade inválida."));
    }
    if i.discount_cents < 0 || i.unit_price_cents.is_some_and(|p| p < 0) {
        return Err(ApiError::invalid(
            "discount_cents",
            "Valores negativos não são aceitos.",
        ));
    }
    if let Some(own) = own_pro(ctx)
        && i.professional_id != Some(own)
        && i.assistant_id != Some(own)
    {
        return Err(ApiError::Forbidden);
    }
    check_pro(ctx, i.professional_id, "professional_id").await?;
    check_pro(ctx, i.assistant_id, "assistant_id").await?;
    // Sessão de pacote: serviço vem do pacote, sem cobrança.
    let mut use_pkg: Option<(Uuid, String)> = None;
    if let Some(pi) = i.package_item_id {
        if i.kind != "service" {
            return Err(ApiError::invalid(
                "package_item_id",
                "Sessão de pacote só vale para serviço.",
            ));
        }
        let item = pkg_repo::item(&mut ctx.tx, pi).await?.ok_or_else(|| {
            ApiError::invalid("package_item_id", "Sessão de pacote não encontrada.")
        })?;
        let p = pkg_repo::get(&mut ctx.tx, item.package_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if client != Some(p.client_id) {
            return Err(ApiError::invalid(
                "package_item_id",
                "O pacote é de outro cliente. Escolha o cliente da comanda primeiro.",
            ));
        }
        if i.service_id.is_some_and(|s| s != item.service_id) {
            return Err(ApiError::invalid(
                "package_item_id",
                "Esse pacote não cobre este serviço.",
            ));
        }
        let tz = agenda_repo::timezone(&mut ctx.tx).await?;
        let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
        let allow = ctx.can(Module::Packages, Action::Special);
        pdom::check_use(
            p.cancelled_at.is_some(),
            p.expires_on,
            today,
            item.sessions - item.used,
            i.qty_milli.unwrap_or(1000),
            allow,
        )
        .map_err(|e| ApiError::invalid("package_item_id", e.to_string()))?;
        use_pkg = Some((item.service_id, p.name));
    }
    // Sessão da assinatura do cliente (PC-04): sem cobrança na comanda.
    let mut use_mem: Option<MemUse> = None;
    if let Some(mid) = i.membership_id {
        if i.kind != "service" || i.package_item_id.is_some() {
            return Err(ApiError::invalid(
                "membership_id",
                "A assinatura cobre só serviços.",
            ));
        }
        let m = mem_repo::get(&mut ctx.tx, mid)
            .await?
            .ok_or_else(|| ApiError::invalid("membership_id", "Assinatura não encontrada."))?;
        if client != Some(m.client_id) {
            return Err(ApiError::invalid(
                "membership_id",
                "A assinatura é de outro cliente. Escolha o cliente da comanda primeiro.",
            ));
        }
        let sid = i
            .service_id
            .ok_or_else(|| ApiError::invalid("service_id", "Escolha o serviço."))?;
        if qty % 1000 != 0 {
            return Err(ApiError::invalid("qty_milli", "Use sessões inteiras."));
        }
        let n = i32::try_from(qty / 1000).unwrap_or(i32::MAX);
        let included = m
            .items
            .0
            .iter()
            .find(|x| x.service_id == sid)
            .map_or(0, |x| x.qty);
        let from = m.period_from.ok_or_else(|| {
            ApiError::invalid(
                "membership_id",
                "Assinatura aguardando o primeiro pagamento.",
            )
        })?;
        let used = mem_repo::used(&mut ctx.tx, mid, from)
            .await?
            .into_iter()
            .find(|x| x.0 == sid)
            .map_or(0, |x| i32::try_from(x.1).unwrap_or(i32::MAX));
        mayas_domain::membership::check_use(&m.status, included, used, n)
            .map_err(|e| ApiError::invalid("membership_id", e))?;
        use_mem = Some(MemUse {
            membership: mid,
            service: sid,
            period_from: from,
            qty: n,
            name: m.name,
        });
    }
    let mut template_id = None;
    let (kind, desc, price, service_id, product_id) = match i.kind.as_str() {
        "package" => {
            let tid = i
                .package_template_id
                .ok_or_else(|| ApiError::invalid("package_template_id", "Escolha o pacote."))?;
            let t = pkg_repo::template(&mut ctx.tx, tid)
                .await?
                .filter(|t| t.active)
                .ok_or_else(|| {
                    ApiError::invalid("package_template_id", "Pacote inativo ou inexistente.")
                })?;
            if i.qty_milli.unwrap_or(1000) != 1000 {
                return Err(ApiError::invalid("qty_milli", "Venda um pacote por linha."));
            }
            template_id = Some(tid);
            ("package", t.name, t.price_cents, None, None)
        }
        "service" => {
            let sid = use_pkg
                .as_ref()
                .map(|u| u.0)
                .or(i.service_id)
                .ok_or_else(|| ApiError::invalid("service_id", "Escolha o serviço."))?;
            let s = catalog::service(&mut ctx.tx, sid)
                .await?
                .ok_or_else(|| ApiError::invalid("service_id", "Serviço não encontrado."))?;
            let pros = catalog::service_pros(&mut ctx.tx, sid).await?;
            let custom = i
                .professional_id
                .and_then(|p| pros.iter().find(|x| x.professional_id == p));
            if custom.is_some_and(|c| !c.enabled) {
                return Err(ApiError::invalid(
                    "professional_id",
                    format!("Essa profissional não faz {}.", s.name),
                ));
            }
            let price = custom.and_then(|c| c.price_cents).unwrap_or(s.price_cents);
            ("service", s.name, price, Some(sid), None)
        }
        "product" => {
            let pid = i
                .product_id
                .ok_or_else(|| ApiError::invalid("product_id", "Escolha o produto."))?;
            let p = catalog::product(&mut ctx.tx, pid)
                .await?
                .filter(|p| p.active)
                .ok_or_else(|| ApiError::invalid("product_id", "Produto não encontrado."))?;
            if !p.sellable {
                return Err(ApiError::invalid(
                    "product_id",
                    "Produto de uso interno; não é vendido na comanda.",
                ));
            }
            ("product", p.name, p.sale_price_cents, None, Some(pid))
        }
        _ => return Err(ApiError::invalid("kind", "Tipo de item inválido.")),
    };
    let (unit_price, mut discount, courtesy) = if use_pkg.is_some() || use_mem.is_some() {
        (0, 0, false)
    } else {
        (
            i.unit_price_cents.unwrap_or(price),
            i.discount_cents,
            i.courtesy,
        )
    };
    // Desconto de assinante nos demais serviços e produtos (PC-04).
    let mut member_discount: Option<String> = None;
    if use_pkg.is_none()
        && use_mem.is_none()
        && discount == 0
        && !courtesy
        && let Some(c) = client
        && matches!(kind, "service" | "product")
    {
        let best = mem_repo::of_client(&mut ctx.tx, c)
            .await?
            .into_iter()
            .filter(|m| m.status == "active")
            .map(|m| {
                let bp = if kind == "service" {
                    m.service_discount_bp
                } else {
                    m.product_discount_bp
                };
                (bp, m.name)
            })
            .max_by_key(|x| x.0);
        if let Some((bp, name)) = best
            && bp > 0
        {
            discount = dom::line_gross(unit_price, qty) * i64::from(bp) / 10_000;
            member_discount = Some(name);
        }
    }
    if discount > dom::line_gross(unit_price, qty) {
        return Err(ApiError::invalid(
            "discount_cents",
            "O desconto é maior que o valor do item.",
        ));
    }
    let description = i
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map_or(desc, str::to_owned);
    let description = match &use_pkg {
        Some((_, name)) if !description.contains(name.as_str()) => {
            format!("{description} · {name}")
        }
        _ => description,
    };
    let description = match (&use_mem, &member_discount) {
        (Some(u), _) if !description.contains(u.name.as_str()) => {
            format!("{description} · Assinatura {}", u.name)
        }
        (None, Some(name)) if !description.contains("assinante") => {
            format!("{description} · desconto assinante {name}")
        }
        _ => description,
    };
    Ok((
        kind.to_owned(),
        ItemFieldsOwned {
            service_id,
            product_id,
            description,
            professional_id: i.professional_id,
            assistant_id: i.assistant_id,
            qty_milli: qty,
            unit_price_cents: unit_price,
            discount_cents: discount,
            courtesy,
            appointment_item_id: appointment_item,
            package_template_id: template_id,
            package_item_id: i.package_item_id,
            promotion_id: None,
            membership: use_mem,
        },
    ))
}

/// Uso de sessão da assinatura que a linha vai gravar.
struct MemUse {
    membership: Uuid,
    service: Uuid,
    period_from: time::Date,
    qty: i32,
    name: String,
}

/// Grava (ou apaga) o uso da assinatura ligado à linha.
async fn save_use(ctx: &mut Ctx, item: Uuid, f: &ItemFieldsOwned) -> ApiResult<()> {
    match &f.membership {
        Some(u) => {
            mem_repo::insert_use(
                &mut ctx.tx,
                u.membership,
                item,
                u.service,
                u.period_from,
                u.qty,
            )
            .await?;
        }
        None => mem_repo::delete_use(&mut ctx.tx, item).await?,
    }
    Ok(())
}

struct ItemFieldsOwned {
    service_id: Option<Uuid>,
    product_id: Option<Uuid>,
    description: String,
    professional_id: Option<Uuid>,
    assistant_id: Option<Uuid>,
    qty_milli: i64,
    unit_price_cents: i64,
    discount_cents: i64,
    courtesy: bool,
    appointment_item_id: Option<Uuid>,
    package_template_id: Option<Uuid>,
    package_item_id: Option<Uuid>,
    promotion_id: Option<Uuid>,
    membership: Option<MemUse>,
}

impl ItemFieldsOwned {
    fn as_fields<'a>(&'a self, kind: &'a str) -> ItemFields<'a> {
        ItemFields {
            kind,
            service_id: self.service_id,
            product_id: self.product_id,
            description: &self.description,
            professional_id: self.professional_id,
            assistant_id: self.assistant_id,
            qty_milli: self.qty_milli,
            unit_price_cents: self.unit_price_cents,
            discount_cents: self.discount_cents,
            courtesy: self.courtesy,
            appointment_item_id: self.appointment_item_id,
            package_template_id: self.package_template_id,
            package_item_id: self.package_item_id,
            promotion_id: self.promotion_id,
        }
    }
}

async fn open_order(ctx: &mut Ctx, id: Uuid, client: Option<Uuid>, notes: &str) -> ApiResult<i64> {
    let unit = ctx.unit().await?;
    let number = repo::next_number(&mut ctx.tx, unit, "order").await?;
    let by = Some(ctx.user.id.into_uuid());
    repo::create(&mut ctx.tx, id, unit, number, client, notes, by).await?;
    Ok(number)
}

#[utoipa::path(post, path = "/api/orders", tag = "orders", request_body = OrderInput,
    responses((status = 201, body = OrderDetail)))]
pub async fn create(
    mut ctx: Ctx,
    Json(i): Json<OrderInput>,
) -> ApiResult<(StatusCode, Json<OrderDetail>)> {
    ctx.require(Module::Sales, Action::Create)?;
    check_client(&mut ctx, i.client_id).await?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    let number = open_order(&mut ctx, id, i.client_id, i.notes.trim()).await?;
    for it in &i.items {
        let (kind, mut f) = item_fields(&mut ctx, it, None, i.client_id).await?;
        auto_promo(&mut ctx, &kind, &mut f).await?;
        let iid = it.id.unwrap_or_else(Uuid::now_v7);
        repo::insert_item(&mut ctx.tx, id, iid, &f.as_fields(&kind)).await?;
        save_use(&mut ctx, iid, &f).await?;
    }
    ctx.audit(
        "order.opened",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"number": number, "client_id": i.client_id})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Abre a comanda a partir do agendamento (AG-08): cliente e serviços vêm
/// juntos; o agendamento passa para "aguardando".
#[utoipa::path(post, path = "/api/orders/from-appointment/{id}", tag = "orders",
    responses((status = 201, body = OrderDetail), (status = 409)))]
pub async fn from_appointment(
    mut ctx: Ctx,
    Path(appt): Path<Uuid>,
) -> ApiResult<(StatusCode, Json<OrderDetail>)> {
    ctx.require(Module::Sales, Action::Create)?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let a = agenda_repo::appointment(&mut ctx.tx, appt)
        .await?
        .ok_or(ApiError::NotFound)?;
    if let Some(o) = a.order_id {
        let existing = repo::get(&mut ctx.tx, o).await?;
        if existing.is_some_and(|x| x.status != "cancelled") {
            return Err(ApiError::rule("Este agendamento já tem comanda."));
        }
    }
    if matches!(a.status.as_str(), "cancelled" | "no_show" | "billed") {
        return Err(ApiError::rule(
            "Agendamento cancelado, com falta ou faturado não abre comanda.",
        ));
    }
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let items =
        agenda_repo::items(&mut ctx.tx, &tz, today, today, None, None, None, Some(appt)).await?;
    if let Some(own) = own_pro(&ctx)
        && !items.iter().any(|i| i.professional_id == own)
    {
        return Err(ApiError::NotFound);
    }
    let id = Uuid::now_v7();
    let number = open_order(&mut ctx, id, a.client_id, "").await?;
    let mut pkg_avail = match a.client_id {
        Some(c) => pkg_repo::available(&mut ctx.tx, c, today).await?,
        None => Vec::new(),
    };
    // Sessões livres das assinaturas do cliente neste mês (PC-04).
    let mut mem_avail: Vec<(Uuid, Uuid, i32)> = Vec::new();
    if let Some(c) = a.client_id {
        for m in mem_repo::of_client(&mut ctx.tx, c).await? {
            let (true, Some(from)) = (m.status == "active", m.period_from) else {
                continue;
            };
            let used = mem_repo::used(&mut ctx.tx, m.id, from).await?;
            for x in &m.items.0 {
                let u = used
                    .iter()
                    .find(|u| u.0 == x.service_id)
                    .map_or(0, |u| i32::try_from(u.1).unwrap_or(i32::MAX));
                mem_avail.push((m.id, x.service_id, x.qty - u));
            }
        }
    }
    for it in &items {
        let pkg = pkg_avail
            .iter()
            .find(|x| x.service_id == it.service_id && !x.expired)
            .map(|x| x.package_item_id);
        let mem = if pkg.is_none() {
            mem_avail
                .iter_mut()
                .find(|x| x.1 == it.service_id && x.2 > 0)
                .map(|x| {
                    x.2 -= 1;
                    x.0
                })
        } else {
            None
        };
        let input = ItemInput {
            id: None,
            kind: "service".into(),
            service_id: Some(it.service_id),
            product_id: None,
            package_template_id: None,
            // Cliente com sessão do serviço no pacote ou na assinatura: já usa (CM-02).
            package_item_id: pkg,
            membership_id: mem,
            professional_id: Some(it.professional_id),
            assistant_id: None,
            qty_milli: Some(1000),
            unit_price_cents: Some(it.price_cents),
            discount_cents: 0,
            courtesy: false,
            description: None,
        };
        let (kind, mut f) = item_fields(&mut ctx, &input, Some(it.id), a.client_id).await?;
        auto_promo(&mut ctx, &kind, &mut f).await?;
        if let Some(pi) = f.package_item_id
            && let Some(x) = pkg_avail.iter_mut().find(|x| x.package_item_id == pi)
        {
            x.remaining -= 1;
            if x.remaining <= 0 {
                x.expired = true;
            }
        }
        let iid = Uuid::now_v7();
        repo::insert_item(&mut ctx.tx, id, iid, &f.as_fields(&kind)).await?;
        save_use(&mut ctx, iid, &f).await?;
    }
    sqlx::query("UPDATE appointments SET order_id = $2 WHERE id = $1")
        .bind(appt)
        .bind(id)
        .execute(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    if matches!(a.status.as_str(), "unconfirmed" | "confirmed") {
        agenda_repo::set_status(&mut ctx.tx, appt, "waiting", None).await?;
        ctx.audit(
            "appointment.status",
            "appointment",
            Some(appt),
            Some(&serde_json::json!({"status": a.status})),
            Some(&serde_json::json!({"status": "waiting", "reason": format!("Comanda nº {number} aberta")})),
        )
        .await?;
    }
    ctx.audit(
        "order.opened",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"number": number, "appointment_id": appt})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct HeaderInput {
    pub client_id: Option<Uuid>,
    #[serde(default)]
    pub notes: String,
    /// Desconto geral em centavos.
    #[serde(default)]
    pub discount_cents: i64,
    pub version: i64,
}

async fn require_open(ctx: &mut Ctx, id: Uuid) -> ApiResult<i64> {
    load_visible(ctx, id).await?;
    let (status, version) = repo::lock(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "open" {
        return Err(ApiError::rule(
            "Comanda faturada ou cancelada não pode ser alterada. Reabra com permissão.",
        ));
    }
    Ok(version)
}

#[utoipa::path(put, path = "/api/orders/{id}", tag = "orders", request_body = HeaderInput,
    responses((status = 200, body = OrderDetail), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<HeaderInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    check_client(&mut ctx, i.client_id).await?;
    if i.discount_cents < 0 {
        return Err(ApiError::invalid("discount_cents", "Desconto inválido."));
    }
    let items = repo::items(&mut ctx.tx, id).await?;
    let before = repo::get(&mut ctx.tx, id).await?;
    let shares = match &before {
        Some(b) => match coupon_calc(&mut ctx, b, &items).await? {
            Some(Ok(c)) => c.shares,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    dom::totals_with(&lines(&items), i.discount_cents, &shares).map_err(sale_error)?;
    if before.as_ref().is_some_and(|b| b.client_id != i.client_id)
        && items.iter().any(|x| x.package_item_id.is_some())
    {
        return Err(ApiError::invalid(
            "client_id",
            "A comanda usa sessão de pacote do cliente atual. Tire a sessão antes de trocar o cliente.",
        ));
    }
    repo::update_header(
        &mut ctx.tx,
        id,
        i.client_id,
        i.notes.trim(),
        i.discount_cents,
        i.version,
    )
    .await?;
    ctx.audit(
        "order.updated",
        "order",
        Some(id),
        before.map(|b| serde_json::json!({"client_id": b.client_id, "discount_cents": b.discount_cents})).as_ref(),
        Some(&serde_json::json!({"client_id": i.client_id, "discount_cents": i.discount_cents})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/orders/{id}/items", tag = "orders", request_body = ItemInput,
    responses((status = 201, body = OrderDetail)))]
pub async fn add_item(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ItemInput>,
) -> ApiResult<(StatusCode, Json<OrderDetail>)> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    let client = repo::get(&mut ctx.tx, id).await?.and_then(|o| o.client_id);
    let (kind, mut f) = item_fields(&mut ctx, &i, None, client).await?;
    auto_promo(&mut ctx, &kind, &mut f).await?;
    let item = i.id.unwrap_or_else(Uuid::now_v7);
    repo::insert_item(&mut ctx.tx, id, item, &f.as_fields(&kind)).await?;
    save_use(&mut ctx, item, &f).await?;
    repo::touch(&mut ctx.tx, id).await?;
    ctx.audit("order.item_added", "order", Some(id), NONE, Some(&serde_json::json!({
        "item": item, "description": f.description, "unit_price_cents": f.unit_price_cents, "qty_milli": f.qty_milli
    })))
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(put, path = "/api/orders/{id}/items/{item}", tag = "orders", request_body = ItemInput,
    responses((status = 200, body = OrderDetail)))]
pub async fn update_item(
    mut ctx: Ctx,
    Path((id, item)): Path<(Uuid, Uuid)>,
    Json(i): Json<ItemInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    let cur = repo::items(&mut ctx.tx, id)
        .await?
        .into_iter()
        .find(|x| x.id == item)
        .ok_or(ApiError::NotFound)?;
    if let Some(own) = own_pro(&ctx)
        && cur.professional_id != Some(own)
        && cur.assistant_id != Some(own)
    {
        return Err(ApiError::Forbidden);
    }
    let input = ItemInput {
        kind: cur.kind.clone(),
        service_id: cur.service_id,
        product_id: cur.product_id,
        package_template_id: cur.package_template_id,
        unit_price_cents: i.unit_price_cents.or(Some(cur.unit_price_cents)),
        membership_id: i.membership_id.or(cur.membership_id),
        ..i
    };
    let client = repo::get(&mut ctx.tx, id).await?.and_then(|o| o.client_id);
    // O uso atual da assinatura não conta contra o saldo ao reavaliar.
    mem_repo::delete_use(&mut ctx.tx, item).await?;
    let (kind, mut f) = item_fields(&mut ctx, &input, cur.appointment_item_id, client).await?;
    // Promoção continua se o desconto não foi mexido (recalcula na nova
    // quantidade ou preço); desconto editado à mão tira a promoção.
    if let Some(pid) = cur.promotion_id
        && input.discount_cents == cur.discount_cents
        && !f.courtesy
        && f.package_item_id.is_none()
        && let Some(p) = promo_repo::get(&mut ctx.tx, pid).await?
    {
        f.discount_cents = promo_discount(&p).on(dom::line_gross(f.unit_price_cents, f.qty_milli));
        f.promotion_id = Some(pid);
    }
    repo::update_item(&mut ctx.tx, item, &f.as_fields(&kind)).await?;
    save_use(&mut ctx, item, &f).await?;
    repo::touch(&mut ctx.tx, id).await?;
    ctx.audit(
        "order.item_updated",
        "order",
        Some(id),
        Some(&serde_json::json!({"item": item, "unit_price_cents": cur.unit_price_cents, "discount_cents": cur.discount_cents,
            "qty_milli": cur.qty_milli, "professional_id": cur.professional_id, "courtesy": cur.courtesy})),
        Some(&serde_json::json!({"item": item, "unit_price_cents": f.unit_price_cents, "discount_cents": f.discount_cents,
            "qty_milli": f.qty_milli, "professional_id": f.professional_id, "courtesy": f.courtesy})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/orders/{id}/items/{item}", tag = "orders", responses((status = 200, body = OrderDetail)))]
pub async fn delete_item(
    mut ctx: Ctx,
    Path((id, item)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    let cur = repo::items(&mut ctx.tx, id)
        .await?
        .into_iter()
        .find(|x| x.id == item)
        .ok_or(ApiError::NotFound)?;
    if let Some(own) = own_pro(&ctx)
        && cur.professional_id != Some(own)
    {
        return Err(ApiError::Forbidden);
    }
    repo::delete_item(&mut ctx.tx, id, item).await?;
    repo::touch(&mut ctx.tx, id).await?;
    ctx.audit(
        "order.item_removed",
        "order",
        Some(id),
        Some(&serde_json::json!({
            "item": item, "description": cur.description, "unit_price_cents": cur.unit_price_cents
        })),
        NONE,
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Cupom (MK-08, CM-02) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct CouponInput {
    pub code: String,
}

#[utoipa::path(post, path = "/api/orders/{id}/coupon", tag = "orders", request_body = CouponInput,
    responses((status = 200, body = OrderDetail), (status = 400)))]
pub async fn apply_coupon(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CouponInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    let code = mdom::normalize_code(&i.code);
    let cid = promo_repo::by_code(&mut ctx.tx, &code)
        .await?
        .ok_or_else(|| ApiError::invalid("code", mdom::PromoError::NotFound.to_string()))?;
    let mut order = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::items(&mut ctx.tx, id).await?;
    order.coupon_id = Some(cid);
    let calc = coupon_calc(&mut ctx, &order, &items)
        .await?
        .unwrap_or(Err(mdom::PromoError::NotFound))
        .map_err(|e| ApiError::invalid("code", e.to_string()))?;
    dom::totals_with(&lines(&items), order.discount_cents, &calc.shares).map_err(sale_error)?;
    promo_repo::set_coupon(&mut ctx.tx, id, Some(cid)).await?;
    ctx.audit(
        "order.coupon_applied",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"code": code, "discount_cents": calc.cents})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/orders/{id}/coupon", tag = "orders",
    responses((status = 200, body = OrderDetail)))]
pub async fn remove_coupon(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    require_open(&mut ctx, id).await?;
    let before = repo::get(&mut ctx.tx, id).await?;
    promo_repo::set_coupon(&mut ctx.tx, id, None).await?;
    ctx.audit(
        "order.coupon_removed",
        "order",
        Some(id),
        before
            .map(|b| serde_json::json!({"code": b.coupon_code}))
            .as_ref(),
        NONE,
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Faturar ----

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TipInput {
    pub professional_id: Uuid,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PaymentInput {
    /// `method` (forma de pagamento), `credit` ou `cashback` do cliente.
    pub kind: String,
    pub method_id: Option<Uuid>,
    pub amount_cents: i64,
    #[serde(default = "one")]
    pub installments: u8,
    /// Quem pagou, quando várias pessoas dividem a conta.
    pub payer_name: Option<String>,
    /// Cobrança Pix já paga (QR dinâmico) que quita esta parte.
    pub pix_charge_id: Option<Uuid>,
    /// Aprovação da maquininha (App Recepção): bandeira, NSU, autorização.
    pub card: Option<repo::CardData>,
}
const fn one() -> u8 {
    1
}

fn clean_card(c: &repo::CardData) -> ApiResult<repo::CardData> {
    let t = |v: &Option<String>, max: usize| -> ApiResult<Option<String>> {
        let v = v.as_deref().map(str::trim).filter(|s| !s.is_empty());
        match v {
            Some(s) if s.chars().count() > max => Err(ApiError::invalid(
                "payments",
                "Dados da maquininha inválidos.",
            )),
            Some(s) => Ok(Some(s.to_owned())),
            None => Ok(None),
        }
    };
    let last4 = t(&c.last4, 4)?;
    if last4
        .as_ref()
        .is_some_and(|l| l.len() != 4 || !l.chars().all(|x| x.is_ascii_digit()))
    {
        return Err(ApiError::invalid("payments", "Final do cartão: 4 números."));
    }
    Ok(repo::CardData {
        brand: t(&c.brand, 30)?,
        nsu: t(&c.nsu, 40)?,
        auth_code: t(&c.auth_code, 40)?,
        last4,
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BillInput {
    #[serde(default)]
    pub tips: Vec<TipInput>,
    pub payments: Vec<PaymentInput>,
    /// Deixa o que faltar como débito do cliente.
    #[serde(default)]
    pub leave_debt: bool,
    /// Envia o recibo por WhatsApp ao cliente.
    #[serde(default)]
    pub send_receipt: bool,
    pub version: Option<i64>,
}

#[utoipa::path(post, path = "/api/orders/{id}/bill", tag = "orders", request_body = BillInput,
    responses((status = 200, body = OrderDetail), (status = 400), (status = 409)))]
pub async fn bill(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<BillInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Edit)?;
    ctx.require(Module::Cash, Action::Create)?;
    bill_inner(&mut ctx, id, &i).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Fatura dentro da transação do chamador (comanda e PDV rápido).
async fn bill_inner(ctx: &mut Ctx, id: Uuid, i: &BillInput) -> ApiResult<()> {
    let version = require_open(ctx, id).await?;
    if i.version.is_some_and(|v| v != version) {
        return Err(ApiError::Conflict);
    }
    let order = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::items(&mut ctx.tx, id).await?;
    if items.is_empty() {
        return Err(ApiError::rule(
            "Adicione ao menos um item antes de faturar.",
        ));
    }
    if items
        .iter()
        .any(|x| x.kind == "service" && x.professional_id.is_none())
    {
        return Err(ApiError::invalid(
            "professional_id",
            "Todo serviço precisa de uma profissional.",
        ));
    }
    // Cupom (MK-08): confere de novo na hora de faturar.
    let coupon = match coupon_calc(ctx, &order, &items).await? {
        Some(Ok(c)) => Some(c),
        Some(Err(e)) => {
            return Err(ApiError::invalid(
                "coupon",
                format!("{e} Tire o cupom para faturar."),
            ));
        }
        None => None,
    };
    let coupon_cents = coupon.as_ref().map_or(0, |c| c.cents);
    let totals = dom::totals_with(
        &lines(&items),
        order.discount_cents,
        coupon.as_ref().map_or(&[][..], |c| &c.shares[..]),
    )
    .map_err(sale_error)?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let by = Some(ctx.user.id.into_uuid());
    let mut promo_full: HashMap<Uuid, bool> = HashMap::new();

    // Pacotes (PC-01/PC-02): venda exige cliente; sessões conferem saldo
    // com o pacote travado, somando as linhas da mesma comanda.
    if order.client_id.is_none() && items.iter().any(|x| x.kind == "package") {
        return Err(ApiError::invalid(
            "client_id",
            "Venda de pacote exige cliente na comanda.",
        ));
    }
    let mut pkg_use: HashMap<Uuid, i64> = HashMap::new();
    for it in items.iter().filter(|x| x.package_item_id.is_some()) {
        *pkg_use
            .entry(it.package_item_id.unwrap_or_default())
            .or_default() += it.qty_milli;
    }
    let allow_expired = ctx.can(Module::Packages, Action::Special);
    for (pi, qty) in &pkg_use {
        let item = pkg_repo::item(&mut ctx.tx, *pi)
            .await?
            .ok_or(ApiError::NotFound)?;
        pkg_repo::lock(&mut ctx.tx, item.package_id).await?;
        let item = pkg_repo::item(&mut ctx.tx, *pi)
            .await?
            .ok_or(ApiError::NotFound)?;
        let p = pkg_repo::get(&mut ctx.tx, item.package_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if order.client_id != Some(p.client_id) {
            return Err(ApiError::invalid(
                "package_item_id",
                "Há sessão de pacote de outro cliente nesta comanda.",
            ));
        }
        pdom::check_use(
            p.cancelled_at.is_some(),
            p.expires_on,
            today,
            item.sessions - item.used,
            *qty,
            allow_expired,
        )
        .map_err(|e| ApiError::invalid("package_item_id", format!("{}: {e}", item.service_name)))?;
    }

    // Gorjetas por profissional.
    let mut tips: Vec<(Uuid, i64)> = Vec::new();
    for t in &i.tips {
        if t.amount_cents <= 0 {
            return Err(ApiError::invalid(
                "tips",
                "Gorjeta precisa ser maior que zero.",
            ));
        }
        check_pro(ctx, Some(t.professional_id), "tips").await?;
        if tips.iter().any(|(p, _)| *p == t.professional_id) {
            return Err(ApiError::invalid(
                "tips",
                "Uma linha de gorjeta por profissional.",
            ));
        }
        tips.push((t.professional_id, t.amount_cents));
    }
    let tip_total: i64 = tips.iter().map(|t| t.1).sum();
    let due = totals.total_cents + tip_total;

    // Caixa do operador (FN-04/FN-06): os recebimentos entram nele.
    let rules = finance::rules(&mut ctx.tx).await?;
    let session = cash::open_of(&mut ctx.tx, ctx.user.id.into_uuid()).await?;
    if session.is_none() && rules.require_open_cash && i.payments.iter().any(|p| p.kind == "method")
    {
        return Err(ApiError::rule(
            mayas_domain::finance::FinanceError::CashClosed.to_string(),
        ));
    }

    // Formas de pagamento e carteira do cliente.
    let mut methods: HashMap<Uuid, PaymentMethod> = HashMap::new();
    let mut checks: Vec<Payment> = Vec::new();
    let (mut use_credit, mut use_cashback) = (0_i64, 0_i64);
    for p in &i.payments {
        match p.kind.as_str() {
            "method" => {
                let mid = p.method_id.ok_or_else(|| {
                    ApiError::invalid("payments", "Escolha a forma de pagamento.")
                })?;
                if let std::collections::hash_map::Entry::Vacant(slot) = methods.entry(mid) {
                    let m = finance::payment_method(&mut ctx.tx, mid)
                        .await?
                        .filter(|m| m.active)
                        .ok_or_else(|| {
                            ApiError::invalid(
                                "payments",
                                "Forma de pagamento inativa ou inexistente.",
                            )
                        })?;
                    slot.insert(m);
                }
                let m = &methods[&mid];
                let max = u8::try_from(m.max_installments).unwrap_or(1);
                if p.installments == 0 || p.installments > max {
                    return Err(ApiError::invalid(
                        "installments",
                        format!("{}: parcelas de 1 a {max}.", m.name),
                    ));
                }
                checks.push(Payment {
                    amount_cents: p.amount_cents,
                    cash: m.kind == "cash",
                });
            }
            "credit" => {
                use_credit += p.amount_cents;
                checks.push(Payment {
                    amount_cents: p.amount_cents,
                    cash: false,
                });
            }
            "cashback" => {
                use_cashback += p.amount_cents;
                checks.push(Payment {
                    amount_cents: p.amount_cents,
                    cash: false,
                });
            }
            _ => return Err(ApiError::invalid("payments", "Tipo de pagamento inválido.")),
        }
    }
    if (use_credit > 0 || use_cashback > 0 || i.leave_debt) && order.client_id.is_none() {
        return Err(ApiError::invalid(
            "payments",
            "Crédito, cashback e débito exigem cliente na comanda.",
        ));
    }
    if let Some(c) = order.client_id
        && (use_credit > 0 || use_cashback > 0)
    {
        clients::lock_wallet(&mut ctx.tx, c).await?;
        let b = clients::balances(&mut ctx.tx, c).await?;
        if use_credit > b.credit_cents {
            return Err(ApiError::invalid(
                "payments",
                format!(
                    "Crédito disponível: {}.",
                    mayas_domain::catalog::brl(b.credit_cents)
                ),
            ));
        }
        if use_cashback > b.cashback_cents {
            return Err(ApiError::invalid(
                "payments",
                format!(
                    "Cashback disponível: {}.",
                    mayas_domain::catalog::brl(b.cashback_cents)
                ),
            ));
        }
    }
    // Teto e mínimo de uso por comanda (MK-10).
    let cb = cashback_repo::settings(&mut ctx.tx).await?;
    if cb.enabled {
        cb.check_use(use_cashback, totals.total_cents)
            .map_err(|e| ApiError::invalid("payments", e.to_string()))?;
    }
    let settlement =
        dom::settle(due, &checks, i.leave_debt && order.client_id.is_some()).map_err(sale_error)?;

    // Pagamentos e transações.
    let sales_cat = finance::category_by_key(&mut ctx.tx, "sales").await?;
    let label = format!("Comanda nº {}", order.number);
    let mut change_left = settlement.change_cents;
    let mut order_fee_cents = 0_i64;
    let mut last_due = today;
    for p in &i.payments {
        let pid = Uuid::now_v7();
        match p.kind.as_str() {
            "method" => {
                let m = methods[&p.method_id.unwrap_or_default()].clone();
                // O troco sai do dinheiro: a transação registra o que ficou.
                let mut amount = p.amount_cents;
                if m.kind == "cash" && change_left > 0 {
                    let c = change_left.min(amount);
                    amount -= c;
                    change_left -= c;
                }
                if amount == 0 {
                    continue;
                }
                // Pix pago pelo QR: confere a cobrança e baixa na hora.
                let mut pix_paid = false;
                if let Some(cid) = p.pix_charge_id {
                    let c = pix::get(&mut ctx.tx, cid)
                        .await?
                        .ok_or(ApiError::NotFound)?;
                    if c.order_id != Some(id) || c.method_id != m.id || c.amount_cents != amount {
                        return Err(ApiError::invalid(
                            "payments",
                            "A cobrança Pix não confere com este pagamento.",
                        ));
                    }
                    if c.status != "paid" {
                        return Err(ApiError::rule("O Pix desta cobrança ainda não foi pago."));
                    }
                    pix::mark_used(&mut ctx.tx, cid).await?;
                    pix_paid = true;
                }
                let fee_bp = dom::fee_for(&m.fees.0, p.installments);
                let parts = dom::installments(
                    amount,
                    fee_bp,
                    p.installments,
                    u8::try_from(m.max_installments).unwrap_or(1),
                    m.settle_days,
                )
                .map_err(sale_error)?;
                let fee_total: i64 = parts.iter().map(|x| x.fee_cents).sum();
                order_fee_cents += fee_total;
                repo::insert_payment(
                    &mut ctx.tx,
                    pid,
                    id,
                    "method",
                    Some(m.id),
                    amount,
                    i32::from(p.installments),
                    fee_total,
                    p.payer_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty()),
                )
                .await?;
                if let Some(cid) = p.pix_charge_id {
                    pix::link_payment(&mut ctx.tx, pid, cid).await?;
                }
                if let Some(c) = &p.card {
                    if !matches!(m.kind.as_str(), "credit" | "debit") {
                        return Err(ApiError::invalid(
                            "payments",
                            "Dados de maquininha só em pagamento com cartão.",
                        ));
                    }
                    repo::set_card(&mut ctx.tx, pid, &clean_card(c)?).await?;
                }
                for part in &parts {
                    let due_on = today
                        .checked_add(Duration::days(i64::from(part.due_in_days)))
                        .unwrap_or(today);
                    last_due = last_due.max(due_on);
                    let settled =
                        ((part.due_in_days == 0 && m.auto_settle) || pix_paid).then_some(today);
                    finance::insert_transaction(
                        &mut ctx.tx,
                        &NewTransaction {
                            id: Uuid::now_v7(),
                            unit_id: order.unit_id,
                            direction: "in",
                            description: &if parts.len() > 1 {
                                format!("{label} · {} {}/{}", m.name, part.number, parts.len())
                            } else {
                                format!("{label} · {}", m.name)
                            },
                            category_id: sales_cat,
                            account_id: m.account_id,
                            method_id: Some(m.id),
                            gross_cents: part.gross_cents,
                            fee_cents: part.fee_cents,
                            due_on,
                            competence_on: today,
                            settled_on: settled,
                            order_id: Some(id),
                            payment_id: Some(pid),
                            installment: i32::from(part.number),
                            installments: i32::from(p.installments),
                            client_id: order.client_id,
                            professional_id: None,
                            created_by: by,
                            kind: "sale",
                            counterparty: "",
                            notes: "",
                            document: "",
                            recurrence_id: None,
                            transfer_id: None,
                            cash_session_id: session,
                        },
                    )
                    .await?;
                }
            }
            wallet @ ("credit" | "cashback") => {
                repo::insert_payment(
                    &mut ctx.tx,
                    pid,
                    id,
                    wallet,
                    None,
                    p.amount_cents,
                    1,
                    0,
                    None,
                )
                .await?;
                if let Some(c) = order.client_id {
                    clients::ledger_add(
                        &mut ctx.tx,
                        c,
                        wallet,
                        -p.amount_cents,
                        None,
                        &label,
                        Some(("order", id)),
                        by,
                    )
                    .await?;
                }
            }
            _ => {}
        }
    }
    if settlement.debt_cents > 0
        && let Some(c) = order.client_id
    {
        repo::insert_payment(
            &mut ctx.tx,
            Uuid::now_v7(),
            id,
            "debt",
            None,
            settlement.debt_cents,
            1,
            0,
            None,
        )
        .await?;
        clients::ledger_add(
            &mut ctx.tx,
            c,
            "debt",
            settlement.debt_cents,
            None,
            &label,
            Some(("order", id)),
            by,
        )
        .await?;
    }

    // Itens: fotografia, comissões (CO-02/CO-03) e estoque.
    let salon_rules = commissions::rules(&mut ctx.tx).await?;
    let mut rules_cache: HashMap<Uuid, cdom::Rules> = HashMap::new();
    let mut pro_cache: HashMap<Uuid, bool> = HashMap::new();
    let fee_shares = dom::allocate(
        order_fee_cents,
        &totals.lines.iter().map(|l| l.net_cents).collect::<Vec<_>>(),
    );
    for (ix, ((it, net), fee_share)) in items.iter().zip(&totals.lines).zip(fee_shares).enumerate()
    {
        let mut extra_cost = 0_i64;
        let mut products_cost = 0_i64;
        let mut cost = 0_i64;
        let mut rule = Commission::Percent { bp: 0 };
        let mut deduct = false;
        let mut svc_name = String::new();
        let mut session_value: Option<i64> = None;
        if let Some(tid) = it.package_template_id {
            let t = pkg_repo::template(&mut ctx.tx, tid)
                .await?
                .ok_or(ApiError::NotFound)?;
            sell_package(ctx, &order, it, net.net_cents, &t, today, by).await?;
            rule = Commission::Percent {
                bp: t.seller_commission_bp,
            };
        }
        if let Some(pi) = it.package_item_id {
            let item = pkg_repo::item(&mut ctx.tx, pi)
                .await?
                .ok_or(ApiError::NotFound)?;
            let n = i32::try_from(it.qty_milli / 1000).unwrap_or(1);
            let value = pdom::session_value(item.value_cents, item.sessions, item.used, n);
            pkg_repo::add_move(
                &mut ctx.tx,
                &NewMove {
                    package_id: item.package_id,
                    package_item_id: pi,
                    kind: "use",
                    sessions: -n,
                    value_cents: value,
                    order_id: Some(id),
                    order_item_id: Some(it.id),
                    professional_id: it.professional_id,
                    notes: &label,
                    created_by: by,
                },
            )
            .await?;
            session_value = Some(value);
        }
        if let Some(mid) = it.membership_id {
            let m = mem_repo::get(&mut ctx.tx, mid)
                .await?
                .ok_or(ApiError::NotFound)?;
            let sid = it.service_id.unwrap_or_default();
            let included = m
                .items
                .0
                .iter()
                .find(|x| x.service_id == sid)
                .map_or(0, |x| x.qty);
            let used = match m.period_from {
                Some(from) => mem_repo::used(&mut ctx.tx, mid, from)
                    .await?
                    .into_iter()
                    .find(|x| x.0 == sid)
                    .map_or(0, |x| i32::try_from(x.1).unwrap_or(i32::MAX)),
                None => i32::MAX,
            };
            // O uso já está gravado: confere que não passou do mês nem venceu.
            mayas_domain::membership::check_use(&m.status, included, used - 1, 1)
                .map_err(|e| ApiError::invalid("membership_id", format!("{label}: {e}")))?;
            let n = it.qty_milli / 1000;
            session_value =
                Some(mayas_domain::membership::session_value(m.price_cents, &m.items.0) * n);
        }
        if let Some(sid) = it.service_id {
            let s = catalog::service(&mut ctx.tx, sid)
                .await?
                .ok_or(ApiError::NotFound)?;
            svc_name.clone_from(&s.name);
            let pros = catalog::service_pros(&mut ctx.tx, sid).await?;
            let custom = it
                .professional_id
                .and_then(|p| pros.iter().find(|x| x.professional_id == p));
            let extra = custom
                .and_then(|c| c.additional_cost_cents)
                .unwrap_or(s.additional_cost_cents);
            let consumed = catalog::service_products(&mut ctx.tx, sid).await?;
            let consumed_cost: i64 = consumed.iter().map(|c| c.cost_cents).sum();
            extra_cost = mayas_domain::catalog::round_div(extra * it.qty_milli, 1000);
            products_cost = mayas_domain::catalog::round_div(consumed_cost * it.qty_milli, 1000);
            cost = extra_cost + products_cost;
            rule = match (
                custom.and_then(|c| c.commission_bp),
                s.commission_kind.as_str(),
            ) {
                (Some(bp), _) => Commission::Percent { bp },
                (None, "fixed") => Commission::Fixed {
                    cents: s.commission_cents,
                },
                _ => Commission::Percent {
                    bp: s.commission_bp,
                },
            };
            deduct = s.commission_deducts_cost;
            for c in consumed {
                let p = catalog::product(&mut ctx.tx, c.product_id).await?;
                let pname = p.as_ref().map_or_else(String::new, |p| p.name.clone());
                super::stock::take_out(
                    &mut ctx.tx,
                    &NewMovement {
                        unit_id: order.unit_id,
                        product_id: c.product_id,
                        qty_milli: -mayas_domain::catalog::round_div(
                            c.qty_milli * it.qty_milli,
                            1000,
                        ),
                        reason: "consumption",
                        unit_cost_cents: p.map_or(0, |p| p.cost_cents),
                        order_id: Some(id),
                        order_item_id: Some(it.id),
                        professional_id: it.professional_id,
                        notes: &format!("{label} · {}", s.name),
                        created_by: by,
                    },
                    &Extra::default(),
                    &pname,
                    false,
                )
                .await?;
            }
        }
        if let Some(pid) = it.product_id {
            let p = catalog::product(&mut ctx.tx, pid)
                .await?
                .ok_or(ApiError::NotFound)?;
            cost = mayas_domain::catalog::round_div(p.cost_cents * it.qty_milli, 1000);
            rule = Commission::Percent {
                bp: p.commission_bp,
            };
            super::stock::take_out(
                &mut ctx.tx,
                &NewMovement {
                    unit_id: order.unit_id,
                    product_id: pid,
                    qty_milli: -mayas_domain::catalog::round_div(
                        p.content_milli * it.qty_milli,
                        1000,
                    ),
                    reason: "sale",
                    unit_cost_cents: p.cost_cents,
                    order_id: Some(id),
                    order_item_id: Some(it.id),
                    professional_id: it.professional_id,
                    notes: &label,
                    created_by: by,
                },
                &Extra::default(),
                &p.name,
                false,
            )
            .await?;
        }
        repo::snapshot_item(
            &mut ctx.tx,
            it.id,
            net.general_discount_cents,
            net.net_cents,
            cost,
        )
        .await?;
        let rules = match it.professional_id {
            Some(p) => pro_rules(&mut ctx.tx, &mut rules_cache, salon_rules, p).await?,
            None => salon_rules,
        };
        let competence = match rules.basis {
            cdom::Basis::Billing => today,
            cdom::Basis::Receipt => last_due,
        };
        // Promoção ou cupom com "comissão sobre o preço cheio": o desconto
        // dele não reduz a base.
        let mut item_discount = net.discount_cents;
        if let Some(pid) = it.promotion_id {
            let full = match promo_full.get(&pid) {
                Some(v) => *v,
                None => {
                    let v = promo_repo::get(&mut ctx.tx, pid)
                        .await?
                        .is_some_and(|p| p.commission_full_price);
                    promo_full.insert(pid, v);
                    v
                }
            };
            if full {
                item_discount = 0;
            }
        }
        let mut general_discount = net.general_discount_cents;
        if let Some(c) = &coupon
            && c.promo.commission_full_price
        {
            // A parte do cupom no desconto geral rateado deste item.
            let share = c.shares.get(ix).copied().unwrap_or(0);
            general_discount = (general_discount - share).max(0);
        }
        // Sessão de pacote: a comissão sai sobre o valor da sessão no pacote.
        let facts = cdom::Item {
            gross_cents: session_value.unwrap_or(net.gross_cents),
            item_discount_cents: if session_value.is_some() {
                0
            } else {
                item_discount
            },
            general_discount_cents: if session_value.is_some() {
                0
            } else {
                general_discount
            },
            courtesy: it.courtesy,
            qty_milli: it.qty_milli,
            additional_cost_cents: extra_cost,
            products_cost_cents: products_cost,
            fee_share_cents: fee_share,
            service_deducts_cost: deduct,
        };
        let asst = match it.assistant_id {
            Some(a)
                if rules.assistant_bp > 0
                    && receives_commission(&mut ctx.tx, &mut pro_cache, a).await? =>
            {
                Some((a, cdom::assistant(net.net_cents, &rules)))
            }
            _ => None,
        };
        if let Some(pro) = it.professional_id
            && receives_commission(&mut ctx.tx, &mut pro_cache, pro).await?
        {
            let mut c = cdom::item(&facts, rule, &rules);
            if rules.assistant_from_professional
                && let Some((_, a)) = &asst
            {
                cdom::deduct_assistant(&mut c, a.amount_cents);
            }
            if c.amount_cents > 0 {
                repo::add_commission(
                    &mut ctx.tx,
                    &NewCommission {
                        professional_id: pro,
                        order_id: id,
                        order_item_id: Some(it.id),
                        kind: &it.kind,
                        base_cents: c.base_cents,
                        rate_bp: c.rate_bp,
                        amount_cents: c.amount_cents,
                        competence_on: competence,
                        detail: serde_json::json!({
                            "item": it.description, "service": svc_name, "rule": rule,
                            "steps": c.steps,
                        }),
                    },
                )
                .await?;
            }
        }
        if let Some((a, c)) = asst
            && c.amount_cents > 0
        {
            repo::add_commission(
                &mut ctx.tx,
                &NewCommission {
                    professional_id: a,
                    order_id: id,
                    order_item_id: Some(it.id),
                    kind: "assistant",
                    base_cents: c.base_cents,
                    rate_bp: c.rate_bp,
                    amount_cents: c.amount_cents,
                    competence_on: competence,
                    detail: serde_json::json!({"item": it.description, "steps": c.steps}),
                },
            )
            .await?;
        }
    }
    // Gorjeta vai inteira para a profissional, fora da base de comissão.
    repo::set_tips(&mut ctx.tx, id, &tips).await?;
    for (pro, amount) in &tips {
        repo::add_commission(
            &mut ctx.tx,
            &NewCommission {
                professional_id: *pro,
                order_id: id,
                order_item_id: None,
                kind: "tip",
                base_cents: *amount,
                rate_bp: 10_000,
                amount_cents: *amount,
                competence_on: today,
                detail: serde_json::json!({"tip": true, "steps": [{"label": "Gorjeta", "cents": amount}]}),
            },
        )
        .await?;
    }

    // Cashback por item (MK-10): gera sobre o que não foi pago com cashback.
    let mut cashback_earned = 0_i64;
    if cb.enabled
        && let Some(c) = order.client_id
    {
        let svc: Vec<Uuid> = items.iter().filter_map(|x| x.service_id).collect();
        let prd: Vec<Uuid> = items.iter().filter_map(|x| x.product_id).collect();
        let own = cashback_repo::rates(&mut ctx.tx, &svc, &prd).await?;
        let cb_lines: Vec<cbdom::Line> = items
            .iter()
            .zip(&totals.lines)
            .map(|(it, net)| {
                let eligible = !it.courtesy
                    && it.package_template_id.is_none()
                    && it.package_item_id.is_none();
                let rate_bp = match it.service_id.or(it.product_id) {
                    Some(k) if eligible => cb.rate_for(own.get(&k).copied().flatten()),
                    _ => 0,
                };
                cbdom::Line {
                    net_cents: net.net_cents,
                    rate_bp,
                }
            })
            .collect();
        let earned = cbdom::earn(&cb_lines, totals.total_cents, use_cashback);
        let per: Vec<(Uuid, i64)> = items
            .iter()
            .zip(&earned)
            .filter(|(_, e)| **e > 0)
            .map(|(it, e)| (it.id, *e))
            .collect();
        cashback_earned = cashback_repo::set_earned(&mut ctx.tx, id, &per).await?;
        if cashback_earned > 0 {
            let expires = today
                .checked_add(Duration::days(i64::from(cb.validity_days)))
                .unwrap_or(today);
            clients::ledger_add(
                &mut ctx.tx,
                c,
                "cashback",
                cashback_earned,
                Some(expires),
                &format!("Cashback da comanda nº {}", order.number),
                Some(("order", id)),
                by,
            )
            .await?;
        }
    }

    // Pontos de fidelidade e indicação (MK-11): sobre o que não foi pago com cashback.
    if let Some(c) = order.client_id {
        super::loyalty::on_billed(
            &mut ctx.tx,
            id,
            order.number,
            c,
            totals.total_cents - use_cashback,
            by,
        )
        .await?;
    }

    promo_repo::set_coupon_cents(&mut ctx.tx, id, coupon_cents).await?;
    repo::mark_billed(
        &mut ctx.tx,
        id,
        &BillSnapshot {
            subtotal_cents: totals.subtotal_cents,
            item_discount_cents: totals.item_discount_cents,
            courtesy_cents: totals.courtesy_cents,
            total_cents: totals.total_cents,
            tip_cents: tip_total,
            change_cents: settlement.change_cents,
            debt_cents: settlement.debt_cents,
        },
        by,
    )
    .await?;
    // Agendamentos ligados viram "faturado".
    let appts: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM appointments WHERE order_id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    for a in appts {
        agenda_repo::set_status(&mut ctx.tx, a, "billed", None).await?;
    }
    ctx.audit("order.billed", "order", Some(id), NONE, Some(&serde_json::json!({
        "number": order.number, "total_cents": totals.total_cents, "tip_cents": tip_total,
        "change_cents": settlement.change_cents, "debt_cents": settlement.debt_cents,
        "cashback_earned_cents": cashback_earned,
        "payments": i.payments.iter().map(|p| serde_json::json!({"kind": p.kind, "method_id": p.method_id, "amount_cents": p.amount_cents, "installments": p.installments})).collect::<Vec<_>>()
    })))
    .await?;
    mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "first_order").await?;
    if i.send_receipt {
        send_receipt_tx(ctx, id).await?;
    }
    super::fiscal::auto_issue(ctx, id).await?;
    Ok(())
}

// ---- PDV rápido (CM-06) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct QuickLine {
    pub product_id: Uuid,
    /// Unidades vendidas, em milésimos (1000 = 1). Padrão 1.
    pub qty_milli: Option<i64>,
    #[serde(default)]
    pub discount_cents: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct QuickSaleInput {
    /// Gerado pelo app: repetir o envio não vende duas vezes.
    pub id: Option<Uuid>,
    pub client_id: Option<Uuid>,
    /// Profissional que indicou a venda (comissão do produto).
    pub professional_id: Option<Uuid>,
    pub items: Vec<QuickLine>,
    pub payments: Vec<PaymentInput>,
    #[serde(default)]
    pub send_receipt: bool,
}

/// Venda de balcão: abre, lança e fatura numa só transação, sem passar
/// pela comanda completa. Se o pagamento falhar, nada fica gravado.
#[utoipa::path(post, path = "/api/orders/quick", tag = "orders", request_body = QuickSaleInput,
    responses((status = 201, body = OrderDetail), (status = 400), (status = 409)))]
pub async fn quick_sale(
    mut ctx: Ctx,
    Json(i): Json<QuickSaleInput>,
) -> ApiResult<(StatusCode, Json<OrderDetail>)> {
    ctx.require(Module::Sales, Action::Create)?;
    ctx.require(Module::Cash, Action::Create)?;
    if i.items.is_empty() {
        return Err(ApiError::invalid("items", "Passe ao menos um produto."));
    }
    if i.items.len() > 100 {
        return Err(ApiError::invalid("items", "Até 100 itens por venda."));
    }
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    if repo::get(&mut ctx.tx, id).await?.is_some() {
        return Err(ApiError::rule("Esta venda já foi registrada."));
    }
    check_client(&mut ctx, i.client_id).await?;
    let number = open_order(&mut ctx, id, i.client_id, "Venda rápida").await?;
    for l in &i.items {
        let it = ItemInput {
            id: None,
            kind: "product".into(),
            service_id: None,
            product_id: Some(l.product_id),
            package_template_id: None,
            package_item_id: None,
            membership_id: None,
            professional_id: i.professional_id,
            assistant_id: None,
            qty_milli: l.qty_milli,
            unit_price_cents: None,
            discount_cents: l.discount_cents,
            courtesy: false,
            description: None,
        };
        let (kind, mut f) = item_fields(&mut ctx, &it, None, i.client_id).await?;
        auto_promo(&mut ctx, &kind, &mut f).await?;
        repo::insert_item(&mut ctx.tx, id, Uuid::now_v7(), &f.as_fields(&kind)).await?;
    }
    ctx.audit(
        "order.opened",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"number": number, "client_id": i.client_id, "quick": true})),
    )
    .await?;
    bill_inner(
        &mut ctx,
        id,
        &BillInput {
            tips: Vec::new(),
            payments: i.payments,
            leave_debt: false,
            send_receipt: i.send_receipt,
            version: None,
        },
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Cria o pacote do cliente a partir do modelo vendido na comanda: o valor
/// pago (já com descontos) é repartido entre os serviços pelo preço de tabela.
async fn sell_package(
    ctx: &mut Ctx,
    order: &Order,
    it: &OrderItem,
    paid_cents: i64,
    t: &pkg_repo::Template,
    today: time::Date,
    by: Option<Uuid>,
) -> ApiResult<()> {
    let client = order.client_id.ok_or(ApiError::NotFound)?;
    let lines = pkg_repo::template_items(&mut ctx.tx, t.id).await?;
    if lines.is_empty() {
        return Err(ApiError::rule(format!(
            "O pacote {} não tem serviços.",
            t.name
        )));
    }
    let parts = pdom::split_price(
        paid_cents,
        &lines
            .iter()
            .map(|l| pdom::TemplateLine {
                list_price_cents: l.list_price_cents,
                sessions: l.sessions,
            })
            .collect::<Vec<_>>(),
    );
    let pid = Uuid::now_v7();
    pkg_repo::insert(
        &mut ctx.tx,
        &NewPackage {
            id: pid,
            client_id: client,
            template_id: Some(t.id),
            name: &t.name,
            price_cents: paid_cents,
            sold_on: today,
            expires_on: pdom::expires_on(today, t.validity_days),
            seller_id: it.professional_id,
            order_id: Some(order.id),
            order_item_id: Some(it.id),
            created_by: by,
        },
    )
    .await?;
    for (n, (l, value)) in lines.iter().zip(parts).enumerate() {
        let iid = Uuid::now_v7();
        pkg_repo::insert_item(
            &mut ctx.tx,
            pid,
            iid,
            l.service_id,
            l.sessions,
            value,
            i32::try_from(n).unwrap_or(0),
        )
        .await?;
        pkg_repo::add_move(
            &mut ctx.tx,
            &NewMove {
                package_id: pid,
                package_item_id: iid,
                kind: "sale",
                sessions: l.sessions,
                value_cents: value,
                order_id: Some(order.id),
                order_item_id: Some(it.id),
                professional_id: it.professional_id,
                notes: &format!("Comanda nº {}", order.number),
                created_by: by,
            },
        )
        .await?;
    }
    ctx.audit(
        "package.sold",
        "client_package",
        Some(pid),
        NONE,
        Some(
            &serde_json::json!({"client_id": client, "template": t.name, "price_cents": paid_cents,
            "order_id": order.id}),
        ),
    )
    .await?;
    Ok(())
}

async fn pro_rules(
    tx: &mut TenantTx,
    cache: &mut HashMap<Uuid, cdom::Rules>,
    salon: cdom::Rules,
    pro: Uuid,
) -> ApiResult<cdom::Rules> {
    if let Some(r) = cache.get(&pro) {
        return Ok(*r);
    }
    let r = commissions::overrides(tx, pro)
        .await?
        .map_or(salon, |o| salon.with(&o));
    cache.insert(pro, r);
    Ok(r)
}

async fn receives_commission(
    tx: &mut TenantTx,
    cache: &mut HashMap<Uuid, bool>,
    pro: Uuid,
) -> ApiResult<bool> {
    if let Some(v) = cache.get(&pro) {
        return Ok(*v);
    }
    let v = professionals::get(tx, pro.into())
        .await?
        .is_some_and(|p| p.receives_commission);
    cache.insert(pro, v);
    Ok(v)
}

// ---- Cancelar e reabrir (CM-07) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReasonInput {
    pub reason: String,
}

#[utoipa::path(post, path = "/api/orders/{id}/cancel", tag = "orders", request_body = ReasonInput,
    responses((status = 200, body = OrderDetail), (status = 409)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReasonInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Delete)?;
    require_open(&mut ctx, id).await?;
    let reason = i.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::invalid(
            "reason",
            "Informe o motivo do cancelamento.",
        ));
    }
    repo::cancel(&mut ctx.tx, id, reason).await?;
    // O agendamento volta a poder abrir outra comanda.
    sqlx::query("UPDATE appointments SET order_id = NULL WHERE order_id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    ctx.audit(
        "order.cancelled",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"reason": reason})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Reabre uma comanda faturada (ação especial): estorna transações,
/// comissões ainda não fechadas, estoque e carteira do cliente.
#[utoipa::path(post, path = "/api/orders/{id}/reopen", tag = "orders", request_body = ReasonInput,
    responses((status = 200, body = OrderDetail), (status = 409)))]
pub async fn reopen(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReasonInput>,
) -> ApiResult<Json<OrderDetail>> {
    ctx.require(Module::Sales, Action::Special)?;
    load_visible(&mut ctx, id).await?;
    let (status, _) = repo::lock(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "billed" {
        return Err(ApiError::rule("Só comanda faturada pode ser reaberta."));
    }
    let notes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM fiscal_documents WHERE order_id = $1 AND status IN ('processing', 'authorized')",
    )
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    if notes > 0 {
        return Err(ApiError::rule(
            "Esta comanda tem nota fiscal emitida. Cancele a nota antes de reabrir.",
        ));
    }
    let reason = i.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::invalid(
            "reason",
            "Informe o motivo da reabertura.",
        ));
    }
    let order = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if repo::reverse_commissions(&mut ctx.tx, id).await? > 0 {
        return Err(ApiError::rule(
            "Há comissão desta comanda já fechada ou paga. Estorne no fechamento de comissões antes.",
        ));
    }
    let by = Some(ctx.user.id.into_uuid());
    let label = format!("Estorno da comanda nº {}", order.number);
    finance::cancel_order_transactions(&mut ctx.tx, id).await?;
    pix::release_order(&mut ctx.tx, id).await?;
    for m in stock::order_movements(&mut ctx.tx, id).await? {
        stock::add_with(
            &mut ctx.tx,
            &NewMovement {
                unit_id: m.unit_id,
                product_id: m.product_id,
                qty_milli: -m.qty_milli,
                reason: "reversal",
                unit_cost_cents: m.unit_cost_cents,
                order_id: Some(id),
                order_item_id: m.order_item_id,
                professional_id: None,
                notes: &label,
                created_by: by,
            },
            &Extra {
                lot: &m.lot,
                expires_on: m.expires_on,
                ..Extra::default()
            },
        )
        .await?;
    }
    // Pacotes: devolve as sessões usadas e cancela os vendidos aqui, desde
    // que nenhuma sessão deles tenha sido usada em outra comanda.
    for pid in pkg_repo::sold_in_order(&mut ctx.tx, id).await? {
        pkg_repo::lock(&mut ctx.tx, pid).await?;
        let used_elsewhere: i64 = sqlx::query_scalar(
            "SELECT coalesce(-sum(sessions), 0)::bigint FROM package_movements
             WHERE package_id = $1 AND kind IN ('use', 'reversal') AND order_id IS DISTINCT FROM $2",
        )
        .bind(pid)
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
        if used_elsewhere > 0 {
            return Err(ApiError::rule(
                "Um pacote vendido nesta comanda já teve sessão usada em outra comanda. Estorne essas sessões antes.",
            ));
        }
    }
    for (pkg, pi, sessions, value, item) in pkg_repo::order_uses(&mut ctx.tx, id).await? {
        pkg_repo::lock(&mut ctx.tx, pkg).await?;
        pkg_repo::add_move(
            &mut ctx.tx,
            &NewMove {
                package_id: pkg,
                package_item_id: pi,
                kind: "reversal",
                sessions: -sessions,
                value_cents: -value,
                order_id: Some(id),
                order_item_id: item,
                professional_id: None,
                notes: &label,
                created_by: by,
            },
        )
        .await?;
    }
    for pid in pkg_repo::sold_in_order(&mut ctx.tx, id).await? {
        pkg_repo::cancel(&mut ctx.tx, pid, &label, 0).await?;
    }
    if let Some(c) = order.client_id {
        for p in repo::payments(&mut ctx.tx, id)
            .await?
            .into_iter()
            .filter(|p| p.voided_at.is_none())
        {
            match p.kind.as_str() {
                "credit" | "cashback" => {
                    // Cashback devolvido volta com validade, não vira crédito eterno.
                    let expires = if p.kind == "cashback" {
                        cashback_repo::refund_expiry(&mut ctx.tx, c).await?
                    } else {
                        None
                    };
                    clients::ledger_add(
                        &mut ctx.tx,
                        c,
                        &p.kind,
                        p.amount_cents,
                        expires,
                        &label,
                        Some(("order", id)),
                        by,
                    )
                    .await?;
                }
                "debt" => {
                    clients::ledger_add(
                        &mut ctx.tx,
                        c,
                        "debt",
                        -p.amount_cents,
                        None,
                        &label,
                        Some(("order", id)),
                        by,
                    )
                    .await?;
                }
                _ => {}
            }
        }
    }
    // Cashback que a comanda gerou sai da carteira.
    let earned = cashback_repo::earned(&mut ctx.tx, id).await?;
    if earned > 0
        && let Some(c) = order.client_id
    {
        clients::ledger_add(
            &mut ctx.tx,
            c,
            "cashback",
            -earned,
            None,
            &format!("Estorno do cashback da comanda nº {}", order.number),
            Some(("order", id)),
            by,
        )
        .await?;
    }
    cashback_repo::clear_earned(&mut ctx.tx, id).await?;
    super::loyalty::on_reopened(&mut ctx.tx, id, order.number, by).await?;
    repo::void_payments(&mut ctx.tx, id).await?;
    repo::set_tips(&mut ctx.tx, id, &[]).await?;
    repo::reopen(&mut ctx.tx, id).await?;
    let appts: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM appointments WHERE order_id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    for a in appts {
        agenda_repo::set_status(&mut ctx.tx, a, "waiting", None).await?;
    }
    ctx.audit(
        "order.reopened",
        "order",
        Some(id),
        Some(&serde_json::json!({"status": "billed", "total_cents": order.total_cents})),
        Some(&serde_json::json!({"status": "open", "reason": reason})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Recibo (CM-08) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceiptLink {
    pub url: String,
    /// Mensagem enfileirada para o WhatsApp do cliente.
    pub queued: bool,
}

pub(crate) async fn receipt_url(ctx: &mut Ctx, id: Uuid) -> ApiResult<String> {
    let token = crate::auth::new_token()?;
    let expires = time::OffsetDateTime::now_utc() + Duration::days(180);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        "receipt",
        id,
        expires,
    )
    .await?;
    Ok(format!(
        "https://{}/recibo/{token}",
        ctx.state.config.public_domain
    ))
}

async fn send_receipt_tx(ctx: &mut Ctx, id: Uuid) -> ApiResult<Option<String>> {
    let order = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let url = receipt_url(ctx, id).await?;
    let (Some(phone), Some(client)) = (order.client_phone.as_deref(), order.client_id) else {
        return Ok(Some(url));
    };
    let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
    let first = order
        .client_name
        .as_deref()
        .and_then(|n| n.split_whitespace().next())
        .unwrap_or("");
    let body = format!(
        "Oi, {first}! Obrigado pela visita ao {salon}. Seu recibo da comanda nº {} ({}): {url}\n\nConte como foi o atendimento, leva 10 segundos: {}",
        order.number,
        mayas_domain::catalog::brl(order.total_cents + order.tip_cents),
        url.replacen("/recibo/", "/avaliar/", 1)
    );
    agenda_repo::enqueue_message(
        &mut ctx.tx,
        "whatsapp",
        phone,
        Some(client),
        "receipt",
        &body,
        Some(("order", id)),
    )
    .await?;
    Ok(None)
}

#[utoipa::path(post, path = "/api/orders/{id}/receipt", tag = "orders", responses((status = 200, body = ReceiptLink)))]
pub async fn receipt(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ReceiptLink>> {
    ctx.require(Module::Sales, Action::Access)?;
    let o = load_visible(&mut ctx, id).await?;
    if o.status != "billed" {
        return Err(ApiError::rule("O recibo sai depois de faturar."));
    }
    let url = receipt_url(&mut ctx, id).await?;
    let queued = send_receipt_tx(&mut ctx, id).await?.is_none();
    ctx.audit(
        "order.receipt_sent",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"queued": queued})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(ReceiptLink { url, queued }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicReceiptItem {
    pub description: String,
    pub professional: Option<String>,
    pub qty_milli: i64,
    pub gross_cents: i64,
    pub net_cents: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicReceipt {
    pub salon: String,
    pub number: i64,
    pub client_first_name: Option<String>,
    pub billed_at: Option<String>,
    pub items: Vec<PublicReceiptItem>,
    pub subtotal_cents: i64,
    pub discount_cents: i64,
    pub total_cents: i64,
    pub tip_cents: i64,
    pub change_cents: i64,
    pub debt_cents: i64,
    /// Forma e valor de cada pagamento.
    pub payments: Vec<(String, i64)>,
}

#[utoipa::path(get, path = "/api/public/receipt/{token}", tag = "public", responses((status = 200, body = PublicReceipt), (status = 404)))]
pub async fn public_receipt(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicReceipt>> {
    let hash = hex::encode(crate::auth::token_hash(&token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, "receipt")
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let o = repo::get(&mut tx, id)
        .await?
        .filter(|o| o.status == "billed")
        .ok_or(ApiError::NotFound)?;
    let items = repo::items(&mut tx, id).await?;
    let pays = repo::payments(&mut tx, id).await?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    Ok(Json(PublicReceipt {
        salon,
        number: o.number,
        client_first_name: o
            .client_name
            .as_deref()
            .and_then(|n| n.split_whitespace().next())
            .map(str::to_owned),
        billed_at: o.billed_at.and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        }),
        items: items
            .iter()
            .map(|i| PublicReceiptItem {
                description: i.description.clone(),
                professional: i.professional_name.clone(),
                qty_milli: i.qty_milli,
                gross_cents: dom::line_gross(i.unit_price_cents, i.qty_milli),
                net_cents: i.net_cents,
            })
            .collect(),
        subtotal_cents: o.subtotal_cents,
        discount_cents: o.subtotal_cents - o.total_cents,
        total_cents: o.total_cents,
        tip_cents: o.tip_cents,
        change_cents: o.change_cents,
        debt_cents: o.debt_cents,
        payments: pays
            .into_iter()
            .filter(|p| p.voided_at.is_none())
            .map(|p| {
                let name = match p.kind.as_str() {
                    "method" => {
                        let n = p.method_name.unwrap_or_default();
                        if p.installments > 1 {
                            format!("{n} ({}x)", p.installments)
                        } else {
                            n
                        }
                    }
                    "credit" => "Crédito".into(),
                    "cashback" => "Cashback".into(),
                    "debt" => "Em aberto".into(),
                    k => k.to_owned(),
                };
                (name, p.amount_cents)
            })
            .collect(),
    }))
}
