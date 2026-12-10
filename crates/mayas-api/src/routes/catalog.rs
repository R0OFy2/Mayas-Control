//! Catálogo (SV-01 a SV-08): serviços, produtos, categorias, marcas e recursos.

use std::collections::HashSet;

use axum::extract::Multipart;
use axum::http::StatusCode;
use mayas_db::DbError;
use mayas_db::repo::catalog::{
    self as repo, Brand, CatalogFilter, Category, Product, ProductFields, Resource, ResourceFields,
    Service, ServiceFields, ServicePro, ServiceProduct,
};
use mayas_domain::access::{Action, Module};
use mayas_domain::catalog::{
    self as dom, Commission, Effective, Fiscal, Margin, Measure, PriceType, ProfessionalOverride,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::storage::{self, Storage};
use crate::{ApiError, ApiResult};

/// Nome repetido vira erro de campo, não "alterado por outra pessoa".
fn dup_name(e: DbError, what: &'static str) -> ApiError {
    match e {
        DbError::Conflict => ApiError::invalid("name", format!("Já existe {what} com esse nome.")),
        other => other.into(),
    }
}

fn clean_name(name: &str, max: usize) -> ApiResult<String> {
    let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.is_empty() || n.chars().count() > max {
        return Err(ApiError::invalid("name", "Informe o nome."));
    }
    Ok(n)
}

fn clean_fiscal(v: &serde_json::Value) -> ApiResult<serde_json::Value> {
    if v.is_null() {
        return Ok(serde_json::json!({}));
    }
    let f: Fiscal = serde_json::from_value(v.clone())
        .map_err(|_| ApiError::invalid("fiscal", "Dados fiscais inválidos."))?;
    let f = f.normalized();
    f.validate()
        .map_err(|e| ApiError::invalid(e.field, e.message))?;
    serde_json::to_value(f).map_err(|_| ApiError::Internal)
}

async fn check_category(ctx: &mut Ctx, id: Option<Uuid>, kind: &str) -> ApiResult<()> {
    if let Some(id) = id {
        let ok = repo::categories(&mut ctx.tx, Some(kind))
            .await?
            .iter()
            .any(|c| c.id == id);
        if !ok {
            return Err(ApiError::invalid("category_id", "Categoria inválida."));
        }
    }
    Ok(())
}

// ---- Categorias ----

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KindQuery {
    /// `service` ou `product`.
    pub kind: Option<String>,
}

#[utoipa::path(get, path = "/api/catalog/categories", tag = "catalog", params(KindQuery),
    responses((status = 200, body = [Category])))]
pub async fn list_categories(
    mut ctx: Ctx,
    Query(q): Query<KindQuery>,
) -> ApiResult<Json<Vec<Category>>> {
    ctx.require(Module::Catalog, Action::Access)?;
    Ok(Json(
        repo::categories(&mut ctx.tx, q.kind.as_deref()).await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CategoryInput {
    pub id: Option<Uuid>,
    pub kind: Option<String>,
    pub name: String,
    pub color: Option<String>,
    #[serde(default)]
    pub sort_order: i32,
}

#[utoipa::path(post, path = "/api/catalog/categories", tag = "catalog", request_body = CategoryInput,
    responses((status = 201, body = [Category])))]
pub async fn create_category(
    mut ctx: Ctx,
    Json(i): Json<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Vec<Category>>)> {
    ctx.require(Module::Catalog, Action::Create)?;
    let kind = i.kind.as_deref().unwrap_or("service");
    if !["service", "product"].contains(&kind) {
        return Err(ApiError::invalid("kind", "Tipo inválido."));
    }
    let name = clean_name(&i.name, 80)?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    repo::create_category(
        &mut ctx.tx,
        id,
        kind,
        &name,
        i.color.as_deref(),
        i.sort_order,
    )
    .await
    .map_err(|e| dup_name(e, "uma categoria"))?;
    ctx.audit(
        "catalog.category_created",
        "catalog_category",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name, "kind": kind})),
    )
    .await?;
    let list = repo::categories(&mut ctx.tx, None).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(put, path = "/api/catalog/categories/{id}", tag = "catalog", request_body = CategoryInput,
    responses((status = 200, body = [Category])))]
pub async fn update_category(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CategoryInput>,
) -> ApiResult<Json<Vec<Category>>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    let name = clean_name(&i.name, 80)?;
    repo::update_category(&mut ctx.tx, id, &name, i.color.as_deref(), i.sort_order)
        .await
        .map_err(|e| dup_name(e, "uma categoria"))?;
    ctx.audit(
        "catalog.category_updated",
        "catalog_category",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name})),
    )
    .await?;
    let list = repo::categories(&mut ctx.tx, None).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/api/catalog/categories/{id}", tag = "catalog", responses((status = 204)))]
pub async fn delete_category(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Catalog, Action::Delete)?;
    repo::delete_category(&mut ctx.tx, id).await?;
    ctx.audit(
        "catalog.category_deleted",
        "catalog_category",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Marcas ----

#[utoipa::path(get, path = "/api/catalog/brands", tag = "catalog", responses((status = 200, body = [Brand])))]
pub async fn list_brands(mut ctx: Ctx) -> ApiResult<Json<Vec<Brand>>> {
    ctx.require(Module::Catalog, Action::Access)?;
    Ok(Json(repo::brands(&mut ctx.tx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NameInput {
    pub name: String,
}

/// Cria a marca (ou devolve a existente com o mesmo nome).
#[utoipa::path(post, path = "/api/catalog/brands", tag = "catalog", request_body = NameInput,
    responses((status = 201, body = [Brand])))]
pub async fn create_brand(
    mut ctx: Ctx,
    Json(i): Json<NameInput>,
) -> ApiResult<(StatusCode, Json<Vec<Brand>>)> {
    ctx.require(Module::Catalog, Action::Create)?;
    let name = clean_name(&i.name, 80)?;
    let id = repo::brand_by_name(&mut ctx.tx, &name).await?;
    ctx.audit(
        "catalog.brand_created",
        "brand",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name})),
    )
    .await?;
    let list = repo::brands(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(delete, path = "/api/catalog/brands/{id}", tag = "catalog", responses((status = 204)))]
pub async fn delete_brand(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Catalog, Action::Delete)?;
    repo::delete_brand(&mut ctx.tx, id).await?;
    ctx.audit("catalog.brand_deleted", "brand", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Recursos ----

#[utoipa::path(get, path = "/api/catalog/resources", tag = "catalog", responses((status = 200, body = [Resource])))]
pub async fn list_resources(mut ctx: Ctx) -> ApiResult<Json<Vec<Resource>>> {
    ctx.require(Module::Catalog, Action::Access)?;
    Ok(Json(repo::resources(&mut ctx.tx).await?))
}

fn check_resource(f: &ResourceFields) -> ApiResult<()> {
    clean_name(&f.name, 80)?;
    if !["station", "room", "equipment"].contains(&f.kind.as_str()) {
        return Err(ApiError::invalid("kind", "Tipo inválido."));
    }
    if !(1..=100).contains(&f.quantity) {
        return Err(ApiError::invalid("quantity", "Quantidade entre 1 e 100."));
    }
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResourceInput {
    pub id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: ResourceFields,
}

#[utoipa::path(post, path = "/api/catalog/resources", tag = "catalog", request_body = ResourceInput,
    responses((status = 201, body = [Resource])))]
pub async fn create_resource(
    mut ctx: Ctx,
    Json(i): Json<ResourceInput>,
) -> ApiResult<(StatusCode, Json<Vec<Resource>>)> {
    ctx.require(Module::Catalog, Action::Create)?;
    check_resource(&i.fields)?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    repo::save_resource(&mut ctx.tx, id, &i.fields, true).await?;
    ctx.audit(
        "catalog.resource_created",
        "resource",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": i.fields.name})),
    )
    .await?;
    let list = repo::resources(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(put, path = "/api/catalog/resources/{id}", tag = "catalog", request_body = ResourceInput,
    responses((status = 200, body = [Resource])))]
pub async fn update_resource(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ResourceInput>,
) -> ApiResult<Json<Vec<Resource>>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    check_resource(&i.fields)?;
    repo::save_resource(&mut ctx.tx, id, &i.fields, false).await?;
    ctx.audit(
        "catalog.resource_updated",
        "resource",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": i.fields.name})),
    )
    .await?;
    let list = repo::resources(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/api/catalog/resources/{id}", tag = "catalog", responses((status = 204)))]
pub async fn delete_resource(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Catalog, Action::Delete)?;
    repo::delete_resource(&mut ctx.tx, id).await?;
    ctx.audit("catalog.resource_deleted", "resource", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Serviços ----

/// Quem não edita o catálogo (ex.: profissional) não vê custo, comissão e
/// dados fiscais.
fn redact_service(s: &mut Service) {
    s.additional_cost_cents = 0;
    s.commission_bp = 0;
    s.commission_cents = 0;
    s.products_cost_cents = 0;
    s.fiscal = sqlx::types::Json(serde_json::json!({}));
}

pub(crate) fn clean_service(mut f: ServiceFields) -> ApiResult<ServiceFields> {
    f.name = clean_name(&f.name, 120)?;
    if f.price_type.is_empty() {
        f.price_type = "fixed".into();
    }
    PriceType::parse(&f.price_type)
        .ok_or_else(|| ApiError::invalid("price_type", "Tipo de preço inválido."))?;
    if f.price_cents < 0 {
        return Err(ApiError::invalid(
            "price_cents",
            "Preço não pode ser negativo.",
        ));
    }
    if f.additional_cost_cents < 0 {
        return Err(ApiError::invalid(
            "additional_cost_cents",
            "Custo não pode ser negativo.",
        ));
    }
    if f.duration_min == 0 {
        f.duration_min = 30;
    }
    if !dom::valid_duration(f.duration_min) {
        return Err(ApiError::invalid(
            "duration_min",
            "Duração em múltiplos de 5 minutos, até 12 horas.",
        ));
    }
    if f.processing_min < 0
        || f.processing_offset_min < 0
        || f.processing_min % 5 != 0
        || f.processing_offset_min % 5 != 0
        || f.processing_offset_min + f.processing_min > f.duration_min
    {
        return Err(ApiError::invalid(
            "processing_min",
            "A pausa precisa caber dentro da duração, em múltiplos de 5 minutos.",
        ));
    }
    if f.commission_kind.is_empty() {
        f.commission_kind = "percent".into();
    }
    match f.commission_kind.as_str() {
        "percent" if (0..=10_000).contains(&f.commission_bp) => f.commission_cents = 0,
        "fixed" if f.commission_cents >= 0 => f.commission_bp = 0,
        _ => return Err(ApiError::invalid("commission_bp", "Comissão inválida.")),
    }
    if let Some(d) = f.return_days
        && !(1..=730).contains(&d)
    {
        return Err(ApiError::invalid(
            "return_days",
            "Retorno entre 1 e 730 dias.",
        ));
    }
    f.fiscal = clean_fiscal(&f.fiscal)?;
    f.description = f.description.trim().to_owned();
    Ok(f)
}

fn commission_of(s: &Service) -> Commission {
    if s.commission_kind == "fixed" {
        Commission::Fixed {
            cents: s.commission_cents,
        }
    } else {
        Commission::Percent {
            bp: s.commission_bp,
        }
    }
}

#[utoipa::path(get, path = "/api/catalog/services", tag = "catalog", params(CatalogFilter),
    responses((status = 200, body = [Service])))]
pub async fn list_services(
    mut ctx: Ctx,
    Query(f): Query<CatalogFilter>,
) -> ApiResult<Json<Vec<Service>>> {
    ctx.require(Module::Catalog, Action::Access)?;
    let mut list = repo::services(&mut ctx.tx, &f).await?;
    if !ctx.can(Module::Catalog, Action::Edit) {
        list.iter_mut().for_each(redact_service);
    }
    Ok(Json(list))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProEffective {
    #[serde(flatten)]
    pub pro: ServicePro,
    #[schema(value_type = Object)]
    pub effective: Effective,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceDetail {
    #[serde(flatten)]
    pub service: Service,
    pub public_price: String,
    pub professionals: Vec<ProEffective>,
    pub products: Vec<ServiceProduct>,
    pub resource_ids: Vec<Uuid>,
    #[schema(value_type = Option<Object>)]
    pub margin: Option<Margin>,
    /// Preço mínimo para deixar a margem-alvo (SV-07); só para quem vê custos.
    pub min_price_cents: Option<i64>,
    pub target_margin_bp: i32,
}

async fn service_detail(
    ctx: &mut Ctx,
    id: Uuid,
    fee_bp: i32,
    target_bp: i32,
) -> ApiResult<ServiceDetail> {
    let mut service = repo::service(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let base = Effective {
        price_cents: service.price_cents,
        duration_min: service.duration_min,
        additional_cost_cents: service.additional_cost_cents,
        bookable_online: service.bookable_online,
    };
    let professionals = repo::service_pros(&mut ctx.tx, id)
        .await?
        .into_iter()
        .map(|p| {
            let o = ProfessionalOverride {
                price_cents: p.price_cents,
                duration_min: p.duration_min,
                additional_cost_cents: p.additional_cost_cents,
                bookable_online: p.bookable_online,
            };
            ProEffective {
                effective: base.with(Some(&o)),
                pro: p,
            }
        })
        .collect();
    let products = repo::service_products(&mut ctx.tx, id).await?;
    let resource_ids = repo::service_resources(&mut ctx.tx, id).await?;
    let price_type = PriceType::parse(&service.price_type).unwrap_or(PriceType::Fixed);
    let can_see_costs = ctx.can(Module::Catalog, Action::Edit);
    let margin = can_see_costs.then(|| {
        dom::margin(
            service.price_cents,
            service.products_cost_cents,
            service.additional_cost_cents,
            commission_of(&service),
            service.commission_deducts_cost,
            fee_bp,
        )
    });
    let min_price_cents = if can_see_costs {
        dom::suggested_min_price(
            service.products_cost_cents + service.additional_cost_cents,
            commission_of(&service),
            service.commission_deducts_cost,
            fee_bp,
            target_bp,
        )
    } else {
        None
    };
    let mut products = products;
    if !can_see_costs {
        redact_service(&mut service);
        products.iter_mut().for_each(|p| p.cost_cents = 0);
    }
    Ok(ServiceDetail {
        public_price: price_type.public_label(service.price_cents),
        service,
        professionals,
        products,
        resource_ids,
        margin,
        min_price_cents,
        target_margin_bp: target_bp,
    })
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FeeQuery {
    /// Taxa média do meio de pagamento para simular a margem, em pontos-base.
    pub fee_bp: Option<i32>,
    /// Margem desejada para sugerir o preço mínimo, em pontos-base (padrão 30%).
    pub target_bp: Option<i32>,
}

/// Serviço com personalização por profissional, produtos consumidos e margem.
#[utoipa::path(get, path = "/api/catalog/services/{id}", tag = "catalog", params(FeeQuery),
    responses((status = 200, body = ServiceDetail), (status = 404)))]
pub async fn get_service(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Query(q): Query<FeeQuery>,
) -> ApiResult<Json<ServiceDetail>> {
    ctx.require(Module::Catalog, Action::Access)?;
    let fee = q.fee_bp.unwrap_or(0).clamp(0, 2_000);
    let target = q.target_bp.unwrap_or(3_000).clamp(0, 9_000);
    Ok(Json(service_detail(&mut ctx, id, fee, target).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProductUse {
    pub product_id: Uuid,
    pub qty_milli: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ServiceInput {
    pub id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: ServiceFields,
    pub version: Option<i64>,
    /// Quando presente, substitui a personalização por profissional.
    pub professionals: Option<Vec<ServicePro>>,
    /// Quando presente, substitui os produtos consumidos.
    pub products: Option<Vec<ProductUse>>,
    /// Quando presente, substitui os recursos exigidos.
    pub resource_ids: Option<Vec<Uuid>>,
}

async fn save_links(ctx: &mut Ctx, id: Uuid, i: &ServiceInput) -> ApiResult<()> {
    if let Some(pros) = &i.professionals {
        for p in pros {
            if p.price_cents.is_some_and(|v| v < 0)
                || p.additional_cost_cents.is_some_and(|v| v < 0)
            {
                return Err(ApiError::invalid(
                    "professionals",
                    "Valores não podem ser negativos.",
                ));
            }
            if p.duration_min.is_some_and(|d| !dom::valid_duration(d)) {
                return Err(ApiError::invalid(
                    "professionals",
                    "Duração em múltiplos de 5 minutos.",
                ));
            }
            if p.commission_bp.is_some_and(|b| !(0..=10_000).contains(&b)) {
                return Err(ApiError::invalid(
                    "professionals",
                    "Comissão entre 0% e 100%.",
                ));
            }
        }
        repo::set_service_pros(&mut ctx.tx, id, pros).await?;
    }
    if let Some(products) = &i.products {
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for p in products {
            if p.qty_milli <= 0 {
                return Err(ApiError::invalid(
                    "products",
                    "Informe a quantidade de cada produto.",
                ));
            }
            if !seen.insert(p.product_id) {
                return Err(ApiError::invalid("products", "Produto repetido na lista."));
            }
            rows.push((p.product_id, p.qty_milli));
        }
        repo::set_service_products(&mut ctx.tx, id, &rows).await?;
    }
    if let Some(r) = &i.resource_ids {
        let mut r = r.clone();
        r.sort();
        r.dedup();
        repo::set_service_resources(&mut ctx.tx, id, &r).await?;
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/catalog/services", tag = "catalog", request_body = ServiceInput,
    responses((status = 201, body = ServiceDetail)))]
pub async fn create_service(
    mut ctx: Ctx,
    Json(i): Json<ServiceInput>,
) -> ApiResult<(StatusCode, Json<ServiceDetail>)> {
    ctx.require(Module::Catalog, Action::Create)?;
    let f = clean_service(i.fields.clone())?;
    check_category(&mut ctx, f.category_id, "service").await?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    let s = repo::create_service(&mut ctx.tx, id, &f).await?;
    save_links(&mut ctx, id, &i).await?;
    ctx.audit(
        "catalog.service_created",
        "service",
        Some(id),
        NONE,
        Some(&s),
    )
    .await?;
    mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "services").await?;
    let d = service_detail(&mut ctx, id, 0, 3_000).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(put, path = "/api/catalog/services/{id}", tag = "catalog", request_body = ServiceInput,
    responses((status = 200, body = ServiceDetail), (status = 409)))]
pub async fn update_service(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ServiceInput>,
) -> ApiResult<Json<ServiceDetail>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    let before = repo::service(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let f = clean_service(i.fields.clone())?;
    check_category(&mut ctx, f.category_id, "service").await?;
    let after =
        repo::update_service(&mut ctx.tx, id, &f, i.version.unwrap_or(before.version)).await?;
    save_links(&mut ctx, id, &i).await?;
    ctx.audit(
        "catalog.service_updated",
        "service",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    let d = service_detail(&mut ctx, id, 0, 3_000).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/catalog/services/{id}", tag = "catalog", responses((status = 204)))]
pub async fn delete_service(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Catalog, Action::Delete)?;
    let before = repo::service(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::delete_service(&mut ctx.tx, id).await?;
    ctx.audit(
        "catalog.service_deleted",
        "service",
        Some(id),
        Some(&before),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Produtos ----

fn redact_product(p: &mut Product) {
    p.cost_cents = 0;
    p.commission_bp = 0;
    p.fiscal = sqlx::types::Json(serde_json::json!({}));
}

pub(crate) fn clean_product(mut f: ProductFields) -> ApiResult<ProductFields> {
    f.name = clean_name(&f.name, 120)?;
    if f.measure.is_empty() {
        f.measure = "un".into();
    }
    let m = Measure::parse(&f.measure)
        .ok_or_else(|| ApiError::invalid("measure", "Unidade inválida (g, ml ou un)."))?;
    f.measure = m.as_str().into();
    if f.content_milli <= 0 {
        f.content_milli = 1000;
    }
    if m == Measure::Un && f.content_milli % 1000 != 0 {
        return Err(ApiError::invalid(
            "content_milli",
            "Produto por unidade tem conteúdo inteiro.",
        ));
    }
    if f.sale_price_cents < 0
        || f.cost_cents < 0
        || f.professional_price_cents.is_some_and(|v| v < 0)
    {
        return Err(ApiError::invalid(
            "sale_price_cents",
            "Preços não podem ser negativos.",
        ));
    }
    if f.min_stock_milli < 0 {
        return Err(ApiError::invalid(
            "min_stock_milli",
            "Estoque mínimo não pode ser negativo.",
        ));
    }
    if !(0..=10_000).contains(&f.commission_bp) {
        return Err(ApiError::invalid(
            "commission_bp",
            "Comissão entre 0% e 100%.",
        ));
    }
    if !f.sellable && !f.for_use {
        return Err(ApiError::invalid(
            "sellable",
            "Marque se o produto é para venda, para uso no salão ou ambos.",
        ));
    }
    f.barcode = f
        .barcode
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    if let Some(b) = &f.barcode {
        let numeric = b.chars().all(|c| c.is_ascii_digit());
        if !numeric || ([8, 12, 13, 14].contains(&b.len()) && !dom::valid_gtin(b)) {
            return Err(ApiError::invalid(
                "barcode",
                "Código de barras inválido (confira o dígito verificador).",
            ));
        }
    }
    f.sku = f.sku.map(|b| b.trim().to_owned()).filter(|b| !b.is_empty());
    f.fiscal = clean_fiscal(&f.fiscal)?;
    Ok(f)
}

fn product_conflict(e: DbError) -> ApiError {
    match e {
        DbError::Conflict => ApiError::invalid(
            "barcode",
            "Já existe produto com esse código de barras ou SKU.",
        ),
        other => other.into(),
    }
}

#[utoipa::path(get, path = "/api/catalog/products", tag = "catalog", params(CatalogFilter),
    responses((status = 200, body = [Product])))]
pub async fn list_products(
    mut ctx: Ctx,
    Query(f): Query<CatalogFilter>,
) -> ApiResult<Json<Vec<Product>>> {
    ctx.require(Module::Catalog, Action::Access)?;
    let mut list = repo::products(&mut ctx.tx, &f).await?;
    if !ctx.can(Module::Catalog, Action::Edit) {
        list.iter_mut().for_each(redact_product);
    }
    Ok(Json(list))
}

#[utoipa::path(get, path = "/api/catalog/products/{id}", tag = "catalog", responses((status = 200, body = Product)))]
pub async fn get_product(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Product>> {
    ctx.require(Module::Catalog, Action::Access)?;
    let mut p = repo::product(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !ctx.can(Module::Catalog, Action::Edit) {
        redact_product(&mut p);
    }
    Ok(Json(p))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProductInput {
    pub id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: ProductFields,
    pub version: Option<i64>,
    /// Nome da marca: cria se não existir (alternativa a `brand_id`).
    pub brand_name: Option<String>,
}

async fn resolve_brand(ctx: &mut Ctx, f: &mut ProductFields, name: Option<&str>) -> ApiResult<()> {
    if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty()) {
        f.brand_id = Some(repo::brand_by_name(&mut ctx.tx, n).await?);
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/catalog/products", tag = "catalog", request_body = ProductInput,
    responses((status = 201, body = Product)))]
pub async fn create_product(
    mut ctx: Ctx,
    Json(i): Json<ProductInput>,
) -> ApiResult<(StatusCode, Json<Product>)> {
    ctx.require(Module::Catalog, Action::Create)?;
    let mut f = clean_product(i.fields)?;
    check_category(&mut ctx, f.category_id, "product").await?;
    resolve_brand(&mut ctx, &mut f, i.brand_name.as_deref()).await?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    let p = repo::create_product(&mut ctx.tx, id, &f)
        .await
        .map_err(product_conflict)?;
    ctx.audit(
        "catalog.product_created",
        "product",
        Some(id),
        NONE,
        Some(&p),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(put, path = "/api/catalog/products/{id}", tag = "catalog", request_body = ProductInput,
    responses((status = 200, body = Product), (status = 409)))]
pub async fn update_product(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ProductInput>,
) -> ApiResult<Json<Product>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    let before = repo::product(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut f = clean_product(i.fields)?;
    check_category(&mut ctx, f.category_id, "product").await?;
    resolve_brand(&mut ctx, &mut f, i.brand_name.as_deref()).await?;
    let expected = i.version.unwrap_or(before.version);
    let after = match repo::update_product(&mut ctx.tx, id, &f, expected).await {
        // Conflito de versão continua conflito; unicidade vira erro de campo.
        Err(DbError::Conflict) if expected == before.version => {
            return Err(ApiError::invalid(
                "barcode",
                "Já existe produto com esse código de barras ou SKU.",
            ));
        }
        other => other?,
    };
    ctx.audit(
        "catalog.product_updated",
        "product",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(delete, path = "/api/catalog/products/{id}", tag = "catalog", responses((status = 204), (status = 409)))]
pub async fn delete_product(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Catalog, Action::Delete)?;
    let before = repo::product(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !repo::delete_product(&mut ctx.tx, id).await? {
        return Err(ApiError::rule(
            "Este produto é consumido por serviços. Tire-o dos serviços antes de excluir, ou marque como inativo.",
        ));
    }
    ctx.audit(
        "catalog.product_deleted",
        "product",
        Some(id),
        Some(&before),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Foto (serviço ou produto) ----

async fn read_image(mp: &mut Multipart) -> ApiResult<(String, String, Vec<u8>)> {
    while let Some(field) = mp
        .next_field()
        .await
        .map_err(|_| ApiError::bad("Envio inválido."))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let name = field
            .file_name()
            .unwrap_or("foto")
            .chars()
            .take(200)
            .collect::<String>();
        let ct = field.content_type().unwrap_or("").to_owned();
        if !ct.starts_with("image/") || !storage::allowed_content_type(&ct) {
            return Err(ApiError::invalid(
                "file",
                "Envie uma imagem (JPG, PNG ou WebP).",
            ));
        }
        let bytes = field
            .bytes()
            .await
            .map_err(|_| ApiError::invalid("file", "Imagem grande demais."))?;
        if bytes.len() > storage::MAX_UPLOAD {
            return Err(ApiError::invalid(
                "file",
                "Imagem grande demais (até 15 MB).",
            ));
        }
        return Ok((name, ct, bytes.to_vec()));
    }
    Err(ApiError::invalid("file", "Escolha uma imagem."))
}

async fn store_photo(
    ctx: &mut Ctx,
    owner_type: &'static str,
    owner: Uuid,
    mp: &mut Multipart,
) -> ApiResult<Uuid> {
    let (name, ct, bytes) = read_image(mp).await?;
    let fid = Uuid::now_v7();
    let key = Storage::new_key(ctx.tenant().into_uuid(), fid);
    ctx.state.storage.put(&key, &bytes).await?;
    let by = Some(ctx.user.id.into_uuid());
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    mayas_db::repo::clients::add_file(
        &mut ctx.tx,
        fid,
        owner_type,
        owner,
        "photo",
        &name,
        &ct,
        size,
        &key,
        by,
    )
    .await?;
    Ok(fid)
}

/// Foto do serviço (multipart, campo `file`). Aparece na página pública.
#[utoipa::path(post, path = "/api/catalog/services/{id}/photo", tag = "catalog", responses((status = 200, body = ServiceDetail)))]
pub async fn service_photo(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    mut mp: Multipart,
) -> ApiResult<Json<ServiceDetail>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    let s = repo::service(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let fid = store_photo(&mut ctx, "service", id, &mut mp).await?;
    let mut f: ServiceFields =
        serde_json::from_value(serde_json::to_value(&s).map_err(|_| ApiError::Internal)?)
            .map_err(|_| ApiError::Internal)?;
    f.photo_file_id = Some(fid);
    repo::update_service(&mut ctx.tx, id, &f, s.version).await?;
    ctx.audit(
        "catalog.service_photo",
        "service",
        Some(id),
        NONE,
        Some(&serde_json::json!({"file": fid})),
    )
    .await?;
    let d = service_detail(&mut ctx, id, 0, 3_000).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/catalog/products/{id}/photo", tag = "catalog", responses((status = 200, body = Product)))]
pub async fn product_photo(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    mut mp: Multipart,
) -> ApiResult<Json<Product>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    let p = repo::product(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let fid = store_photo(&mut ctx, "product", id, &mut mp).await?;
    let mut f: ProductFields =
        serde_json::from_value(serde_json::to_value(&p).map_err(|_| ApiError::Internal)?)
            .map_err(|_| ApiError::Internal)?;
    f.photo_file_id = Some(fid);
    let after = repo::update_product(&mut ctx.tx, id, &f, p.version).await?;
    ctx.audit(
        "catalog.product_photo",
        "product",
        Some(id),
        NONE,
        Some(&serde_json::json!({"file": fid})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

// ---- Edição em massa (SV-08) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct BulkInput {
    pub ids: Vec<Uuid>,
    /// Troca a categoria (null tira a categoria). Ausente = não mexe.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub category_id: Option<Option<Uuid>>,
    /// Só produtos.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub brand_id: Option<Option<Uuid>>,
    /// Só serviços: comissão percentual.
    pub commission_bp: Option<i32>,
    pub active: Option<bool>,
    /// Só serviços.
    pub bookable_online: Option<bool>,
    /// Reajuste de preço em pontos-base (1000 = +10%, -500 = -5%).
    pub price_change_bp: Option<i32>,
    /// Arredondamento do novo preço, em centavos (100 = real cheio).
    pub round_to_cents: Option<i64>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Uuid>>, D::Error> {
    Option::<Uuid>::deserialize(d).map(Some)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BulkResult {
    pub updated: u64,
}

fn check_bulk(i: &BulkInput) -> ApiResult<()> {
    if i.ids.is_empty() || i.ids.len() > 2_000 {
        return Err(ApiError::invalid("ids", "Selecione de 1 a 2000 itens."));
    }
    if i.commission_bp.is_some_and(|b| !(0..=10_000).contains(&b)) {
        return Err(ApiError::invalid(
            "commission_bp",
            "Comissão entre 0% e 100%.",
        ));
    }
    if i.price_change_bp
        .is_some_and(|b| !(-9_000..=50_000).contains(&b))
    {
        return Err(ApiError::invalid(
            "price_change_bp",
            "Reajuste entre -90% e +500%.",
        ));
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/catalog/services/bulk", tag = "catalog", request_body = BulkInput,
    responses((status = 200, body = BulkResult)))]
pub async fn bulk_services(mut ctx: Ctx, Json(i): Json<BulkInput>) -> ApiResult<Json<BulkResult>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    check_bulk(&i)?;
    if let Some(Some(c)) = i.category_id {
        check_category(&mut ctx, Some(c), "service").await?;
    }
    let mut updated = repo::bulk_services(
        &mut ctx.tx,
        &i.ids,
        i.category_id,
        i.commission_bp,
        i.active,
        i.bookable_online,
    )
    .await?;
    if let Some(bp) = i.price_change_bp {
        let round = i.round_to_cents.unwrap_or(1).clamp(1, 1_000);
        let prices = repo::service_prices(&mut ctx.tx, &i.ids).await?;
        for (id, p) in &prices {
            repo::set_service_price(&mut ctx.tx, *id, dom::adjust_price(*p, bp, round)).await?;
        }
        updated = updated.max(prices.len() as u64);
    }
    ctx.audit("catalog.services_bulk", "service", None, NONE, Some(&serde_json::json!({
        "ids": i.ids, "category_id": i.category_id, "commission_bp": i.commission_bp, "active": i.active,
        "bookable_online": i.bookable_online, "price_change_bp": i.price_change_bp
    })))
    .await?;
    ctx.commit().await?;
    Ok(Json(BulkResult { updated }))
}

#[utoipa::path(post, path = "/api/catalog/products/bulk", tag = "catalog", request_body = BulkInput,
    responses((status = 200, body = BulkResult)))]
pub async fn bulk_products(mut ctx: Ctx, Json(i): Json<BulkInput>) -> ApiResult<Json<BulkResult>> {
    ctx.require(Module::Catalog, Action::Edit)?;
    check_bulk(&i)?;
    if let Some(Some(c)) = i.category_id {
        check_category(&mut ctx, Some(c), "product").await?;
    }
    let mut updated =
        repo::bulk_products(&mut ctx.tx, &i.ids, i.category_id, i.brand_id, i.active).await?;
    if let Some(bp) = i.price_change_bp {
        let round = i.round_to_cents.unwrap_or(1).clamp(1, 1_000);
        let prices = repo::product_prices(&mut ctx.tx, &i.ids).await?;
        for (id, p) in &prices {
            repo::set_product_price(&mut ctx.tx, *id, dom::adjust_price(*p, bp, round)).await?;
        }
        updated = updated.max(prices.len() as u64);
    }
    ctx.audit(
        "catalog.products_bulk",
        "product",
        None,
        NONE,
        Some(&serde_json::json!({
            "ids": i.ids, "category_id": i.category_id, "brand_id": i.brand_id, "active": i.active,
            "price_change_bp": i.price_change_bp
        })),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(BulkResult { updated }))
}

// ---- Importação (SV-08, CF-06) ----

enum Item {
    Service(ServiceFields),
    Product(ProductFields),
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CatalogImportRow {
    pub name: String,
    pub category: Option<String>,
    /// Serviço: preço; produto: preço de venda.
    pub price_cents: Option<i64>,
    pub duration_min: Option<i32>,
    pub commission_bp: Option<i32>,
    pub description: Option<String>,
    pub brand: Option<String>,
    pub cost_cents: Option<i64>,
    pub measure: Option<String>,
    pub content_milli: Option<i64>,
    pub min_stock_milli: Option<i64>,
    pub barcode: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CatalogImportInput {
    /// `services` ou `products`.
    pub kind: String,
    pub rows: Vec<CatalogImportRow>,
    #[serde(default)]
    pub dry_run: bool,
}

#[utoipa::path(post, path = "/api/catalog/import", tag = "catalog", request_body = CatalogImportInput,
    responses((status = 200, body = crate::routes::clients::ImportReport)))]
pub async fn import(
    mut ctx: Ctx,
    Json(i): Json<CatalogImportInput>,
) -> ApiResult<Json<crate::routes::clients::ImportReport>> {
    use crate::routes::clients::{ImportError, ImportReport};
    ctx.require(Module::Catalog, Action::Create)?;
    let products = match i.kind.as_str() {
        "services" => false,
        "products" => true,
        _ => return Err(ApiError::invalid("kind", "Tipo inválido.")),
    };
    if i.rows.len() > 5_000 {
        return Err(ApiError::bad("Até 5 mil linhas por importação."));
    }
    let mut names: HashSet<String> = repo::existing_names(&mut ctx.tx, products)
        .await?
        .into_iter()
        .collect();
    let mut report = ImportReport {
        created: 0,
        skipped_duplicates: 0,
        errors: vec![],
    };
    for (n, row) in i.rows.into_iter().enumerate() {
        let line = n + 2;
        let key = row
            .name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !key.is_empty() && names.contains(&key) {
            report.skipped_duplicates += 1;
            continue;
        }
        let category = row
            .category
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let result = if products {
            clean_product(ProductFields {
                name: row.name,
                sale_price_cents: row.price_cents.unwrap_or(0),
                cost_cents: row.cost_cents.unwrap_or(0),
                measure: row.measure.unwrap_or_default(),
                content_milli: row.content_milli.unwrap_or(1000),
                min_stock_milli: row.min_stock_milli.unwrap_or(0),
                barcode: row.barcode,
                description: row.description.unwrap_or_default(),
                sellable: true,
                active: true,
                ..ProductFields::default()
            })
            .map(Item::Product)
        } else {
            clean_service(ServiceFields {
                name: row.name,
                price_cents: row.price_cents.unwrap_or(0),
                duration_min: row.duration_min.unwrap_or(30),
                commission_bp: row.commission_bp.unwrap_or(0),
                description: row.description.unwrap_or_default(),
                bookable_online: true,
                active: true,
                ..ServiceFields::default()
            })
            .map(Item::Service)
        };
        let item = match result {
            Ok(x) => x,
            Err(ApiError::Invalid { message, .. }) => {
                report.errors.push(ImportError {
                    row: line,
                    message: message.into_owned(),
                });
                continue;
            }
            Err(e) => return Err(e),
        };
        names.insert(key);
        report.created += 1;
        if i.dry_run {
            continue;
        }
        let cat = match &category {
            Some(c) => Some(
                repo::category_by_name(
                    &mut ctx.tx,
                    if products { "product" } else { "service" },
                    c,
                )
                .await?,
            ),
            None => None,
        };
        match item {
            Item::Service(mut f) => {
                f.category_id = cat;
                repo::create_service(&mut ctx.tx, Uuid::now_v7(), &f).await?;
            }
            Item::Product(mut f) => {
                f.category_id = cat;
                if let Some(b) = row
                    .brand
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    f.brand_id = Some(repo::brand_by_name(&mut ctx.tx, b).await?);
                }
                if let Err(e) = repo::create_product(&mut ctx.tx, Uuid::now_v7(), &f).await {
                    return Err(match e {
                        DbError::Conflict => {
                            ApiError::bad(format!("Linha {line}: código de barras repetido."))
                        }
                        other => other.into(),
                    });
                }
            }
        }
    }
    if !i.dry_run {
        ctx.audit("catalog.imported", if products { "product" } else { "service" }, None, NONE,
            Some(&serde_json::json!({"created": report.created, "skipped": report.skipped_duplicates})))
            .await?;
        if !products && report.created > 0 {
            mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "services").await?;
        }
        ctx.commit().await?;
    }
    Ok(Json(report))
}
