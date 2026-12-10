//! App Recepção (V2): dados do recibo para a impressora térmica e registro
//! de abertura avulsa da gaveta. Impressora, gaveta e maquininha ficam no
//! agente local (`mayas-devices`); o servidor só entrega e audita.

use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::{cash, orders as repo, tenants, units};
use mayas_devices::receipt::{Receipt, ReceiptItem, ReceiptPayment};
use mayas_domain::access::{Action, Module};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct PrintJob {
    /// Documento pronto para o agente (`POST /print/receipt` em 127.0.0.1:17777).
    #[schema(value_type = Object)]
    pub receipt: Receipt,
    /// Teve pagamento em dinheiro (a gaveta abre se o agente estiver configurado assim).
    pub paid_cash: bool,
}

fn address_line(a: &serde_json::Value) -> Option<String> {
    let g = |k: &str| {
        a.get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let street = match (g("street"), g("number")) {
        (Some(s), Some(n)) => Some(format!("{s}, {n}")),
        (Some(s), None) => Some(s.to_string()),
        _ => None,
    };
    let city = match (g("city"), g("state")) {
        (Some(c), Some(u)) => Some(format!("{c}/{u}")),
        (Some(c), None) => Some(c.to_string()),
        _ => None,
    };
    let parts: Vec<String> = [street, g("district").map(str::to_string), city]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| parts.join(" - "))
}

fn card_line(p: &repo::OrderPayment) -> Option<String> {
    if p.card_nsu.is_none() && p.card_brand.is_none() {
        return None;
    }
    let mut s = Vec::new();
    if let Some(b) = &p.card_brand {
        s.push(b.clone());
    }
    if let Some(l) = &p.card_last4 {
        s.push(format!("final {l}"));
    }
    if let Some(n) = &p.card_nsu {
        s.push(format!("NSU {n}"));
    }
    if let Some(a) = &p.card_auth {
        s.push(format!("Aut. {a}"));
    }
    Some(s.join(" "))
}

#[utoipa::path(get, path = "/api/orders/{id}/print", tag = "orders",
    responses((status = 200, body = PrintJob), (status = 409, description = "Comanda não faturada")))]
pub async fn order_print(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<PrintJob>> {
    ctx.require(Module::Sales, Action::Access)?;
    let o = super::orders::load_visible(&mut ctx, id).await?;
    if o.status != "billed" {
        return Err(ApiError::rule("O recibo sai depois de faturar."));
    }
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let company = tenants::company(&mut ctx.tx).await?;
    let unit = units::get(&mut ctx.tx, o.unit_id.into()).await?;
    let multi = units::list(&mut ctx.tx).await?.len() > 1;
    let items = repo::items(&mut ctx.tx, id).await?;
    let pays: Vec<_> = repo::payments(&mut ctx.tx, id)
        .await?
        .into_iter()
        .filter(|p| p.voided_at.is_none())
        .collect();
    let link = super::orders::receipt_url(&mut ctx, id).await?;
    let s = &company.settings;
    let unit_address = unit
        .as_ref()
        .and_then(|u| address_line(&u.address))
        .or_else(|| address_line(&s.address.0));
    let receipt = Receipt {
        salon: s.name.clone(),
        unit_name: unit.as_ref().filter(|_| multi).map(|u| u.name.clone()),
        unit_address,
        unit_phone: unit
            .as_ref()
            .and_then(|u| u.phone.clone())
            .or_else(|| s.phone.clone()),
        document: s.document.as_ref().map(|d| format!("CNPJ/CPF {d}")),
        number: o.number,
        billed_at: repo::billed_local(&mut ctx.tx, id, &tz)
            .await?
            .unwrap_or_default(),
        client: o.client_name.clone(),
        operator: o.billed_by_name.clone(),
        items: items
            .iter()
            .map(|i| ReceiptItem {
                description: i.description.clone(),
                professional: i.professional_name.clone(),
                qty_milli: i.qty_milli,
                net_cents: i.net_cents,
            })
            .collect(),
        subtotal_cents: o.subtotal_cents,
        discount_cents: o.subtotal_cents - o.total_cents,
        tip_cents: o.tip_cents,
        total_cents: o.total_cents,
        change_cents: o.change_cents,
        debt_cents: o.debt_cents,
        payments: pays
            .iter()
            .filter(|p| p.kind != "debt")
            .map(|p| ReceiptPayment {
                label: match p.kind.as_str() {
                    "method" if p.installments > 1 => format!(
                        "{} ({}x)",
                        p.method_name.clone().unwrap_or_default(),
                        p.installments
                    ),
                    "method" => p.method_name.clone().unwrap_or_default(),
                    "credit" => "Crédito da cliente".into(),
                    "cashback" => "Cashback".into(),
                    k => k.to_owned(),
                },
                amount_cents: p.amount_cents,
                card: card_line(p),
            })
            .collect(),
        link: Some(link),
        footer: Some("Obrigada pela visita!".into()),
    };
    let paid_cash = pays
        .iter()
        .any(|p| p.method_kind.as_deref() == Some("cash"));
    ctx.audit(
        "order.receipt_printed",
        "order",
        Some(id),
        NONE,
        Some(&json!({"number": o.number})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(PrintJob { receipt, paid_cash }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DrawerInput {
    /// Motivo de abrir sem venda (troco, conferência...).
    pub reason: String,
}

/// Registra a abertura avulsa da gaveta (o agente só abre depois disto).
#[utoipa::path(post, path = "/api/cash/drawer", tag = "cash", request_body = DrawerInput,
    responses((status = 204), (status = 400)))]
pub async fn drawer(mut ctx: Ctx, Json(i): Json<DrawerInput>) -> ApiResult<StatusCode> {
    ctx.require(Module::Cash, Action::Access)?;
    let reason: String = i.reason.trim().chars().take(200).collect();
    if reason.chars().count() < 3 {
        return Err(ApiError::invalid(
            "reason",
            "Diga por que vai abrir a gaveta.",
        ));
    }
    let session = cash::open_of(&mut ctx.tx, ctx.user.id.into_uuid()).await?;
    let unit = ctx.unit().await?;
    ctx.audit(
        "cash.drawer_opened",
        "cash_session",
        session,
        NONE,
        Some(&json!({"reason": reason, "unit_id": unit})),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
