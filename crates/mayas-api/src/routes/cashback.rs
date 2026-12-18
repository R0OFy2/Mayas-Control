//! Cashback por item (MK-10): regras do programa, percentual por serviço
//! ou produto e números do mês. O cashback é gerado e usado no faturamento
//! da comanda (`orders::bill_inner`).

use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::cashback::{self as repo, Item, Summary};
use mayas_domain::access::{Action, Module};
use mayas_domain::cashback::{MAX_RATE_BP, Settings};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::Ctx;
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct CashbackView {
    #[schema(value_type = Object)]
    pub settings: Settings,
    pub summary: Summary,
    pub items: Vec<Item>,
    pub can_edit: bool,
}

async fn view(ctx: &mut Ctx) -> ApiResult<CashbackView> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let month = Date::from_calendar_date(today.year(), today.month(), 1).unwrap_or(today);
    Ok(CashbackView {
        settings: repo::settings(&mut ctx.tx).await?,
        summary: repo::summary(&mut ctx.tx, today, month).await?,
        items: repo::items(&mut ctx.tx).await?,
        can_edit: ctx.can(Module::Marketing, Action::Edit),
    })
}

#[utoipa::path(get, path = "/api/cashback", tag = "marketing",
    responses((status = 200, body = CashbackView)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<CashbackView>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(put, path = "/api/cashback", tag = "marketing", request_body = Object,
    responses((status = 200, body = CashbackView), (status = 400)))]
pub async fn put(mut ctx: Ctx, Json(s): Json<Settings>) -> ApiResult<Json<CashbackView>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    s.check().map_err(|e| {
        let field = match e {
            mayas_domain::cashback::CashbackError::Rate => "default_bp",
            mayas_domain::cashback::CashbackError::Validity => "validity_days",
            mayas_domain::cashback::CashbackError::MaxUse => "max_use_bp",
            _ => "min_order_cents",
        };
        ApiError::invalid(field, e.to_string())
    })?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit("cashback.settings", "tenant", None, Some(&before), Some(&s))
        .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RateInput {
    /// Percentual próprio em pontos-base (500 = 5%); vazio volta ao padrão.
    pub cashback_bp: Option<i32>,
}

#[utoipa::path(put, path = "/api/cashback/items/{kind}/{id}", tag = "marketing", request_body = RateInput,
    responses((status = 200, body = Item), (status = 404)))]
pub async fn set_rate(
    mut ctx: Ctx,
    Path((kind, id)): Path<(String, Uuid)>,
    Json(i): Json<RateInput>,
) -> ApiResult<Json<Item>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    if !matches!(kind.as_str(), "service" | "product") {
        return Err(ApiError::NotFound);
    }
    if i.cashback_bp
        .is_some_and(|b| b < 0 || b > i32::try_from(MAX_RATE_BP).unwrap_or(5000))
    {
        return Err(ApiError::invalid(
            "cashback_bp",
            "O percentual vai de 0% a 50%.",
        ));
    }
    let (name, before) = repo::set_rate(&mut ctx.tx, &kind, id, i.cashback_bp)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "cashback.item_rate",
        &kind,
        Some(id),
        Some(&serde_json::json!({"name": name, "cashback_bp": before})),
        Some(&serde_json::json!({"cashback_bp": i.cashback_bp})),
    )
    .await?;
    let item = repo::items(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|x| x.id == id)
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(item))
}
