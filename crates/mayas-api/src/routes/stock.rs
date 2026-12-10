//! Estoque e compras (ES-01, ES-04): posição por unidade, movimentos,
//! ajustes, perdas, transferências, fornecedores e compras com rateio,
//! custo médio e contas a pagar.

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::finance::{self, Entry, NewTransaction};
use mayas_db::repo::purchases::{
    self as repo, Header, NewItem, Purchase, PurchaseFilter, PurchaseItem, Supplier, SupplierFields,
};
use mayas_db::repo::stock::{
    self, Extra, Movement, MovementFilter, NewMovement, Position, PositionFilter,
};
use mayas_db::repo::{catalog, units};
use mayas_domain::access::{Action, Module};
use mayas_domain::stock::{self as dom, PurchaseLine, StockError};
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

fn stock_error(e: StockError) -> ApiError {
    match e {
        StockError::NoItems | StockError::Qty | StockError::Cost => {
            ApiError::invalid("items", e.to_string())
        }
        StockError::Extras | StockError::Discount => {
            ApiError::invalid("discount_cents", e.to_string())
        }
        StockError::Installments { .. } | StockError::InstallmentCount => {
            ApiError::invalid("dues", e.to_string())
        }
        StockError::Insufficient(_) | StockError::ExpiredLot { .. } => {
            ApiError::rule(e.to_string())
        }
    }
}

/// Saída de estoque repartida por lote, do que vence antes (FEFO). Venda e
/// consumo não usam lote vencido; perda e contagem (`allow_expired`)
/// começam por ele. `m.qty_milli` é negativo.
pub(crate) async fn take_out(
    tx: &mut TenantTx,
    m: &NewMovement<'_>,
    x: &Extra<'_>,
    product_name: &str,
    allow_expired: bool,
) -> ApiResult<Vec<dom::LotTake>> {
    let tz = agenda_repo::timezone(tx).await?;
    let today = agenda_repo::local_now(tx, &tz).await?.0;
    stock::lock_balance(tx, m.unit_id, m.product_id).await?;
    let lots = stock::lot_balances(tx, m.unit_id, m.product_id).await?;
    let parts = dom::allocate_lots(&lots, -m.qty_milli, today, allow_expired)
        .map_err(|e| ApiError::rule(format!("{product_name}: {e}")))?;
    for part in &parts {
        stock::add_with(
            tx,
            &NewMovement {
                qty_milli: -part.qty_milli,
                ..m.clone()
            },
            &Extra {
                lot: &part.lot,
                expires_on: part.expires_on,
                ..x.clone()
            },
        )
        .await?;
    }
    Ok(parts)
}

async fn today(ctx: &mut Ctx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    Ok(agenda_repo::local_now(&mut ctx.tx, &tz).await?.0)
}

async fn unit_or_default(ctx: &mut Ctx, unit: Option<Uuid>) -> ApiResult<Uuid> {
    match unit {
        Some(u) => {
            units::get(&mut ctx.tx, u.into())
                .await?
                .ok_or_else(|| ApiError::invalid("unit_id", "Unidade não encontrada."))?;
            Ok(u)
        }
        None => Ok(agenda_repo::default_unit(&mut ctx.tx).await?),
    }
}

fn opt_text(s: Option<&str>, max: usize) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(max).collect())
}

// ---- Posição e movimentos (ES-01) ----

#[utoipa::path(get, path = "/api/stock/positions", tag = "stock", params(PositionFilter),
    responses((status = 200, body = [Position])))]
pub async fn positions(
    mut ctx: Ctx,
    Query(f): Query<PositionFilter>,
) -> ApiResult<Json<Vec<Position>>> {
    ctx.require(Module::Stock, Action::Access)?;
    let mut v = stock::positions(&mut ctx.tx, &f).await?;
    // Custo e valor do estoque só para quem vê tudo.
    if !ctx.can(Module::Stock, Action::ViewAll) {
        for p in &mut v {
            p.cost_cents = 0;
            p.value_cents = 0;
        }
    }
    Ok(Json(v))
}

#[utoipa::path(get, path = "/api/stock/movements", tag = "stock", params(MovementFilter),
    responses((status = 200, body = [Movement])))]
pub async fn movements(
    mut ctx: Ctx,
    Query(f): Query<MovementFilter>,
) -> ApiResult<Json<Vec<Movement>>> {
    ctx.require(Module::Stock, Action::Access)?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let mut v = stock::movements(&mut ctx.tx, &tz, &f).await?;
    if !ctx.can(Module::Stock, Action::ViewAll) {
        for m in &mut v {
            m.unit_cost_cents = 0;
        }
    }
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdjustInput {
    pub unit_id: Option<Uuid>,
    pub product_id: Uuid,
    /// `count` (saldo contado), `in` (entrada sem compra) ou `loss` (perda,
    /// quebra, vencido).
    pub mode: String,
    /// Na unidade de consumo (g, ml, un), em milésimos.
    pub qty_milli: i64,
    pub notes: String,
    /// Perda de um lote específico (ex.: dar baixa no vencido).
    pub lot: Option<String>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<Date>,
}

#[utoipa::path(post, path = "/api/stock/adjustments", tag = "stock", request_body = AdjustInput,
    responses((status = 201, body = Movement)))]
pub async fn adjust(
    mut ctx: Ctx,
    Json(i): Json<AdjustInput>,
) -> ApiResult<(StatusCode, Json<Movement>)> {
    match i.mode.as_str() {
        "loss" => ctx.require(Module::Stock, Action::Edit)?,
        "count" | "in" => ctx.require(Module::Stock, Action::Special)?,
        _ => {
            return Err(ApiError::invalid(
                "mode",
                "Escolha contagem, entrada ou perda.",
            ));
        }
    }
    let notes = i.notes.trim();
    if notes.is_empty() || notes.chars().count() > 200 {
        return Err(ApiError::invalid(
            "notes",
            "Diga o motivo (até 200 caracteres).",
        ));
    }
    let unit = unit_or_default(&mut ctx, i.unit_id).await?;
    let p = catalog::product(&mut ctx.tx, i.product_id)
        .await?
        .ok_or_else(|| ApiError::invalid("product_id", "Produto não encontrado."))?;
    let balance = stock::lock_balance(&mut ctx.tx, unit, p.id).await?;
    let (qty, reason) = match i.mode.as_str() {
        "count" => {
            if i.qty_milli < 0 {
                return Err(ApiError::invalid(
                    "qty_milli",
                    "A contagem não pode ser negativa.",
                ));
            }
            (dom::count_delta(balance, i.qty_milli), "adjust")
        }
        "in" => {
            if i.qty_milli <= 0 {
                return Err(stock_error(StockError::Qty));
            }
            (i.qty_milli, "adjust")
        }
        _ => {
            dom::check_out(balance, i.qty_milli, &p.measure).map_err(stock_error)?;
            (-i.qty_milli, "loss")
        }
    };
    if qty == 0 {
        return Err(ApiError::rule("O saldo já é esse: nada a ajustar."));
    }
    let by = Some(ctx.user.id.into_uuid());
    let base = NewMovement {
        unit_id: unit,
        product_id: p.id,
        qty_milli: qty,
        reason,
        unit_cost_cents: p.cost_cents,
        order_id: None,
        order_item_id: None,
        professional_id: None,
        notes,
        created_by: by,
    };
    let chosen = i.lot.as_deref().map(str::trim).filter(|l| !l.is_empty());
    if qty > 0 {
        stock::add(&mut ctx.tx, &base).await?;
    } else if chosen.is_some() || i.expires_on.is_some() {
        // Baixa de um lote escolhido: precisa ter saldo nele.
        let lot = chosen.unwrap_or("");
        let have = stock::lot_balances(&mut ctx.tx, unit, p.id)
            .await?
            .into_iter()
            .find(|l| l.lot == lot && l.expires_on == i.expires_on)
            .map_or(0, |l| l.qty_milli);
        dom::check_out(have, -qty, &p.measure).map_err(stock_error)?;
        stock::add_with(
            &mut ctx.tx,
            &base,
            &Extra {
                lot,
                expires_on: i.expires_on,
                ..Extra::default()
            },
        )
        .await?;
    } else {
        take_out(&mut ctx.tx, &base, &Extra::default(), &p.name, true).await?;
    }
    ctx.audit("stock.adjusted", "product", Some(p.id), Some(&serde_json::json!({"qty_milli": balance})),
        Some(&serde_json::json!({"mode": i.mode, "delta_milli": qty, "qty_milli": balance + qty, "notes": notes})))
    .await?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let m = stock::movements(
        &mut ctx.tx,
        &tz,
        &MovementFilter {
            product_id: Some(p.id),
            limit: Some(5),
            ..MovementFilter::default()
        },
    )
    .await?
    .into_iter()
    .next()
    .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(m)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferInput {
    pub from_unit_id: Uuid,
    pub to_unit_id: Uuid,
    pub product_id: Uuid,
    pub qty_milli: i64,
    #[serde(default)]
    pub notes: String,
}

#[utoipa::path(post, path = "/api/stock/transfers", tag = "stock", request_body = TransferInput,
    responses((status = 204)))]
pub async fn transfer(mut ctx: Ctx, Json(i): Json<TransferInput>) -> ApiResult<StatusCode> {
    ctx.require(Module::Stock, Action::Edit)?;
    if i.from_unit_id == i.to_unit_id {
        return Err(ApiError::invalid(
            "to_unit_id",
            "Escolha outra unidade de destino.",
        ));
    }
    let from = unit_or_default(&mut ctx, Some(i.from_unit_id)).await?;
    let to = unit_or_default(&mut ctx, Some(i.to_unit_id)).await?;
    let p = catalog::product(&mut ctx.tx, i.product_id)
        .await?
        .ok_or_else(|| ApiError::invalid("product_id", "Produto não encontrado."))?;
    let balance = stock::lock_balance(&mut ctx.tx, from, p.id).await?;
    dom::check_out(balance, i.qty_milli, &p.measure).map_err(stock_error)?;
    let tid = Uuid::now_v7();
    let by = Some(ctx.user.id.into_uuid());
    let notes = i.notes.trim();
    let base = NewMovement {
        unit_id: from,
        product_id: p.id,
        qty_milli: -i.qty_milli,
        reason: "transfer",
        unit_cost_cents: p.cost_cents,
        order_id: None,
        order_item_id: None,
        professional_id: None,
        notes,
        created_by: by,
    };
    let extra = Extra {
        transfer_id: Some(tid),
        ..Extra::default()
    };
    // O lote vai junto: sai do que vence antes e entra igual no destino.
    for part in take_out(&mut ctx.tx, &base, &extra, &p.name, false).await? {
        stock::add_with(
            &mut ctx.tx,
            &NewMovement {
                unit_id: to,
                qty_milli: part.qty_milli,
                ..base.clone()
            },
            &Extra {
                lot: &part.lot,
                expires_on: part.expires_on,
                ..extra.clone()
            },
        )
        .await?;
    }
    ctx.audit(
        "stock.transferred",
        "product",
        Some(p.id),
        NONE,
        Some(&serde_json::json!({
            "from": from, "to": to, "qty_milli": i.qty_milli, "notes": notes
        })),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Fornecedores ----

fn clean_supplier(mut f: SupplierFields) -> ApiResult<SupplierFields> {
    f.name = f.name.trim().to_owned();
    if f.name.is_empty() || f.name.chars().count() > 120 {
        return Err(ApiError::invalid("name", "Informe o nome do fornecedor."));
    }
    f.document = match opt_text(f.document.as_deref(), 20) {
        Some(d) => {
            let digits: String = d.chars().filter(char::is_ascii_digit).collect();
            let ok = (digits.len() == 14 && mayas_domain::br::valid_cnpj(&digits))
                || (digits.len() == 11 && mayas_domain::br::valid_cpf(&digits));
            if !ok {
                return Err(ApiError::invalid("document", "CNPJ ou CPF inválido."));
            }
            Some(digits)
        }
        None => None,
    };
    f.phone = opt_text(f.phone.as_deref(), 30);
    f.email = opt_text(f.email.as_deref(), 120);
    if f.email.as_deref().is_some_and(|e| !e.contains('@')) {
        return Err(ApiError::invalid("email", "E-mail inválido."));
    }
    f.contact = f.contact.trim().chars().take(120).collect();
    f.notes = f.notes.trim().chars().take(1000).collect();
    Ok(f)
}

#[utoipa::path(get, path = "/api/stock/suppliers", tag = "stock", responses((status = 200, body = [Supplier])))]
pub async fn suppliers(mut ctx: Ctx) -> ApiResult<Json<Vec<Supplier>>> {
    if !ctx.can(Module::Stock, Action::Access) && !ctx.can(Module::Finance, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(repo::suppliers(&mut ctx.tx).await?))
}

#[utoipa::path(post, path = "/api/stock/suppliers", tag = "stock", request_body = SupplierFields,
    responses((status = 201, body = Supplier)))]
pub async fn create_supplier(
    mut ctx: Ctx,
    Json(f): Json<SupplierFields>,
) -> ApiResult<(StatusCode, Json<Supplier>)> {
    ctx.require(Module::Stock, Action::Create)?;
    let f = clean_supplier(f)?;
    let id = Uuid::now_v7();
    repo::insert_supplier(&mut ctx.tx, id, &f)
        .await
        .map_err(|e| match ApiError::from(e) {
            ApiError::Conflict => {
                ApiError::invalid("document", "Já existe um fornecedor com este documento.")
            }
            o => o,
        })?;
    let s = repo::supplier(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit("supplier.created", "supplier", Some(id), NONE, Some(&s))
        .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(s)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SupplierUpdate {
    #[serde(flatten)]
    pub fields: SupplierFields,
    pub version: i64,
}

#[utoipa::path(put, path = "/api/stock/suppliers/{id}", tag = "stock", request_body = SupplierUpdate,
    responses((status = 200, body = Supplier)))]
pub async fn update_supplier(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<SupplierUpdate>,
) -> ApiResult<Json<Supplier>> {
    ctx.require(Module::Stock, Action::Edit)?;
    let before = repo::supplier(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let f = clean_supplier(i.fields)?;
    repo::update_supplier(&mut ctx.tx, id, i.version, &f).await?;
    let s = repo::supplier(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "supplier.updated",
        "supplier",
        Some(id),
        Some(&before),
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

#[utoipa::path(delete, path = "/api/stock/suppliers/{id}", tag = "stock", responses((status = 204)))]
pub async fn delete_supplier(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Stock, Action::Delete)?;
    let before = repo::supplier(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::delete_supplier(&mut ctx.tx, id).await?;
    ctx.audit(
        "supplier.deleted",
        "supplier",
        Some(id),
        Some(&before),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Compras (ES-04) ----

#[utoipa::path(get, path = "/api/stock/purchases", tag = "stock", params(PurchaseFilter),
    responses((status = 200, body = [Purchase])))]
pub async fn purchases(
    mut ctx: Ctx,
    Query(f): Query<PurchaseFilter>,
) -> ApiResult<Json<Vec<Purchase>>> {
    ctx.require(Module::Stock, Action::Access)?;
    Ok(Json(repo::list(&mut ctx.tx, &f).await?))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseDetail {
    #[serde(flatten)]
    pub purchase: Purchase,
    pub items: Vec<PurchaseItem>,
    pub payables: Vec<Entry>,
    /// Chave da NF-e importada e as parcelas da nota (para o recebimento).
    pub nfe_key: Option<String>,
    #[schema(value_type = Object)]
    pub nfe_dues: serde_json::Value,
}

pub(crate) async fn purchase_detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<PurchaseDetail> {
    detail(ctx, id).await
}

async fn detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<PurchaseDetail> {
    let purchase = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::items(&mut ctx.tx, id).await?;
    let mut payables = Vec::new();
    if ctx.can(Module::Finance, Action::Access) {
        let today = today(ctx).await?;
        for (t, _) in repo::payables(&mut ctx.tx, id).await? {
            if let Some(e) = finance::entry(&mut ctx.tx, today, t).await? {
                payables.push(e);
            }
        }
    }
    let (nfe_key, nfe_dues) = mayas_db::repo::stock_ops::purchase_nfe(&mut ctx.tx, id).await?;
    Ok(PurchaseDetail {
        purchase,
        items,
        payables,
        nfe_key,
        nfe_dues,
    })
}

#[utoipa::path(get, path = "/api/stock/purchases/{id}", tag = "stock", responses((status = 200, body = PurchaseDetail)))]
pub async fn purchase(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<PurchaseDetail>> {
    ctx.require(Module::Stock, Action::Access)?;
    Ok(Json(detail(&mut ctx, id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ItemInput {
    pub product_id: Uuid,
    /// Embalagens, em milésimos (1000 = 1 embalagem).
    pub qty_milli: i64,
    /// Custo de uma embalagem.
    pub unit_cost_cents: i64,
    #[serde(default)]
    pub lot: String,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<Date>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PurchaseInput {
    pub unit_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    #[serde(default)]
    pub document: String,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub issued_on: Option<Date>,
    #[serde(default)]
    pub freight_cents: i64,
    #[serde(default)]
    pub other_cents: i64,
    #[serde(default)]
    pub discount_cents: i64,
    #[serde(default = "yes")]
    pub update_cost: bool,
    #[serde(default)]
    pub notes: String,
    pub items: Vec<ItemInput>,
    /// Só na edição.
    #[serde(default)]
    pub version: Option<i64>,
}

const fn yes() -> bool {
    true
}

/// Confere e calcula a compra; devolve cabeçalho e itens prontos.
async fn build(
    ctx: &mut Ctx,
    i: &PurchaseInput,
) -> ApiResult<(Uuid, Option<Uuid>, Date, dom::PurchaseTotals)> {
    let unit = unit_or_default(ctx, i.unit_id).await?;
    if let Some(s) = i.supplier_id {
        repo::supplier(&mut ctx.tx, s)
            .await?
            .ok_or_else(|| ApiError::invalid("supplier_id", "Fornecedor não encontrado."))?;
    }
    for it in &i.items {
        let p = catalog::product(&mut ctx.tx, it.product_id)
            .await?
            .ok_or_else(|| ApiError::invalid("items", "Produto não encontrado."))?;
        if !p.active {
            return Err(ApiError::invalid(
                "items",
                format!("{} está inativo.", p.name),
            ));
        }
        if it.lot.chars().count() > 40 {
            return Err(ApiError::invalid("items", "Lote com até 40 caracteres."));
        }
    }
    let lines: Vec<PurchaseLine> = i
        .items
        .iter()
        .map(|it| PurchaseLine {
            qty_milli: it.qty_milli,
            unit_cost_cents: it.unit_cost_cents,
        })
        .collect();
    let t = dom::purchase(&lines, i.freight_cents, i.other_cents, i.discount_cents)
        .map_err(stock_error)?;
    let today = today(ctx).await?;
    let issued = i.issued_on.unwrap_or(today);
    if issued > today {
        return Err(ApiError::invalid(
            "issued_on",
            "A data da compra não pode ser futura.",
        ));
    }
    Ok((unit, i.supplier_id, issued, t))
}

async fn save_items(
    ctx: &mut Ctx,
    id: Uuid,
    i: &PurchaseInput,
    t: &dom::PurchaseTotals,
) -> ApiResult<()> {
    let items: Vec<NewItem> = i
        .items
        .iter()
        .zip(&t.lines)
        .map(|(it, l)| NewItem {
            product_id: it.product_id,
            qty_milli: it.qty_milli,
            unit_cost_cents: it.unit_cost_cents,
            extras_cents: l.extras_cents,
            total_cents: l.total_cents,
            lot: it.lot.trim(),
            expires_on: it.expires_on,
        })
        .collect();
    repo::replace_items(&mut ctx.tx, id, &items).await?;
    Ok(())
}

#[utoipa::path(post, path = "/api/stock/purchases", tag = "stock", request_body = PurchaseInput,
    responses((status = 201, body = PurchaseDetail)))]
pub async fn create_purchase(
    mut ctx: Ctx,
    Json(i): Json<PurchaseInput>,
) -> ApiResult<(StatusCode, Json<PurchaseDetail>)> {
    ctx.require(Module::Stock, Action::Create)?;
    let d = insert_purchase(&mut ctx, &i).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Cria a compra em rascunho (sem confirmar a transação); usada também pela
/// sugestão de compra.
pub(crate) async fn insert_purchase(ctx: &mut Ctx, i: &PurchaseInput) -> ApiResult<PurchaseDetail> {
    let (unit, supplier, issued, t) = build(ctx, i).await?;
    let id = Uuid::now_v7();
    repo::insert(
        &mut ctx.tx,
        id,
        &Header {
            unit_id: unit,
            supplier_id: supplier,
            document: i.document.trim(),
            issued_on: issued,
            freight_cents: t.freight_cents,
            other_cents: t.other_cents,
            discount_cents: t.discount_cents,
            items_cents: t.items_cents,
            total_cents: t.total_cents,
            update_cost: i.update_cost,
            notes: i.notes.trim(),
        },
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    save_items(ctx, id, i, &t).await?;
    let d = detail(ctx, id).await?;
    ctx.audit("purchase.created", "purchase", Some(id), NONE, Some(&serde_json::json!({
        "number": d.purchase.number, "supplier": d.purchase.supplier_name, "total_cents": t.total_cents, "items": d.items.len()
    })))
    .await?;
    Ok(d)
}

#[utoipa::path(put, path = "/api/stock/purchases/{id}", tag = "stock", request_body = PurchaseInput,
    responses((status = 200, body = PurchaseDetail)))]
pub async fn update_purchase(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<PurchaseInput>,
) -> ApiResult<Json<PurchaseDetail>> {
    ctx.require(Module::Stock, Action::Edit)?;
    let before = detail(&mut ctx, id).await?;
    if before.purchase.status != "draft" {
        return Err(ApiError::rule(
            "Compra recebida não se edita: cancele e lance de novo.",
        ));
    }
    let (unit, supplier, issued, t) = build(&mut ctx, &i).await?;
    repo::update(
        &mut ctx.tx,
        id,
        i.version.unwrap_or(before.purchase.version),
        &Header {
            unit_id: unit,
            supplier_id: supplier,
            document: i.document.trim(),
            issued_on: issued,
            freight_cents: t.freight_cents,
            other_cents: t.other_cents,
            discount_cents: t.discount_cents,
            items_cents: t.items_cents,
            total_cents: t.total_cents,
            update_cost: i.update_cost,
            notes: i.notes.trim(),
        },
    )
    .await?;
    save_items(&mut ctx, id, &i, &t).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.audit("purchase.updated", "purchase", Some(id),
        Some(&serde_json::json!({"total_cents": before.purchase.total_cents, "items": before.items.len()})),
        Some(&serde_json::json!({"total_cents": t.total_cents, "items": d.items.len()})))
    .await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DueInput {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub due_on: Date,
    pub amount_cents: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReceiveInput {
    /// `later` (gera contas a pagar), `paid` (já pago) ou `none` (sem
    /// financeiro, ex.: brinde ou bonificação do fornecedor).
    pub payment: String,
    #[serde(default)]
    pub dues: Vec<DueInput>,
    pub account_id: Option<Uuid>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub paid_on: Option<Date>,
}

#[utoipa::path(post, path = "/api/stock/purchases/{id}/receive", tag = "stock", request_body = ReceiveInput,
    responses((status = 200, body = PurchaseDetail)))]
pub async fn receive(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReceiveInput>,
) -> ApiResult<Json<PurchaseDetail>> {
    ctx.require(Module::Stock, Action::Edit)?;
    match repo::lock(&mut ctx.tx, id).await?.as_deref() {
        None => return Err(ApiError::NotFound),
        Some("draft") => {}
        Some("received") => return Err(ApiError::rule("Esta compra já foi recebida.")),
        Some(_) => return Err(ApiError::rule("Esta compra está cancelada.")),
    }
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::items(&mut ctx.tx, id).await?;
    let today = today(&mut ctx).await?;
    let by = Some(ctx.user.id.into_uuid());

    // Financeiro primeiro: se a conta não fechar, nada entra no estoque.
    let label = format!(
        "Compra nº {}{}",
        p.number,
        p.supplier_name
            .as_deref()
            .map(|s| format!(" · {s}"))
            .unwrap_or_default()
    );
    let category = finance::category_by_key(&mut ctx.tx, "purchases").await?;
    let counterparty = p.supplier_name.clone().unwrap_or_default();
    let frules = finance::rules(&mut ctx.tx).await?;
    let new_tx = |due_on: Date, amount: i64, n: usize, of: usize| NewTransaction {
        id: Uuid::now_v7(),
        unit_id: p.unit_id,
        direction: "out",
        description: "",
        category_id: category,
        account_id: None,
        method_id: None,
        gross_cents: amount,
        fee_cents: 0,
        due_on,
        competence_on: p.issued_on,
        settled_on: None,
        order_id: None,
        payment_id: None,
        installment: i32::try_from(n).unwrap_or(1),
        installments: i32::try_from(of).unwrap_or(1),
        client_id: None,
        professional_id: None,
        created_by: by,
        kind: "entry",
        counterparty: "",
        notes: "",
        document: "",
        recurrence_id: None,
        transfer_id: None,
        cash_session_id: None,
    };
    let mut created: Vec<Uuid> = Vec::new();
    match i.payment.as_str() {
        "none" => {}
        "later" => {
            ctx.require(Module::Finance, Action::Create)?;
            let amounts: Vec<i64> = i.dues.iter().map(|d| d.amount_cents).collect();
            dom::check_dues(p.total_cents, &amounts).map_err(stock_error)?;
            let n = i.dues.len();
            for (ix, d) in i.dues.iter().enumerate() {
                let desc = if n > 1 {
                    format!("{label} · {}/{n}", ix + 1)
                } else {
                    label.clone()
                };
                let mut t = new_tx(d.due_on, d.amount_cents, ix + 1, n);
                t.description = &desc;
                t.counterparty = &counterparty;
                t.document = &p.document;
                finance::insert_transaction(&mut ctx.tx, &t).await?;
                created.push(t.id);
            }
        }
        "paid" => {
            ctx.require(Module::Finance, Action::Create)?;
            let acc = i.account_id.ok_or_else(|| {
                ApiError::invalid("account_id", "Escolha de qual conta saiu o pagamento.")
            })?;
            let paid_on = i.paid_on.unwrap_or(today);
            frules
                .check_date(today, paid_on, ctx.can(Module::Finance, Action::Special))
                .map_err(super::finance::fin_error)?;
            let session = super::finance::cash_link(&mut ctx, Some(acc), true, &frules).await?;
            let mut t = new_tx(paid_on, p.total_cents, 1, 1);
            t.description = &label;
            t.counterparty = &counterparty;
            t.document = &p.document;
            t.account_id = Some(acc);
            t.settled_on = Some(paid_on);
            t.cash_session_id = session;
            if p.total_cents > 0 {
                finance::insert_transaction(&mut ctx.tx, &t).await?;
                created.push(t.id);
            }
        }
        _ => {
            return Err(ApiError::invalid(
                "payment",
                "Escolha como a compra foi paga.",
            ));
        }
    }
    for t in &created {
        repo::link_payable(&mut ctx.tx, *t, id).await?;
    }

    // Estoque e custo médio.
    let mut costs = Vec::new();
    for it in &items {
        let prod = catalog::product(&mut ctx.tx, it.product_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let qty = dom::to_consumption(it.qty_milli, prod.content_milli);
        if p.update_cost {
            let before = stock::total_balance(&mut ctx.tx, prod.id).await?;
            let current = catalog::product(&mut ctx.tx, prod.id)
                .await?
                .map_or(prod.cost_cents, |x| x.cost_cents);
            let avg = dom::average_cost(before, current, prod.content_milli, qty, it.total_cents);
            if avg != current {
                stock::set_cost(&mut ctx.tx, prod.id, avg).await?;
                costs.push(serde_json::json!({"product": prod.name, "from": current, "to": avg}));
            }
        }
        let per_package = if it.qty_milli > 0 {
            mayas_domain::catalog::round_div(it.total_cents * 1000, it.qty_milli)
        } else {
            0
        };
        stock::add_with(
            &mut ctx.tx,
            &NewMovement {
                unit_id: p.unit_id,
                product_id: prod.id,
                qty_milli: qty,
                reason: "purchase",
                unit_cost_cents: per_package,
                order_id: None,
                order_item_id: None,
                professional_id: None,
                notes: &label,
                created_by: by,
            },
            &Extra {
                purchase_id: Some(id),
                lot: &it.lot,
                expires_on: it.expires_on,
                ..Extra::default()
            },
        )
        .await?;
    }
    repo::mark_received(&mut ctx.tx, id, by).await?;
    ctx.audit("purchase.received", "purchase", Some(id), NONE, Some(&serde_json::json!({
        "number": p.number, "total_cents": p.total_cents, "payment": i.payment, "payables": created.len(), "costs": costs
    })))
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReasonInput {
    pub reason: String,
}

#[utoipa::path(post, path = "/api/stock/purchases/{id}/cancel", tag = "stock", request_body = ReasonInput,
    responses((status = 200, body = PurchaseDetail)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReasonInput>,
) -> ApiResult<Json<PurchaseDetail>> {
    ctx.require(Module::Stock, Action::Delete)?;
    let why = i.reason.trim();
    if why.is_empty() || why.chars().count() > 200 {
        return Err(ApiError::invalid(
            "reason",
            "Diga o motivo (até 200 caracteres).",
        ));
    }
    let status = repo::lock(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status == "cancelled" {
        return Err(ApiError::rule("Esta compra já está cancelada."));
    }
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status == "received" {
        let pays = repo::payables(&mut ctx.tx, id).await?;
        if pays.iter().any(|(_, s)| s == "settled") {
            return Err(ApiError::rule(
                "Esta compra já tem pagamento: estorne a baixa no Financeiro antes de cancelar.",
            ));
        }
        for (t, s) in &pays {
            if s == "open" {
                finance::cancel_entry(&mut ctx.tx, *t).await?;
            }
        }
        let by = Some(ctx.user.id.into_uuid());
        let label = format!("Cancelamento da compra nº {}", p.number);
        for it in repo::items(&mut ctx.tx, id).await? {
            let qty = dom::to_consumption(it.qty_milli, it.content_milli);
            stock::add_with(
                &mut ctx.tx,
                &NewMovement {
                    unit_id: p.unit_id,
                    product_id: it.product_id,
                    qty_milli: -qty,
                    reason: "reversal",
                    unit_cost_cents: if it.qty_milli > 0 {
                        mayas_domain::catalog::round_div(it.total_cents * 1000, it.qty_milli)
                    } else {
                        0
                    },
                    order_id: None,
                    order_item_id: None,
                    professional_id: None,
                    notes: &label,
                    created_by: by,
                },
                &Extra {
                    purchase_id: Some(id),
                    lot: &it.lot,
                    expires_on: it.expires_on,
                    ..Extra::default()
                },
            )
            .await?;
        }
    }
    repo::mark_cancelled(&mut ctx.tx, id, why).await?;
    ctx.audit("purchase.cancelled", "purchase", Some(id),
        Some(&serde_json::json!({"number": p.number, "status": status, "total_cents": p.total_cents})),
        Some(&serde_json::json!({"reason": why})))
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Sugestão de parcelas para a tela de recebimento.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SplitQuery {
    pub total_cents: i64,
    pub n: u8,
    #[serde(default = "thirty")]
    pub first_in: i64,
    #[serde(default = "thirty")]
    pub interval: i64,
}

const fn thirty() -> i64 {
    30
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DueOut {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub due_on: Date,
    pub amount_cents: i64,
}

#[utoipa::path(get, path = "/api/stock/purchases/split", tag = "stock", params(SplitQuery),
    responses((status = 200, body = [DueOut])))]
pub async fn split(mut ctx: Ctx, Query(q): Query<SplitQuery>) -> ApiResult<Json<Vec<DueOut>>> {
    ctx.require(Module::Stock, Action::Access)?;
    let today = today(&mut ctx).await?;
    let v = dom::split(
        q.total_cents,
        q.n,
        q.first_in.clamp(0, 365),
        q.interval.clamp(1, 365),
    )
    .map_err(stock_error)?;
    Ok(Json(
        v.into_iter()
            .map(|d| DueOut {
                due_on: today + Duration::days(d.days),
                amount_cents: d.amount_cents,
            })
            .collect(),
    ))
}
