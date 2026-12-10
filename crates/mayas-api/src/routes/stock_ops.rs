//! Estoque V1.5: validades e lotes (ES-02), pedidos de produto da
//! profissional (ES-03), importação do XML da NF-e (ES-05) e inventário por
//! contagem no celular (ES-06), além dos avisos diários de estoque.

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::purchases::{self as purchases_repo, Header, NewItem, SupplierFields};
use mayas_db::repo::stock::{self, Extra, LotRow, NewMovement};
use mayas_db::repo::stock_ops::{self as repo, CountLine, InventoryCount, ProductRequest};
use mayas_db::repo::{catalog, notifications, users};
use mayas_domain::access::{Action, Module};
use mayas_domain::nfe::{self, Nfe};
use mayas_domain::settings::{Channel, NotificationEvent};
use mayas_domain::stock::{self as dom, CountReason, ExpiryState, RequestStatus};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::stock::{PurchaseDetail, take_out};
use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

/// Dias de antecedência do aviso de validade.
pub const WARN_DAYS: i64 = 30;

pub(crate) async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

pub(crate) async fn notify_users(
    tx: &mut TenantTx,
    to: &[Uuid],
    event: NotificationEvent,
    title: &str,
    body: &str,
    link: &str,
) -> ApiResult<()> {
    for uid in to {
        let Some(u) = users::get(tx, (*uid).into()).await? else {
            continue;
        };
        if u.notification_prefs.wants(event, Channel::Web) {
            notifications::push(tx, *uid, event.as_str(), title, body, Some(link)).await?;
        }
    }
    Ok(())
}

// ---- Validades (ES-02) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct LotView {
    #[serde(flatten)]
    pub lot: LotRow,
    #[schema(value_type = Option<String>)]
    pub state: Option<ExpiryState>,
    /// Dias até vencer (negativo = vencido há N dias).
    pub days: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LotQuery {
    pub unit_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/stock/lots", tag = "stock", params(LotQuery),
    responses((status = 200, body = [LotView])))]
pub async fn lots(mut ctx: Ctx, Query(q): Query<LotQuery>) -> ApiResult<Json<Vec<LotView>>> {
    ctx.require(Module::Stock, Action::Access)?;
    let today = today(&mut ctx.tx).await?;
    let rows = stock::lots(&mut ctx.tx, q.unit_id).await?;
    Ok(Json(
        rows.into_iter()
            .map(|lot| LotView {
                state: lot
                    .expires_on
                    .map(|d| dom::expiry_state(d, today, WARN_DAYS)),
                days: lot.expires_on.map(|d| (d - today).whole_days()),
                lot,
            })
            .collect(),
    ))
}

// ---- Pedidos de produto (ES-03) ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RequestQuery {
    pub status: Option<String>,
}

/// Quem cuida do estoque vê todos; a profissional vê os próprios.
fn request_scope(ctx: &Ctx) -> ApiResult<Option<Uuid>> {
    if ctx.can(Module::Stock, Action::Edit) {
        Ok(None)
    } else if let Some(p) = ctx.professional_id {
        Ok(Some(p.into_uuid()))
    } else {
        Err(ApiError::Forbidden)
    }
}

#[utoipa::path(get, path = "/api/stock/requests", tag = "stock", params(RequestQuery),
    responses((status = 200, body = [ProductRequest])))]
pub async fn requests(
    mut ctx: Ctx,
    Query(q): Query<RequestQuery>,
) -> ApiResult<Json<Vec<ProductRequest>>> {
    let only = request_scope(&ctx)?;
    let status = q.status.as_deref().filter(|s| !s.is_empty());
    Ok(Json(repo::requests(&mut ctx.tx, status, only, None).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RequestInput {
    pub product_id: Uuid,
    /// Na unidade de consumo (g, ml, un), em milésimos.
    pub qty_milli: i64,
    #[serde(default)]
    pub notes: String,
    /// Só quem cuida do estoque pode pedir em nome de outra profissional.
    pub professional_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/stock/requests", tag = "stock", request_body = RequestInput,
    responses((status = 201, body = ProductRequest), (status = 400), (status = 403)))]
pub async fn create_request(
    mut ctx: Ctx,
    Json(i): Json<RequestInput>,
) -> ApiResult<(StatusCode, Json<ProductRequest>)> {
    let pro = match (i.professional_id, ctx.professional_id) {
        (Some(p), _) if ctx.can(Module::Stock, Action::Edit) => p,
        (Some(p), Some(me)) if p == me.into_uuid() => p,
        (None, Some(me)) => me.into_uuid(),
        _ => {
            return Err(ApiError::invalid(
                "professional_id",
                "Pedido de produto é feito por uma profissional.",
            ));
        }
    };
    if i.qty_milli <= 0 {
        return Err(ApiError::invalid(
            "qty_milli",
            "Quantidade deve ser maior que zero.",
        ));
    }
    let notes = i.notes.trim();
    if notes.chars().count() > 300 {
        return Err(ApiError::invalid("notes", "Observação até 300 caracteres."));
    }
    let p = catalog::product(&mut ctx.tx, i.product_id)
        .await?
        .filter(|p| p.active)
        .ok_or_else(|| ApiError::invalid("product_id", "Produto não encontrado."))?;
    let unit = agenda_repo::default_unit(&mut ctx.tx).await?;
    let id = Uuid::now_v7();
    let by = Some(ctx.user.id.into_uuid());
    repo::insert_request(&mut ctx.tx, id, unit, pro, p.id, i.qty_milli, notes, by).await?;
    let r = repo::requests(&mut ctx.tx, None, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.audit("stock.request_created", "product_request", Some(id), NONE, Some(&serde_json::json!({
        "number": r.number, "product": p.name, "qty_milli": i.qty_milli, "professional": r.professional_name
    })))
    .await?;
    let keepers = repo::stock_keepers(&mut ctx.tx).await?;
    let to: Vec<Uuid> = keepers.into_iter().filter(|u| Some(*u) != by).collect();
    notify_users(
        &mut ctx.tx,
        &to,
        NotificationEvent::ProductRequest,
        &format!("{} pediu {}", r.professional_name, p.name),
        &format!(
            "{}{}",
            dom::qty_label(i.qty_milli, &p.measure),
            if notes.is_empty() {
                String::new()
            } else {
                format!(" · {notes}")
            }
        ),
        &format!("/estoque?visao=pedidos&id={id}"),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(r)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RequestStatusInput {
    /// `picked` (separado), `done` (entregue, dá baixa), `open` (volta) ou `cancelled`.
    pub status: String,
    pub reason: Option<String>,
}

#[utoipa::path(post, path = "/api/stock/requests/{id}/status", tag = "stock", request_body = RequestStatusInput,
    responses((status = 200, body = ProductRequest), (status = 409)))]
pub async fn request_status(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<RequestStatusInput>,
) -> ApiResult<Json<ProductRequest>> {
    let only = request_scope(&ctx)?;
    let to = RequestStatus::parse(&i.status)
        .ok_or_else(|| ApiError::invalid("status", "Situação inválida."))?;
    let from = repo::lock_request(&mut ctx.tx, id)
        .await?
        .and_then(|s| RequestStatus::parse(&s))
        .ok_or(ApiError::NotFound)?;
    let r = repo::requests(&mut ctx.tx, None, only, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    // A profissional só cancela o próprio pedido ainda aberto.
    let keeper = ctx.can(Module::Stock, Action::Edit);
    let own_cancel = to == RequestStatus::Cancelled
        && from == RequestStatus::Open
        && r.requested_by == Some(ctx.user.id.into_uuid());
    if !keeper && !own_cancel {
        return Err(ApiError::Forbidden);
    }
    if !from.can_go(to) {
        return Err(ApiError::rule(match from {
            RequestStatus::Done => "Pedido já entregue.",
            RequestStatus::Cancelled => "Pedido cancelado.",
            _ => "Esse passo não vale para o pedido.",
        }));
    }
    let reason = i.reason.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if to == RequestStatus::Cancelled && keeper && !own_cancel && reason.is_none() {
        return Err(ApiError::invalid(
            "reason",
            "Diga por que o pedido foi cancelado.",
        ));
    }
    let by = Some(ctx.user.id.into_uuid());
    if to == RequestStatus::Done {
        let p = catalog::product(&mut ctx.tx, r.product_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        take_out(
            &mut ctx.tx,
            &NewMovement {
                unit_id: r.unit_id,
                product_id: r.product_id,
                qty_milli: -r.qty_milli,
                reason: "consumption",
                unit_cost_cents: p.cost_cents,
                order_id: None,
                order_item_id: None,
                professional_id: Some(r.professional_id),
                notes: &format!("Pedido nº {} de {}", r.number, r.professional_name),
                created_by: by,
            },
            &Extra {
                request_id: Some(id),
                ..Extra::default()
            },
            &p.name,
            false,
        )
        .await?;
    }
    repo::set_request_status(&mut ctx.tx, id, to.as_str(), by, reason).await?;
    ctx.audit(
        "stock.request_status",
        "product_request",
        Some(id),
        Some(&serde_json::json!({"status": from.as_str()})),
        Some(&serde_json::json!({"status": to.as_str(), "reason": reason})),
    )
    .await?;
    if matches!(to, RequestStatus::Picked | RequestStatus::Cancelled)
        && let Some(u) = repo::professional_user(&mut ctx.tx, r.professional_id).await?
        && Some(u) != by
    {
        let (title, body) = if to == RequestStatus::Picked {
            (
                format!("{} separado", r.product_name),
                format!("Pedido nº {}: pode retirar no estoque.", r.number),
            )
        } else {
            (
                format!("Pedido de {} cancelado", r.product_name),
                reason.unwrap_or("").to_owned(),
            )
        };
        notify_users(
            &mut ctx.tx,
            &[u],
            NotificationEvent::ProductRequest,
            &title,
            &body,
            "/estoque?visao=pedidos",
        )
        .await?;
    }
    let r = repo::requests(&mut ctx.tx, None, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Inventário (ES-06) ----

#[utoipa::path(get, path = "/api/stock/inventories", tag = "stock",
    responses((status = 200, body = [InventoryCount])))]
pub async fn inventories(mut ctx: Ctx) -> ApiResult<Json<Vec<InventoryCount>>> {
    ctx.require(Module::Stock, Action::Access)?;
    Ok(Json(repo::counts(&mut ctx.tx, None).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InventoryInput {
    pub unit_id: Option<Uuid>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InventoryDetail {
    #[serde(flatten)]
    pub count: InventoryCount,
    pub lines: Vec<CountLine>,
    pub reasons: Vec<ReasonOption>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReasonOption {
    pub value: String,
    pub label: String,
}

async fn inventory_detail(tx: &mut TenantTx, id: Uuid) -> ApiResult<InventoryDetail> {
    let count = repo::counts(tx, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    let mut lines = repo::count_lines(tx, id, count.unit_id).await?;
    if count.status != "open" {
        lines.retain(|l| l.counted_milli.is_some());
    }
    Ok(InventoryDetail {
        count,
        lines,
        reasons: CountReason::ALL
            .into_iter()
            .map(|r| ReasonOption {
                value: r.as_str().into(),
                label: r.label().into(),
            })
            .collect(),
    })
}

#[utoipa::path(post, path = "/api/stock/inventories", tag = "stock", request_body = InventoryInput,
    responses((status = 201, body = InventoryDetail), (status = 409)))]
pub async fn start_inventory(
    mut ctx: Ctx,
    Json(i): Json<InventoryInput>,
) -> ApiResult<(StatusCode, Json<InventoryDetail>)> {
    ctx.require(Module::Stock, Action::Edit)?;
    let unit = match i.unit_id {
        Some(u) => u,
        None => agenda_repo::default_unit(&mut ctx.tx).await?,
    };
    let id = Uuid::now_v7();
    let notes: String = i.notes.trim().chars().take(300).collect();
    repo::insert_count(&mut ctx.tx, id, unit, &notes, Some(ctx.user.id.into_uuid()))
        .await
        .map_err(|e| match e {
            mayas_db::DbError::Conflict => ApiError::rule(
                "Já há um inventário aberto nesta unidade. Termine ou cancele antes.",
            ),
            other => other.into(),
        })?;
    let d = inventory_detail(&mut ctx.tx, id).await?;
    ctx.audit(
        "stock.inventory_started",
        "inventory_count",
        Some(id),
        NONE,
        Some(&serde_json::json!({"number": d.count.number})),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(get, path = "/api/stock/inventories/{id}", tag = "stock",
    responses((status = 200, body = InventoryDetail)))]
pub async fn inventory(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<InventoryDetail>> {
    ctx.require(Module::Stock, Action::Access)?;
    Ok(Json(inventory_detail(&mut ctx.tx, id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CountInput {
    /// Contado, na unidade de consumo, em milésimos. `null` desfaz a contagem.
    pub counted_milli: Option<i64>,
    pub reason: Option<String>,
    #[serde(default)]
    pub reason_notes: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CountResult {
    pub line: CountLine,
    pub count: InventoryCount,
}

/// Registra a contagem de um produto (o saldo do sistema é lido agora).
#[utoipa::path(put, path = "/api/stock/inventories/{id}/items/{product}", tag = "stock", request_body = CountInput,
    responses((status = 200, body = CountResult), (status = 400), (status = 409)))]
pub async fn count_item(
    mut ctx: Ctx,
    Path((id, product)): Path<(Uuid, Uuid)>,
    Json(i): Json<CountInput>,
) -> ApiResult<Json<CountResult>> {
    ctx.require(Module::Stock, Action::Edit)?;
    let (status, unit) = repo::lock_count(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "open" {
        return Err(ApiError::rule("Este inventário já foi encerrado."));
    }
    let p = catalog::product(&mut ctx.tx, product)
        .await?
        .ok_or(ApiError::NotFound)?;
    match i.counted_milli {
        None => {
            repo::delete_count_item(&mut ctx.tx, id, product).await?;
        }
        Some(counted) => {
            let expected = stock::balance(&mut ctx.tx, unit, product).await?;
            let reason = match i.reason.as_deref().filter(|s| !s.is_empty()) {
                Some(r) => Some(
                    CountReason::parse(r)
                        .ok_or_else(|| ApiError::invalid("reason", "Motivo inválido."))?,
                ),
                None => None,
            };
            let notes: String = i.reason_notes.trim().chars().take(200).collect();
            dom::check_count_reason(expected, counted, reason, &notes).map_err(|m| {
                ApiError::invalid(
                    if counted < 0 {
                        "counted_milli"
                    } else {
                        "reason"
                    },
                    m,
                )
            })?;
            let reason = if expected == counted { None } else { reason };
            repo::upsert_count_item(
                &mut ctx.tx,
                id,
                product,
                expected,
                counted,
                reason.map(CountReason::as_str),
                &notes,
                Some(ctx.user.id.into_uuid()),
            )
            .await?;
        }
    }
    let line = repo::count_lines(&mut ctx.tx, id, unit)
        .await?
        .into_iter()
        .find(|l| l.product_id == product)
        .ok_or(ApiError::NotFound)?;
    let count = repo::counts(&mut ctx.tx, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    let _ = p;
    ctx.commit().await?;
    Ok(Json(CountResult { line, count }))
}

/// Encerra: cada diferença vira um ajuste com o motivo informado.
#[utoipa::path(post, path = "/api/stock/inventories/{id}/close", tag = "stock",
    responses((status = 200, body = InventoryDetail), (status = 409)))]
pub async fn close_inventory(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<InventoryDetail>> {
    ctx.require(Module::Stock, Action::Special)?;
    let (status, unit) = repo::lock_count(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "open" {
        return Err(ApiError::rule("Este inventário já foi encerrado."));
    }
    let d = inventory_detail(&mut ctx.tx, id).await?;
    let counted: Vec<&CountLine> = d
        .lines
        .iter()
        .filter(|l| l.counted_milli.is_some())
        .collect();
    if counted.is_empty() {
        return Err(ApiError::rule(
            "Conte ao menos um produto antes de encerrar.",
        ));
    }
    let by = Some(ctx.user.id.into_uuid());
    let label = format!("Inventário nº {}", d.count.number);
    let mut adjusted = Vec::new();
    for l in counted {
        let (Some(exp), Some(got)) = (l.expected_milli, l.counted_milli) else {
            continue;
        };
        let delta = got - exp;
        if delta == 0 {
            continue;
        }
        let why = l
            .reason
            .as_deref()
            .and_then(CountReason::parse)
            .map_or("", CountReason::label);
        let notes = match l.reason_notes.as_deref().filter(|s| !s.is_empty()) {
            Some(n) => format!("{label} · {why}: {n}"),
            None => format!("{label} · {why}"),
        };
        let m = NewMovement {
            unit_id: unit,
            product_id: l.product_id,
            qty_milli: delta,
            reason: if delta < 0 && matches!(l.reason.as_deref(), Some("loss" | "expired")) {
                "loss"
            } else {
                "adjust"
            },
            unit_cost_cents: l.cost_cents,
            order_id: None,
            order_item_id: None,
            professional_id: None,
            notes: &notes,
            created_by: by,
        };
        let x = Extra {
            inventory_id: Some(id),
            ..Extra::default()
        };
        if delta > 0 {
            stock::add_with(&mut ctx.tx, &m, &x).await?;
        } else {
            take_out(&mut ctx.tx, &m, &x, &l.name, true).await?;
        }
        adjusted
            .push(serde_json::json!({"product": l.name, "delta_milli": delta, "reason": l.reason}));
    }
    repo::set_count_status(&mut ctx.tx, id, "closed", by).await?;
    ctx.audit(
        "stock.inventory_closed",
        "inventory_count",
        Some(id),
        NONE,
        Some(&serde_json::json!({
            "number": d.count.number, "adjustments": adjusted
        })),
    )
    .await?;
    let d = inventory_detail(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/stock/inventories/{id}/cancel", tag = "stock",
    responses((status = 204), (status = 409)))]
pub async fn cancel_inventory(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Stock, Action::Edit)?;
    let (status, _) = repo::lock_count(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "open" {
        return Err(ApiError::rule("Este inventário já foi encerrado."));
    }
    repo::set_count_status(&mut ctx.tx, id, "cancelled", Some(ctx.user.id.into_uuid())).await?;
    ctx.audit(
        "stock.inventory_cancelled",
        "inventory_count",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- NF-e (ES-05) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct NfeInput {
    /// Conteúdo do arquivo XML.
    pub xml: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NfeLine {
    #[serde(flatten)]
    #[schema(value_type = Object)]
    pub item: nfe::NfeItem,
    /// Produto sugerido e por quê (`code`: já associado antes; `barcode`).
    pub product_id: Option<Uuid>,
    pub matched_by: Option<String>,
    /// Embalagens do produto por unidade da nota, em milésimos.
    pub factor_milli: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NfePreview {
    #[schema(value_type = Object)]
    pub nfe: Nfe,
    pub supplier_id: Option<Uuid>,
    pub supplier_name: Option<String>,
    /// Compra que já usou esta nota.
    pub duplicate_purchase: Option<i32>,
    pub lines: Vec<NfeLine>,
}

fn read_nfe(xml: &str) -> ApiResult<Nfe> {
    if xml.len() > 2_000_000 {
        return Err(ApiError::invalid(
            "xml",
            "Arquivo grande demais (até 2 MB).",
        ));
    }
    nfe::parse(xml).map_err(|e| ApiError::invalid("xml", e.to_string()))
}

#[utoipa::path(post, path = "/api/stock/nfe/preview", tag = "stock", request_body = NfeInput,
    responses((status = 200, body = NfePreview), (status = 400)))]
pub async fn nfe_preview(mut ctx: Ctx, Json(i): Json<NfeInput>) -> ApiResult<Json<NfePreview>> {
    ctx.require(Module::Stock, Action::Create)?;
    let n = read_nfe(&i.xml)?;
    let supplier_id = repo::supplier_by_document(&mut ctx.tx, &n.supplier_document).await?;
    let supplier_name = match supplier_id {
        Some(s) => purchases_repo::supplier(&mut ctx.tx, s)
            .await?
            .map(|s| s.name),
        None => None,
    };
    let codes = match supplier_id {
        Some(s) => repo::supplier_codes(&mut ctx.tx, s).await?,
        None => Vec::new(),
    };
    let duplicate_purchase = repo::purchase_by_nfe(&mut ctx.tx, &n.key)
        .await?
        .map(|x| x.1);
    let mut lines = Vec::new();
    for it in &n.items {
        let mut line = NfeLine {
            item: it.clone(),
            product_id: None,
            matched_by: None,
            factor_milli: 1000,
        };
        if let Some((_, p, f)) = codes.iter().find(|c| c.0 == it.code) {
            line.product_id = Some(*p);
            line.matched_by = Some("code".into());
            line.factor_milli = *f;
        } else if let Some(ean) = &it.ean
            && let Some(p) = catalog::product_by_barcode(&mut ctx.tx, ean).await?
        {
            line.product_id = Some(p);
            line.matched_by = Some("barcode".into());
        }
        lines.push(line);
    }
    Ok(Json(NfePreview {
        nfe: n,
        supplier_id,
        supplier_name,
        duplicate_purchase,
        lines,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NfeMap {
    pub index: usize,
    pub product_id: Uuid,
    /// Embalagens por unidade da nota, em milésimos (padrão 1000).
    pub factor_milli: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NfeImportInput {
    pub xml: String,
    pub unit_id: Option<Uuid>,
    #[serde(default)]
    pub items: Vec<NfeMap>,
    #[serde(default = "yes")]
    pub update_cost: bool,
}

const fn yes() -> bool {
    true
}

/// Cria a compra em rascunho com os itens, lotes, frete, despesas e
/// parcelas da nota; o fornecedor é cadastrado se ainda não existir.
#[utoipa::path(post, path = "/api/stock/nfe/import", tag = "stock", request_body = NfeImportInput,
    responses((status = 201, body = PurchaseDetail), (status = 400), (status = 409)))]
pub async fn nfe_import(
    mut ctx: Ctx,
    Json(i): Json<NfeImportInput>,
) -> ApiResult<(StatusCode, Json<PurchaseDetail>)> {
    ctx.require(Module::Stock, Action::Create)?;
    let n = read_nfe(&i.xml)?;
    if let Some((_, number)) = repo::purchase_by_nfe(&mut ctx.tx, &n.key).await? {
        return Err(ApiError::rule(format!(
            "Esta nota já foi lançada na compra nº {number}."
        )));
    }
    // Todos os itens precisam de produto.
    let mut lines: Vec<(&nfe::NfeItem, Uuid, i64)> = Vec::new();
    for it in &n.items {
        let m = i
            .items
            .iter()
            .find(|m| m.index == it.index)
            .ok_or_else(|| {
                ApiError::invalid("items", format!("Escolha o produto de \"{}\".", it.name))
            })?;
        let f = m.factor_milli.unwrap_or(1000);
        if !(1..=1_000_000_000).contains(&f) {
            return Err(ApiError::invalid("items", "Fator de conversão inválido."));
        }
        catalog::product(&mut ctx.tx, m.product_id)
            .await?
            .filter(|p| p.active)
            .ok_or_else(|| ApiError::invalid("items", "Produto não encontrado ou inativo."))?;
        lines.push((it, m.product_id, f));
    }
    // Fornecedor pelo CNPJ (cadastra na primeira nota).
    let supplier = match repo::supplier_by_document(&mut ctx.tx, &n.supplier_document).await? {
        Some(s) => s,
        None => {
            let id = Uuid::now_v7();
            let name = if n.supplier_trade_name.is_empty() {
                &n.supplier_name
            } else {
                &n.supplier_trade_name
            };
            let digits_ok = (n.supplier_document.len() == 14
                && mayas_domain::br::valid_cnpj(&n.supplier_document))
                || (n.supplier_document.len() == 11
                    && mayas_domain::br::valid_cpf(&n.supplier_document));
            purchases_repo::insert_supplier(
                &mut ctx.tx,
                id,
                &SupplierFields {
                    name: name.chars().take(120).collect(),
                    document: digits_ok.then(|| n.supplier_document.clone()),
                    notes: if n.supplier_trade_name.is_empty() {
                        String::new()
                    } else {
                        format!("Razão social: {}", n.supplier_name)
                    },
                    ..SupplierFields::default()
                },
            )
            .await?;
            id
        }
    };
    // Itens: quantidade em embalagens; um item por lote da nota.
    let mut items = Vec::new();
    for (it, product, factor) in &lines {
        let packages = mayas_domain::catalog::round_div(it.qty_milli * factor, 1000).max(1);
        let unit_cost = mayas_domain::catalog::round_div(it.total_cents * 1000, packages);
        if it.lots.is_empty() {
            items.push((*product, packages, unit_cost, String::new(), None));
        } else {
            let lot_total: i64 = it.lots.iter().map(|l| l.qty_milli).sum::<i64>().max(1);
            let mut left = packages;
            for (k, l) in it.lots.iter().enumerate() {
                let q = if k + 1 == it.lots.len() {
                    left
                } else {
                    mayas_domain::catalog::round_div(packages * l.qty_milli, lot_total)
                };
                left -= q;
                if q > 0 {
                    items.push((*product, q, unit_cost, l.lot.clone(), l.expires_on));
                }
            }
        }
    }
    let plines: Vec<dom::PurchaseLine> = items
        .iter()
        .map(|x| dom::PurchaseLine {
            qty_milli: x.1,
            unit_cost_cents: x.2,
        })
        .collect();
    let t = dom::purchase(&plines, n.freight_cents, n.other_cents, n.discount_cents)
        .map_err(|e| ApiError::invalid("items", e.to_string()))?;
    let unit = match i.unit_id {
        Some(u) => u,
        None => agenda_repo::default_unit(&mut ctx.tx).await?,
    };
    let today = today(&mut ctx.tx).await?;
    let issued = n.issued_on.filter(|d| *d <= today).unwrap_or(today);
    let id = Uuid::now_v7();
    let document = format!(
        "NF-e {}{}",
        n.number,
        if n.series.is_empty() {
            String::new()
        } else {
            format!(" série {}", n.series)
        }
    );
    purchases_repo::insert(
        &mut ctx.tx,
        id,
        &Header {
            unit_id: unit,
            supplier_id: Some(supplier),
            document: &document,
            issued_on: issued,
            freight_cents: t.freight_cents,
            other_cents: t.other_cents,
            discount_cents: t.discount_cents,
            items_cents: t.items_cents,
            total_cents: t.total_cents,
            update_cost: i.update_cost,
            notes: "Importada do XML da NF-e",
        },
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    let new_items: Vec<NewItem> = items
        .iter()
        .zip(&t.lines)
        .map(|(x, l)| NewItem {
            product_id: x.0,
            qty_milli: x.1,
            unit_cost_cents: x.2,
            extras_cents: l.extras_cents,
            total_cents: l.total_cents,
            lot: &x.3,
            expires_on: x.4,
        })
        .collect();
    purchases_repo::replace_items(&mut ctx.tx, id, &new_items).await?;
    let dues = serde_json::to_value(&n.dues).unwrap_or_default();
    repo::set_purchase_nfe(&mut ctx.tx, id, &n.key, &dues).await?;
    for (it, product, factor) in &lines {
        if !it.code.is_empty() {
            repo::save_supplier_code(&mut ctx.tx, supplier, &it.code, *product, *factor).await?;
        }
    }
    let d = super::stock::purchase_detail(&mut ctx, id).await?;
    ctx.audit("purchase.created", "purchase", Some(id), NONE, Some(&serde_json::json!({
        "number": d.purchase.number, "supplier": d.purchase.supplier_name, "total_cents": t.total_cents,
        "items": d.items.len(), "nfe_key": n.key, "nfe_total_cents": n.total_cents
    })))
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

// ---- Avisos diários ----

/// Lotes vencendo/vencidos e produtos abaixo do mínimo: avisa quem cuida do
/// estoque uma vez por situação.
pub async fn alerts(tx: &mut TenantTx) -> ApiResult<usize> {
    let today = today(tx).await?;
    let keepers = repo::stock_keepers(tx).await?;
    let mut sent = 0;
    for l in stock::lots(tx, None).await? {
        let Some(exp) = l.expires_on else { continue };
        let state = dom::expiry_state(exp, today, WARN_DAYS);
        if state == ExpiryState::Ok {
            continue;
        }
        let stage = if state == ExpiryState::Expired {
            "expired"
        } else {
            "soon"
        };
        let key = format!(
            "lot:{}:{}:{}:{}:{stage}",
            l.unit_id, l.product_id, l.lot, exp
        );
        if !repo::claim_alert(tx, &key).await? {
            continue;
        }
        let days = (exp - today).whole_days();
        let lot = if l.lot.is_empty() {
            String::new()
        } else {
            format!(" (lote {})", l.lot)
        };
        let title = if state == ExpiryState::Expired {
            format!("{}{lot} venceu", l.product_name)
        } else {
            format!(
                "{}{lot} vence em {days} dia{}",
                l.product_name,
                if days == 1 { "" } else { "s" }
            )
        };
        let body = format!(
            "{} em estoque. {}",
            dom::qty_label(l.qty_milli, &l.measure),
            if state == ExpiryState::Expired {
                "Está bloqueado para uso: dê baixa como perda."
            } else {
                "Use este lote primeiro."
            }
        );
        notify_users(
            tx,
            &keepers,
            NotificationEvent::LotExpiring,
            &title,
            &body,
            "/estoque?visao=validades",
        )
        .await?;
        sent += 1;
    }
    for (product, name, low) in repo::low_stock(tx).await? {
        let key = format!("low:{product}");
        if !low {
            repo::release_alert(tx, &key).await?;
            continue;
        }
        if repo::claim_alert(tx, &key).await? {
            notify_users(
                tx,
                &keepers,
                NotificationEvent::LowStock,
                &format!("{name} abaixo do mínimo"),
                "Hora de comprar.",
                &format!("/estoque?filtro=low&id={product}"),
            )
            .await?;
            sent += 1;
        }
    }
    sent += super::restock::alerts(tx, today, &keepers).await?;
    Ok(sent)
}

/// Rotina: avisos de estoque de todos os salões.
pub async fn alerts_all(pool: &mayas_db::PgPool) -> Result<usize, ApiError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += alerts(&mut tx).await?;
        tx.commit().await?;
    }
    Ok(n)
}
