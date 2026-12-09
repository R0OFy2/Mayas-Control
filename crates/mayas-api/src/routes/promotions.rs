//! Promoções e cupons (MK-08): cadastro com período, dias da semana,
//! serviços e produtos, limites de uso e regra de comissão. A aplicação
//! acontece na comanda (`orders`).

use axum::http::StatusCode;
use mayas_db::repo::catalog;
use mayas_db::repo::promotions::{self as repo, Fields, Promotion, Target};
use mayas_domain::access::{Action, Module};
use mayas_domain::promo::{self as dom, Discount, Promo};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct PromotionDetail {
    #[serde(flatten)]
    pub promotion: Promotion,
    pub targets: Vec<Target>,
}

#[utoipa::path(get, path = "/api/promotions", tag = "marketing",
    responses((status = 200, body = [PromotionDetail])))]
pub async fn list(mut ctx: Ctx) -> ApiResult<Json<Vec<PromotionDetail>>> {
    if !ctx.can(Module::Marketing, Action::Access) {
        ctx.require(Module::Sales, Action::Access)?;
    }
    let list = repo::list(&mut ctx.tx).await?;
    let mut out = Vec::with_capacity(list.len());
    for p in list {
        let targets = repo::targets(&mut ctx.tx, p.id).await?;
        out.push(PromotionDetail {
            promotion: p,
            targets,
        });
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PromotionInput {
    pub name: String,
    /// Preencha para virar cupom.
    pub code: Option<String>,
    /// `percent` ou `fixed`.
    pub discount_kind: String,
    #[serde(default)]
    pub discount_bp: i32,
    #[serde(default)]
    pub discount_cents: i64,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub starts_on: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub ends_on: Option<Date>,
    #[serde(default = "all_days")]
    pub weekdays: i32,
    #[serde(default)]
    pub applies_all: bool,
    #[serde(default)]
    pub commission_full_price: bool,
    pub max_uses: Option<i32>,
    pub max_per_client: Option<i32>,
    #[serde(default)]
    pub min_order_cents: i64,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub targets: Vec<Target>,
    pub version: Option<i64>,
}
const fn all_days() -> i32 {
    dom::ALL_DAYS
}
const fn yes() -> bool {
    true
}

async fn check(ctx: &mut Ctx, id: Option<Uuid>, i: &PromotionInput) -> ApiResult<Option<String>> {
    let code = i
        .code
        .as_deref()
        .map(dom::normalize_code)
        .filter(|c| !c.is_empty());
    let discount = match i.discount_kind.as_str() {
        "percent" => Discount::Percent { bp: i.discount_bp },
        "fixed" => Discount::Fixed {
            cents: i.discount_cents,
        },
        _ => {
            return Err(ApiError::invalid(
                "discount_kind",
                "Tipo de desconto inválido.",
            ));
        }
    };
    let rules = Promo {
        active: i.active,
        discount,
        starts_on: i.starts_on,
        ends_on: i.ends_on,
        weekdays: i.weekdays,
        max_uses: i.max_uses,
        max_per_client: i.max_per_client,
        min_order_cents: i.min_order_cents,
    };
    dom::validate(
        &i.name,
        code.as_deref(),
        &rules,
        i.applies_all,
        i.targets.len(),
    )
    .map_err(|e| {
        let field = match e {
            dom::PromoError::Name => "name",
            dom::PromoError::Percent | dom::PromoError::Fixed => "discount",
            dom::PromoError::Period => "ends_on",
            dom::PromoError::Weekdays => "weekdays",
            dom::PromoError::Targets => "targets",
            dom::PromoError::Code => "code",
            _ => "max_uses",
        };
        ApiError::invalid(field, e.to_string())
    })?;
    for t in &i.targets {
        let ok = match (t.service_id, t.product_id) {
            (Some(s), None) => catalog::service(&mut ctx.tx, s).await?.is_some(),
            (None, Some(p)) => catalog::product(&mut ctx.tx, p).await?.is_some(),
            _ => false,
        };
        if !ok {
            return Err(ApiError::invalid(
                "targets",
                "Serviço ou produto não encontrado.",
            ));
        }
    }
    if let Some(c) = &code
        && i.active
        && repo::code_taken(&mut ctx.tx, c, id).await?
    {
        return Err(ApiError::invalid(
            "code",
            "Já existe um cupom ativo com esse código.",
        ));
    }
    Ok(code)
}

fn fields<'a>(i: &'a PromotionInput, code: Option<&'a str>) -> Fields<'a> {
    Fields {
        name: i.name.trim(),
        code,
        discount_kind: &i.discount_kind,
        discount_bp: if i.discount_kind == "percent" {
            i.discount_bp
        } else {
            0
        },
        discount_cents: if i.discount_kind == "fixed" {
            i.discount_cents
        } else {
            0
        },
        starts_on: i.starts_on,
        ends_on: i.ends_on,
        weekdays: i.weekdays,
        applies_all: i.applies_all,
        commission_full_price: i.commission_full_price,
        max_uses: i.max_uses,
        max_per_client: i.max_per_client,
        min_order_cents: i.min_order_cents,
        active: i.active,
    }
}

#[utoipa::path(post, path = "/api/promotions", tag = "marketing", request_body = PromotionInput,
    responses((status = 201, body = PromotionDetail)))]
pub async fn create(
    mut ctx: Ctx,
    Json(i): Json<PromotionInput>,
) -> ApiResult<(StatusCode, Json<PromotionDetail>)> {
    ctx.require(Module::Marketing, Action::Create)?;
    let code = check(&mut ctx, None, &i).await?;
    let id = Uuid::now_v7();
    let targets = if i.applies_all {
        &[][..]
    } else {
        &i.targets[..]
    };
    repo::insert(
        &mut ctx.tx,
        id,
        &fields(&i, code.as_deref()),
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    repo::replace_targets(&mut ctx.tx, id, targets).await?;
    let d = load(&mut ctx, id).await?;
    ctx.audit(
        "promotion.created",
        "promotion",
        Some(id),
        NONE,
        Some(&serde_json::to_value(&d).unwrap_or_default()),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

async fn load(ctx: &mut Ctx, id: Uuid) -> ApiResult<PromotionDetail> {
    let promotion = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let targets = repo::targets(&mut ctx.tx, id).await?;
    Ok(PromotionDetail { promotion, targets })
}

#[utoipa::path(put, path = "/api/promotions/{id}", tag = "marketing", request_body = PromotionInput,
    responses((status = 200, body = PromotionDetail), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<PromotionInput>,
) -> ApiResult<Json<PromotionDetail>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let before = load(&mut ctx, id).await?;
    let code = check(&mut ctx, Some(id), &i).await?;
    let targets = if i.applies_all {
        &[][..]
    } else {
        &i.targets[..]
    };
    repo::update(&mut ctx.tx, id, &fields(&i, code.as_deref()), i.version).await?;
    repo::replace_targets(&mut ctx.tx, id, targets).await?;
    let d = load(&mut ctx, id).await?;
    ctx.audit(
        "promotion.updated",
        "promotion",
        Some(id),
        Some(&serde_json::to_value(&before).unwrap_or_default()),
        Some(&serde_json::to_value(&d).unwrap_or_default()),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(d))
}
