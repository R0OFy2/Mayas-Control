//! Catálogo (SV-01 a SV-08): categorias, marcas, recursos, serviços e produtos.
//!
//! As tabelas de ligação (`service_professionals`, `service_products`,
//! `service_resources`) são regravadas inteiras (apaga e insere), nunca
//! atualizadas linha a linha.

use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---- Categorias ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Category {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i32,
    pub items: i64,
    pub version: i64,
}

pub async fn categories(tx: &mut TenantTx, kind: Option<&str>) -> DbResult<Vec<Category>> {
    Ok(sqlx::query_as!(
        Category,
        r#"SELECT c.id, c.kind, c.name, c.color, c.sort_order, c.version,
                  (SELECT count(*) FROM services s WHERE s.category_id = c.id AND s.deleted_at IS NULL)
                + (SELECT count(*) FROM products p WHERE p.category_id = c.id AND p.deleted_at IS NULL) AS "items!"
           FROM catalog_categories c
           WHERE c.deleted_at IS NULL AND ($1::text IS NULL OR c.kind = $1)
           ORDER BY c.kind, c.sort_order, lower(c.name)"#,
        kind
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn create_category(
    tx: &mut TenantTx,
    id: Uuid,
    kind: &str,
    name: &str,
    color: Option<&str>,
    sort_order: i32,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO catalog_categories (tenant_id, id, kind, name, color, sort_order) VALUES ($1, $2, $3, $4, $5, $6)",
        tenant,
        id,
        kind,
        name,
        color,
        sort_order
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_category(
    tx: &mut TenantTx,
    id: Uuid,
    name: &str,
    color: Option<&str>,
    sort_order: i32,
) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE catalog_categories SET name = $2, color = $3, sort_order = $4 WHERE id = $1 AND deleted_at IS NULL",
        id,
        name,
        color,
        sort_order
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Exclui a categoria; os itens dela ficam sem categoria.
pub async fn delete_category(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE services SET category_id = NULL WHERE category_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE products SET category_id = NULL WHERE category_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    let n = sqlx::query!(
        "UPDATE catalog_categories SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Acha a categoria pelo nome (sem diferenciar maiúsculas) ou cria.
pub async fn category_by_name(tx: &mut TenantTx, kind: &str, name: &str) -> DbResult<Uuid> {
    let found = sqlx::query_scalar!(
        "SELECT id FROM catalog_categories WHERE kind = $1 AND lower(name) = lower($2) AND deleted_at IS NULL",
        kind,
        name
    )
    .fetch_optional(tx.conn())
    .await?;
    if let Some(id) = found {
        return Ok(id);
    }
    let id = Uuid::now_v7();
    create_category(tx, id, kind, name, None, 0).await?;
    Ok(id)
}

// ---- Marcas ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Brand {
    pub id: Uuid,
    pub name: String,
    pub products: i64,
}

pub async fn brands(tx: &mut TenantTx) -> DbResult<Vec<Brand>> {
    Ok(sqlx::query_as!(
        Brand,
        r#"SELECT b.id, b.name,
                  (SELECT count(*) FROM products p WHERE p.brand_id = b.id AND p.deleted_at IS NULL) AS "products!"
           FROM brands b WHERE b.deleted_at IS NULL ORDER BY lower(b.name)"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn brand_by_name(tx: &mut TenantTx, name: &str) -> DbResult<Uuid> {
    let found = sqlx::query_scalar!(
        "SELECT id FROM brands WHERE lower(name) = lower($1) AND deleted_at IS NULL",
        name
    )
    .fetch_optional(tx.conn())
    .await?;
    if let Some(id) = found {
        return Ok(id);
    }
    let id = Uuid::now_v7();
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO brands (tenant_id, id, name) VALUES ($1, $2, $3)",
        tenant,
        id,
        name
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

pub async fn delete_brand(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE products SET brand_id = NULL WHERE brand_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    let n = sqlx::query!(
        "UPDATE brands SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

// ---- Recursos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Resource {
    pub id: Uuid,
    pub unit_id: Option<Uuid>,
    pub name: String,
    pub kind: String,
    pub quantity: i32,
    pub active: bool,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ResourceFields {
    pub name: String,
    #[serde(default = "station")]
    pub kind: String,
    #[serde(default = "one")]
    pub quantity: i32,
    #[serde(default = "yes")]
    pub active: bool,
}
fn station() -> String {
    "station".into()
}
const fn one() -> i32 {
    1
}
const fn yes() -> bool {
    true
}

pub async fn resources(tx: &mut TenantTx) -> DbResult<Vec<Resource>> {
    Ok(sqlx::query_as!(
        Resource,
        "SELECT id, unit_id, name, kind, quantity, active, version FROM resources
         WHERE deleted_at IS NULL ORDER BY lower(name)"
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn save_resource(
    tx: &mut TenantTx,
    id: Uuid,
    f: &ResourceFields,
    create: bool,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    let n = if create {
        sqlx::query!(
            "INSERT INTO resources (tenant_id, id, name, kind, quantity, active) VALUES ($1, $2, $3, $4, $5, $6)",
            tenant,
            id,
            f.name.trim(),
            f.kind,
            f.quantity,
            f.active
        )
        .execute(tx.conn())
        .await
    } else {
        sqlx::query!(
            "UPDATE resources SET name = $2, kind = $3, quantity = $4, active = $5 WHERE id = $1 AND deleted_at IS NULL",
            id,
            f.name.trim(),
            f.kind,
            f.quantity,
            f.active
        )
        .execute(tx.conn())
        .await
    }
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub async fn delete_resource(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!("DELETE FROM service_resources WHERE resource_id = $1", id)
        .execute(tx.conn())
        .await?;
    let n = sqlx::query!(
        "UPDATE resources SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

// ---- Serviços ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Service {
    pub id: Uuid,
    pub category_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub price_type: String,
    pub price_cents: i64,
    pub additional_cost_cents: i64,
    pub duration_min: i32,
    pub processing_min: i32,
    pub processing_offset_min: i32,
    pub commission_kind: String,
    pub commission_bp: i32,
    pub commission_cents: i64,
    pub commission_deducts_cost: bool,
    pub bookable_online: bool,
    pub photo_file_id: Option<Uuid>,
    pub pre_care: String,
    pub post_care: String,
    pub return_days: Option<i32>,
    pub return_message: String,
    #[schema(value_type = Object)]
    pub fiscal: Json<serde_json::Value>,
    pub active: bool,
    pub sort_order: i32,
    /// Custo dos produtos consumidos (soma das quantidades × custo fracionado).
    pub products_cost_cents: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ServiceFields {
    pub category_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub price_type: String,
    pub price_cents: i64,
    pub additional_cost_cents: i64,
    pub duration_min: i32,
    pub processing_min: i32,
    pub processing_offset_min: i32,
    pub commission_kind: String,
    pub commission_bp: i32,
    pub commission_cents: i64,
    pub commission_deducts_cost: bool,
    pub bookable_online: bool,
    pub photo_file_id: Option<Uuid>,
    pub pre_care: String,
    pub post_care: String,
    pub return_days: Option<i32>,
    pub return_message: String,
    #[schema(value_type = Object)]
    pub fiscal: serde_json::Value,
    pub active: bool,
    pub sort_order: i32,
}

/// Campos ausentes no JSON assumem o padrão de um serviço novo: ativo,
/// preço fixo, 30 minutos, agenda online liberada.
impl Default for ServiceFields {
    fn default() -> Self {
        Self {
            category_id: None,
            name: String::new(),
            description: String::new(),
            price_type: "fixed".into(),
            price_cents: 0,
            additional_cost_cents: 0,
            duration_min: 30,
            processing_min: 0,
            processing_offset_min: 0,
            commission_kind: "percent".into(),
            commission_bp: 0,
            commission_cents: 0,
            commission_deducts_cost: false,
            bookable_online: true,
            photo_file_id: None,
            pre_care: String::new(),
            post_care: String::new(),
            return_days: None,
            return_message: String::new(),
            fiscal: serde_json::json!({}),
            active: true,
            sort_order: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CatalogFilter {
    /// Parte do nome.
    pub q: Option<String>,
    pub category_id: Option<Uuid>,
    /// Inclui inativos.
    pub all: Option<bool>,
    /// Só os que a profissional faz.
    pub professional_id: Option<Uuid>,
}

pub async fn services(tx: &mut TenantTx, f: &CatalogFilter) -> DbResult<Vec<Service>> {
    let like =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        Service,
        r#"SELECT s.id, s.category_id, s.name, s.description, s.price_type, s.price_cents,
                  s.additional_cost_cents, s.duration_min, s.processing_min, s.processing_offset_min,
                  s.commission_kind, s.commission_bp, s.commission_cents, s.commission_deducts_cost,
                  s.bookable_online, s.photo_file_id, s.pre_care, s.post_care, s.return_days,
                  s.return_message, s.fiscal AS "fiscal: Json<serde_json::Value>", s.active, s.sort_order,
                  COALESCE((SELECT sum(round(p.cost_cents::numeric * sp.qty_milli / p.content_milli))
                            FROM service_products sp JOIN products p ON p.id = sp.product_id
                            WHERE sp.service_id = s.id), 0)::bigint AS "products_cost_cents!",
                  s.created_at, s.version
           FROM services s
           LEFT JOIN catalog_categories c ON c.id = s.category_id
           WHERE s.deleted_at IS NULL
             AND ($1::text IS NULL OR s.name ILIKE $1)
             AND ($2::uuid IS NULL OR s.category_id = $2)
             AND ($3::bool IS TRUE OR s.active)
             AND ($4::uuid IS NULL OR NOT EXISTS (
                    SELECT 1 FROM service_professionals x
                    WHERE x.service_id = s.id AND x.professional_id = $4 AND NOT x.enabled))
           ORDER BY c.sort_order NULLS LAST, lower(c.name) NULLS LAST, s.sort_order, lower(s.name)"#,
        like,
        f.category_id,
        f.all,
        f.professional_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn service(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Service>> {
    Ok(sqlx::query_as!(
        Service,
        r#"SELECT s.id, s.category_id, s.name, s.description, s.price_type, s.price_cents,
                  s.additional_cost_cents, s.duration_min, s.processing_min, s.processing_offset_min,
                  s.commission_kind, s.commission_bp, s.commission_cents, s.commission_deducts_cost,
                  s.bookable_online, s.photo_file_id, s.pre_care, s.post_care, s.return_days,
                  s.return_message, s.fiscal AS "fiscal: Json<serde_json::Value>", s.active, s.sort_order,
                  COALESCE((SELECT sum(round(p.cost_cents::numeric * sp.qty_milli / p.content_milli))
                            FROM service_products sp JOIN products p ON p.id = sp.product_id
                            WHERE sp.service_id = s.id), 0)::bigint AS "products_cost_cents!",
                  s.created_at, s.version
           FROM services s WHERE s.id = $1 AND s.deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn create_service(tx: &mut TenantTx, id: Uuid, f: &ServiceFields) -> DbResult<Service> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO services (tenant_id, id, name) VALUES ($1, $2, $3)",
        tenant,
        id,
        f.name.trim()
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    update_service(tx, id, f, 1).await
}

pub async fn update_service(
    tx: &mut TenantTx,
    id: Uuid,
    f: &ServiceFields,
    expected: i64,
) -> DbResult<Service> {
    let n = sqlx::query!(
        r#"UPDATE services SET category_id = $3, name = $4, description = $5, price_type = $6,
                  price_cents = $7, additional_cost_cents = $8, duration_min = $9, processing_min = $10,
                  processing_offset_min = $11, commission_kind = $12, commission_bp = $13,
                  commission_cents = $14, commission_deducts_cost = $15, bookable_online = $16,
                  photo_file_id = $17, pre_care = $18, post_care = $19, return_days = $20,
                  return_message = $21, fiscal = $22, active = $23, sort_order = $24
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id,
        expected,
        f.category_id,
        f.name.trim(),
        f.description,
        f.price_type,
        f.price_cents,
        f.additional_cost_cents,
        f.duration_min,
        f.processing_min,
        f.processing_offset_min,
        f.commission_kind,
        f.commission_bp,
        f.commission_cents,
        f.commission_deducts_cost,
        f.bookable_online,
        f.photo_file_id,
        f.pre_care,
        f.post_care,
        f.return_days,
        f.return_message,
        Json(&f.fiscal) as Json<&serde_json::Value>,
        f.active,
        f.sort_order,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    service(tx, id).await?.ok_or(DbError::NotFound)
}

pub async fn delete_service(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE services SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ServicePro {
    pub professional_id: Uuid,
    #[serde(default)]
    pub professional_name: Option<String>,
    pub enabled: bool,
    pub price_cents: Option<i64>,
    pub duration_min: Option<i32>,
    pub additional_cost_cents: Option<i64>,
    pub commission_bp: Option<i32>,
    pub bookable_online: Option<bool>,
}

/// Todas as profissionais que atendem, com a personalização (ou nenhuma).
pub async fn service_pros(tx: &mut TenantTx, service: Uuid) -> DbResult<Vec<ServicePro>> {
    Ok(sqlx::query_as!(
        ServicePro,
        r#"SELECT p.id AS professional_id, p.display_name AS "professional_name?",
                  COALESCE(x.enabled, true) AS "enabled!", x.price_cents AS "price_cents?",
                  x.duration_min AS "duration_min?", x.additional_cost_cents AS "additional_cost_cents?",
                  x.commission_bp AS "commission_bp?", x.bookable_online AS "bookable_online?"
           FROM professionals p
           LEFT JOIN service_professionals x ON x.professional_id = p.id AND x.service_id = $1
           WHERE p.deleted_at IS NULL AND p.active AND p.takes_appointments
           ORDER BY p.sort_order, lower(p.display_name)"#,
        service
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Regrava a personalização. Linhas sem nada a personalizar não são gravadas.
pub async fn set_service_pros(
    tx: &mut TenantTx,
    service: Uuid,
    rows: &[ServicePro],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM service_professionals WHERE service_id = $1",
        service
    )
    .execute(tx.conn())
    .await?;
    for r in rows {
        let trivial = r.enabled
            && r.price_cents.is_none()
            && r.duration_min.is_none()
            && r.additional_cost_cents.is_none()
            && r.commission_bp.is_none()
            && r.bookable_online.is_none();
        if trivial {
            continue;
        }
        sqlx::query!(
            r#"INSERT INTO service_professionals (tenant_id, service_id, professional_id, enabled, price_cents,
                   duration_min, additional_cost_cents, commission_bp, bookable_online)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
            tenant,
            service,
            r.professional_id,
            r.enabled,
            r.price_cents,
            r.duration_min,
            r.additional_cost_cents,
            r.commission_bp,
            r.bookable_online
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ServiceProduct {
    pub product_id: Uuid,
    pub name: String,
    pub measure: String,
    pub qty_milli: i64,
    pub cost_cents: i64,
}

pub async fn service_products(tx: &mut TenantTx, service: Uuid) -> DbResult<Vec<ServiceProduct>> {
    Ok(sqlx::query_as!(
        ServiceProduct,
        r#"SELECT sp.product_id, p.name, p.measure, sp.qty_milli,
                  round(p.cost_cents::numeric * sp.qty_milli / p.content_milli)::bigint AS "cost_cents!"
           FROM service_products sp JOIN products p ON p.id = sp.product_id
           WHERE sp.service_id = $1 ORDER BY lower(p.name)"#,
        service
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_service_products(
    tx: &mut TenantTx,
    service: Uuid,
    rows: &[(Uuid, i64)],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM service_products WHERE service_id = $1",
        service
    )
    .execute(tx.conn())
    .await?;
    for (product, qty) in rows {
        sqlx::query!(
            "INSERT INTO service_products (tenant_id, service_id, product_id, qty_milli) VALUES ($1, $2, $3, $4)",
            tenant,
            service,
            product,
            qty
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

pub async fn service_resources(tx: &mut TenantTx, service: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT resource_id FROM service_resources WHERE service_id = $1",
        service
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_service_resources(tx: &mut TenantTx, service: Uuid, ids: &[Uuid]) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM service_resources WHERE service_id = $1",
        service
    )
    .execute(tx.conn())
    .await?;
    for r in ids {
        sqlx::query!(
            "INSERT INTO service_resources (tenant_id, service_id, resource_id) VALUES ($1, $2, $3)",
            tenant,
            service,
            r
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

// ---- Produtos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Product {
    pub id: Uuid,
    pub category_id: Option<Uuid>,
    pub brand_id: Option<Uuid>,
    pub brand_name: Option<String>,
    pub name: String,
    pub description: String,
    pub sale_price_cents: i64,
    pub cost_cents: i64,
    pub professional_price_cents: Option<i64>,
    pub measure: String,
    pub content_milli: i64,
    pub min_stock_milli: i64,
    pub barcode: Option<String>,
    pub sku: Option<String>,
    pub sellable: bool,
    pub for_use: bool,
    pub commission_bp: i32,
    pub photo_file_id: Option<Uuid>,
    #[schema(value_type = Object)]
    pub fiscal: Json<serde_json::Value>,
    pub active: bool,
    /// Quantos serviços consomem o produto.
    pub used_by_services: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ProductFields {
    pub category_id: Option<Uuid>,
    pub brand_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub sale_price_cents: i64,
    pub cost_cents: i64,
    pub professional_price_cents: Option<i64>,
    pub measure: String,
    pub content_milli: i64,
    pub min_stock_milli: i64,
    pub barcode: Option<String>,
    pub sku: Option<String>,
    pub sellable: bool,
    pub for_use: bool,
    pub commission_bp: i32,
    pub photo_file_id: Option<Uuid>,
    #[schema(value_type = Object)]
    pub fiscal: serde_json::Value,
    pub active: bool,
}

/// Padrão de produto novo: ativo, para venda, por unidade.
impl Default for ProductFields {
    fn default() -> Self {
        Self {
            category_id: None,
            brand_id: None,
            name: String::new(),
            description: String::new(),
            sale_price_cents: 0,
            cost_cents: 0,
            professional_price_cents: None,
            measure: "un".into(),
            content_milli: 1000,
            min_stock_milli: 0,
            barcode: None,
            sku: None,
            sellable: true,
            for_use: false,
            commission_bp: 0,
            photo_file_id: None,
            fiscal: serde_json::json!({}),
            active: true,
        }
    }
}

pub async fn products(tx: &mut TenantTx, f: &CatalogFilter) -> DbResult<Vec<Product>> {
    let like =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    let code = f.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    Ok(sqlx::query_as!(
        Product,
        r#"SELECT p.id, p.category_id, p.brand_id, b.name AS "brand_name?", p.name, p.description,
                  p.sale_price_cents, p.cost_cents, p.professional_price_cents, p.measure, p.content_milli,
                  p.min_stock_milli, p.barcode, p.sku, p.sellable, p.for_use, p.commission_bp,
                  p.photo_file_id, p.fiscal AS "fiscal: Json<serde_json::Value>", p.active,
                  (SELECT count(*) FROM service_products sp WHERE sp.product_id = p.id) AS "used_by_services!",
                  p.created_at, p.version
           FROM products p LEFT JOIN brands b ON b.id = p.brand_id
           WHERE p.deleted_at IS NULL
             AND ($1::text IS NULL OR p.name ILIKE $1 OR b.name ILIKE $1 OR p.barcode = $2 OR lower(p.sku) = lower($2))
             AND ($3::uuid IS NULL OR p.category_id = $3)
             AND ($4::bool IS TRUE OR p.active)
           ORDER BY lower(p.name)"#,
        like,
        code,
        f.category_id,
        f.all
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Produto ativo pelo código de barras.
pub async fn product_by_barcode(tx: &mut TenantTx, code: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM products WHERE barcode = $1 AND deleted_at IS NULL AND active",
        code
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn product(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Product>> {
    Ok(sqlx::query_as!(
        Product,
        r#"SELECT p.id, p.category_id, p.brand_id, b.name AS "brand_name?", p.name, p.description,
                  p.sale_price_cents, p.cost_cents, p.professional_price_cents, p.measure, p.content_milli,
                  p.min_stock_milli, p.barcode, p.sku, p.sellable, p.for_use, p.commission_bp,
                  p.photo_file_id, p.fiscal AS "fiscal: Json<serde_json::Value>", p.active,
                  (SELECT count(*) FROM service_products sp WHERE sp.product_id = p.id) AS "used_by_services!",
                  p.created_at, p.version
           FROM products p LEFT JOIN brands b ON b.id = p.brand_id
           WHERE p.id = $1 AND p.deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn create_product(tx: &mut TenantTx, id: Uuid, f: &ProductFields) -> DbResult<Product> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO products (tenant_id, id, name) VALUES ($1, $2, $3)",
        tenant,
        id,
        f.name.trim()
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    update_product(tx, id, f, 1).await
}

pub async fn update_product(
    tx: &mut TenantTx,
    id: Uuid,
    f: &ProductFields,
    expected: i64,
) -> DbResult<Product> {
    let n = sqlx::query!(
        r#"UPDATE products SET category_id = $3, brand_id = $4, name = $5, description = $6,
                  sale_price_cents = $7, cost_cents = $8, professional_price_cents = $9, measure = $10,
                  content_milli = $11, min_stock_milli = $12, barcode = $13, sku = $14, sellable = $15,
                  for_use = $16, commission_bp = $17, photo_file_id = $18, fiscal = $19, active = $20
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id,
        expected,
        f.category_id,
        f.brand_id,
        f.name.trim(),
        f.description,
        f.sale_price_cents,
        f.cost_cents,
        f.professional_price_cents,
        f.measure,
        f.content_milli,
        f.min_stock_milli,
        f.barcode,
        f.sku,
        f.sellable,
        f.for_use,
        f.commission_bp,
        f.photo_file_id,
        Json(&f.fiscal) as Json<&serde_json::Value>,
        f.active,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    product(tx, id).await?.ok_or(DbError::NotFound)
}

/// Exclui o produto. Recusa se algum serviço ainda o consome.
pub async fn delete_product(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    let used = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM service_products WHERE product_id = $1"#,
        id
    )
    .fetch_one(tx.conn())
    .await?;
    if used > 0 {
        return Ok(false);
    }
    let n = sqlx::query!(
        "UPDATE products SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(true)
}

// ---- Edição em massa (SV-08) ----

/// Muda categoria, comissão, situação ou agenda online de vários serviços.
pub async fn bulk_services(
    tx: &mut TenantTx,
    ids: &[Uuid],
    category_id: Option<Option<Uuid>>,
    commission_bp: Option<i32>,
    active: Option<bool>,
    bookable_online: Option<bool>,
) -> DbResult<u64> {
    let n = sqlx::query!(
        r#"UPDATE services SET
               category_id = CASE WHEN $2 THEN $3 ELSE category_id END,
               commission_kind = CASE WHEN $4::int IS NULL THEN commission_kind ELSE 'percent' END,
               commission_bp = COALESCE($4, commission_bp),
               active = COALESCE($5, active),
               bookable_online = COALESCE($6, bookable_online)
           WHERE id = ANY($1) AND deleted_at IS NULL"#,
        ids,
        category_id.is_some(),
        category_id.flatten(),
        commission_bp,
        active,
        bookable_online
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    Ok(n)
}

/// Preços atuais, para reajuste calculado no domínio.
pub async fn service_prices(tx: &mut TenantTx, ids: &[Uuid]) -> DbResult<Vec<(Uuid, i64)>> {
    Ok(sqlx::query!(
        "SELECT id, price_cents FROM services WHERE id = ANY($1) AND deleted_at IS NULL",
        ids
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.price_cents))
    .collect())
}

pub async fn set_service_price(tx: &mut TenantTx, id: Uuid, cents: i64) -> DbResult<()> {
    sqlx::query!(
        "UPDATE services SET price_cents = $2 WHERE id = $1",
        id,
        cents
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn product_prices(tx: &mut TenantTx, ids: &[Uuid]) -> DbResult<Vec<(Uuid, i64)>> {
    Ok(sqlx::query!(
        "SELECT id, sale_price_cents FROM products WHERE id = ANY($1) AND deleted_at IS NULL",
        ids
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.sale_price_cents))
    .collect())
}

pub async fn set_product_price(tx: &mut TenantTx, id: Uuid, cents: i64) -> DbResult<()> {
    sqlx::query!(
        "UPDATE products SET sale_price_cents = $2 WHERE id = $1",
        id,
        cents
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn bulk_products(
    tx: &mut TenantTx,
    ids: &[Uuid],
    category_id: Option<Option<Uuid>>,
    brand_id: Option<Option<Uuid>>,
    active: Option<bool>,
) -> DbResult<u64> {
    let n = sqlx::query!(
        r#"UPDATE products SET
               category_id = CASE WHEN $2 THEN $3 ELSE category_id END,
               brand_id = CASE WHEN $4 THEN $5 ELSE brand_id END,
               active = COALESCE($6, active)
           WHERE id = ANY($1) AND deleted_at IS NULL"#,
        ids,
        category_id.is_some(),
        category_id.flatten(),
        brand_id.is_some(),
        brand_id.flatten(),
        active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    Ok(n)
}

/// Nomes já usados (sem diferenciar maiúsculas), para a importação pular repetidos.
pub async fn existing_names(tx: &mut TenantTx, table_products: bool) -> DbResult<Vec<String>> {
    Ok(if table_products {
        sqlx::query_scalar!(r#"SELECT lower(name) AS "n!" FROM products WHERE deleted_at IS NULL"#)
            .fetch_all(tx.conn())
            .await?
    } else {
        sqlx::query_scalar!(r#"SELECT lower(name) AS "n!" FROM services WHERE deleted_at IS NULL"#)
            .fetch_all(tx.conn())
            .await?
    })
}
