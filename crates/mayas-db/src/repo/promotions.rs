//! Promoções e cupons (MK-08).

use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Promotion {
    pub id: Uuid,
    pub name: String,
    /// Com código é cupom; sem código entra sozinha no item.
    pub code: Option<String>,
    /// `percent` ou `fixed`.
    pub discount_kind: String,
    pub discount_bp: i32,
    pub discount_cents: i64,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub starts_on: Option<Date>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub ends_on: Option<Date>,
    pub weekdays: i32,
    pub applies_all: bool,
    pub commission_full_price: bool,
    pub max_uses: Option<i32>,
    pub max_per_client: Option<i32>,
    pub min_order_cents: i64,
    pub active: bool,
    /// Comandas faturadas com o cupom ou itens com a promoção.
    pub uses: i64,
    /// Desconto concedido nas comandas faturadas.
    pub discount_given_cents: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Target {
    pub service_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    #[serde(default)]
    pub name: String,
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<Promotion>> {
    Ok(sqlx::query_as!(
        Promotion,
        r#"SELECT p.id, p.name, p.code, p.discount_kind, p.discount_bp, p.discount_cents, p.starts_on, p.ends_on,
                  p.weekdays, p.applies_all, p.commission_full_price, p.max_uses, p.max_per_client, p.min_order_cents,
                  p.active,
                  (CASE WHEN p.code IS NULL
                        THEN (SELECT count(*) FROM order_items i JOIN orders o ON o.id = i.order_id
                              WHERE i.promotion_id = p.id AND o.status = 'billed')
                        ELSE (SELECT count(*) FROM orders o WHERE o.coupon_id = p.id AND o.status = 'billed') END) AS "uses!",
                  (CASE WHEN p.code IS NULL
                        THEN (SELECT coalesce(sum(i.discount_cents), 0) FROM order_items i JOIN orders o ON o.id = i.order_id
                              WHERE i.promotion_id = p.id AND o.status = 'billed')
                        ELSE (SELECT coalesce(sum(o.coupon_cents), 0) FROM orders o
                              WHERE o.coupon_id = p.id AND o.status = 'billed') END)::bigint AS "discount_given_cents!",
                  p.version
           FROM promotions p
           ORDER BY p.active DESC, p.created_at DESC"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Promotion>> {
    Ok(list(tx).await?.into_iter().find(|p| p.id == id))
}

pub async fn targets(tx: &mut TenantTx, id: Uuid) -> DbResult<Vec<Target>> {
    Ok(sqlx::query_as!(
        Target,
        r#"SELECT t.service_id, t.product_id, coalesce(s.name, pr.name) AS "name!"
           FROM promotion_targets t
           LEFT JOIN services s ON s.id = t.service_id
           LEFT JOIN products pr ON pr.id = t.product_id
           WHERE t.promotion_id = $1 ORDER BY 3"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct Fields<'a> {
    pub name: &'a str,
    pub code: Option<&'a str>,
    pub discount_kind: &'a str,
    pub discount_bp: i32,
    pub discount_cents: i64,
    pub starts_on: Option<Date>,
    pub ends_on: Option<Date>,
    pub weekdays: i32,
    pub applies_all: bool,
    pub commission_full_price: bool,
    pub max_uses: Option<i32>,
    pub max_per_client: Option<i32>,
    pub min_order_cents: i64,
    pub active: bool,
}

pub async fn insert(tx: &mut TenantTx, id: Uuid, f: &Fields<'_>, by: Option<Uuid>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO promotions (tenant_id, id, name, code, discount_kind, discount_bp, discount_cents, starts_on,
               ends_on, weekdays, applies_all, commission_full_price, max_uses, max_per_client, min_order_cents,
               active, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)"#,
        tenant,
        id,
        f.name,
        f.code,
        f.discount_kind,
        f.discount_bp,
        f.discount_cents,
        f.starts_on,
        f.ends_on,
        f.weekdays,
        f.applies_all,
        f.commission_full_price,
        f.max_uses,
        f.max_per_client,
        f.min_order_cents,
        f.active,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update(
    tx: &mut TenantTx,
    id: Uuid,
    f: &Fields<'_>,
    version: Option<i64>,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE promotions SET name = $2, code = $3, discount_kind = $4, discount_bp = $5, discount_cents = $6,
                  starts_on = $7, ends_on = $8, weekdays = $9, applies_all = $10, commission_full_price = $11,
                  max_uses = $12, max_per_client = $13, min_order_cents = $14, active = $15,
                  version = version + 1, updated_at = now()
           WHERE id = $1 AND ($16::bigint IS NULL OR version = $16)"#,
        id,
        f.name,
        f.code,
        f.discount_kind,
        f.discount_bp,
        f.discount_cents,
        f.starts_on,
        f.ends_on,
        f.weekdays,
        f.applies_all,
        f.commission_full_price,
        f.max_uses,
        f.max_per_client,
        f.min_order_cents,
        f.active,
        version
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(if version.is_some() {
            DbError::Conflict
        } else {
            DbError::NotFound
        });
    }
    Ok(())
}

pub async fn replace_targets(tx: &mut TenantTx, id: Uuid, targets: &[Target]) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!("DELETE FROM promotion_targets WHERE promotion_id = $1", id)
        .execute(tx.conn())
        .await?;
    for t in targets {
        sqlx::query!(
            r#"INSERT INTO promotion_targets (tenant_id, promotion_id, service_id, product_id)
               VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING"#,
            tenant,
            id,
            t.service_id,
            t.product_id
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

pub async fn code_taken(tx: &mut TenantTx, code: &str, except: Option<Uuid>) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM promotions WHERE active AND code = $1
                          AND ($2::uuid IS NULL OR id <> $2)) AS "x!""#,
        code,
        except
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn by_code(tx: &mut TenantTx, code: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM promotions WHERE code = $1 ORDER BY active DESC, created_at DESC LIMIT 1",
        code
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Promoções automáticas (sem código) ativas que alcançam o item.
pub async fn auto_for(
    tx: &mut TenantTx,
    service: Option<Uuid>,
    product: Option<Uuid>,
) -> DbResult<Vec<Promotion>> {
    let ids: Vec<Uuid> = sqlx::query_scalar!(
        r#"SELECT p.id FROM promotions p
           WHERE p.active AND p.code IS NULL
             AND (p.applies_all OR EXISTS (SELECT 1 FROM promotion_targets t WHERE t.promotion_id = p.id
                    AND (t.service_id = $1 OR t.product_id = $2)))"#,
        service,
        product
    )
    .fetch_all(tx.conn())
    .await?;
    let all = list(tx).await?;
    Ok(all.into_iter().filter(|p| ids.contains(&p.id)).collect())
}

/// Itens alcançados pelo cupom (por id do serviço ou produto).
pub async fn covers(
    tx: &mut TenantTx,
    id: Uuid,
    service: Option<Uuid>,
    product: Option<Uuid>,
) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT (p.applies_all OR EXISTS (SELECT 1 FROM promotion_targets t WHERE t.promotion_id = p.id
                    AND (t.service_id = $2 OR t.product_id = $3))) AS "x!"
           FROM promotions p WHERE p.id = $1"#,
        id,
        service,
        product
    )
    .fetch_optional(tx.conn())
    .await?
    .unwrap_or(false))
}

/// Usos do cupom em comandas faturadas (total e do cliente).
pub async fn usage(
    tx: &mut TenantTx,
    id: Uuid,
    client: Option<Uuid>,
    except: Uuid,
) -> DbResult<(i64, i64)> {
    let r = sqlx::query!(
        r#"SELECT count(*) AS "total!", count(*) FILTER (WHERE client_id = $2) AS "client!"
           FROM orders WHERE coupon_id = $1 AND status = 'billed' AND id <> $3"#,
        id,
        client,
        except
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.total, r.client))
}

pub async fn set_coupon(tx: &mut TenantTx, order: Uuid, coupon: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE orders SET coupon_id = $2, coupon_cents = 0, updated_at = now() WHERE id = $1",
        order,
        coupon
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_coupon_cents(tx: &mut TenantTx, order: Uuid, cents: i64) -> DbResult<()> {
    sqlx::query!(
        "UPDATE orders SET coupon_cents = $2 WHERE id = $1",
        order,
        cents
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_item_promotion(
    tx: &mut TenantTx,
    item: Uuid,
    promotion: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_items SET promotion_id = $2 WHERE id = $1",
        item,
        promotion
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
