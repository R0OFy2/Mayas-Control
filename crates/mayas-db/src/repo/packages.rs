//! Pacotes de sessões (PC-01 a PC-03).

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---- Modelos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Template {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub price_cents: i64,
    pub validity_days: i32,
    pub seller_commission_bp: i32,
    pub active: bool,
    /// Soma dos serviços pelo preço de tabela, para mostrar a economia.
    pub list_cents: i64,
    pub sold: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TemplateItem {
    pub service_id: Uuid,
    #[serde(default)]
    pub service_name: String,
    #[serde(default)]
    pub list_price_cents: i64,
    pub sessions: i32,
}

pub async fn templates(tx: &mut TenantTx, include_inactive: bool) -> DbResult<Vec<Template>> {
    Ok(sqlx::query_as!(
        Template,
        r#"SELECT t.id, t.name, t.description, t.price_cents, t.validity_days, t.seller_commission_bp, t.active,
                  coalesce((SELECT sum(s.price_cents * i.sessions) FROM package_template_items i
                            JOIN services s ON s.id = i.service_id WHERE i.template_id = t.id), 0)::bigint AS "list_cents!",
                  (SELECT count(*) FROM client_packages c WHERE c.template_id = t.id AND c.cancelled_at IS NULL) AS "sold!",
                  t.version
           FROM package_templates t
           WHERE $1 OR t.active
           ORDER BY t.active DESC, lower(t.name)"#,
        include_inactive
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn template(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Template>> {
    Ok(sqlx::query_as!(
        Template,
        r#"SELECT t.id, t.name, t.description, t.price_cents, t.validity_days, t.seller_commission_bp, t.active,
                  coalesce((SELECT sum(s.price_cents * i.sessions) FROM package_template_items i
                            JOIN services s ON s.id = i.service_id WHERE i.template_id = t.id), 0)::bigint AS "list_cents!",
                  (SELECT count(*) FROM client_packages c WHERE c.template_id = t.id AND c.cancelled_at IS NULL) AS "sold!",
                  t.version
           FROM package_templates t WHERE t.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn template_items(tx: &mut TenantTx, id: Uuid) -> DbResult<Vec<TemplateItem>> {
    Ok(sqlx::query_as!(
        TemplateItem,
        r#"SELECT i.service_id, s.name AS service_name, s.price_cents AS list_price_cents, i.sessions
           FROM package_template_items i JOIN services s ON s.id = i.service_id
           WHERE i.template_id = $1 ORDER BY i.sort_order, s.name"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct TemplateFields<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub price_cents: i64,
    pub validity_days: i32,
    pub seller_commission_bp: i32,
    pub active: bool,
}

pub async fn insert_template(tx: &mut TenantTx, id: Uuid, f: &TemplateFields<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO package_templates (tenant_id, id, name, description, price_cents, validity_days,
               seller_commission_bp, active)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
        tenant,
        id,
        f.name,
        f.description,
        f.price_cents,
        f.validity_days,
        f.seller_commission_bp,
        f.active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_template(
    tx: &mut TenantTx,
    id: Uuid,
    f: &TemplateFields<'_>,
    version: Option<i64>,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE package_templates SET name = $2, description = $3, price_cents = $4, validity_days = $5,
                  seller_commission_bp = $6, active = $7, version = version + 1, updated_at = now()
           WHERE id = $1 AND ($8::bigint IS NULL OR version = $8)"#,
        id,
        f.name,
        f.description,
        f.price_cents,
        f.validity_days,
        f.seller_commission_bp,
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

pub async fn replace_template_items(
    tx: &mut TenantTx,
    id: Uuid,
    items: &[TemplateItem],
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM package_template_items WHERE template_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    for (n, i) in items.iter().enumerate() {
        sqlx::query!(
            r#"INSERT INTO package_template_items (tenant_id, template_id, service_id, sessions, sort_order)
               VALUES ($1, $2, $3, $4, $5)"#,
            tenant,
            id,
            i.service_id,
            i.sessions,
            i32::try_from(n).unwrap_or(0)
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

// ---- Pacotes vendidos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientPackage {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub template_id: Option<Uuid>,
    pub name: String,
    pub price_cents: i64,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub sold_on: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub expires_on: Date,
    pub seller_id: Option<Uuid>,
    pub seller_name: Option<String>,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    pub refund_cents: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub warned_at: Option<OffsetDateTime>,
    pub sessions: i64,
    pub used: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PackageFilter {
    pub client_id: Option<Uuid>,
    /// `active`, `expiring`, `expired`, `exhausted`, `cancelled`.
    pub status: Option<String>,
    pub q: Option<String>,
}

pub async fn list(
    tx: &mut TenantTx,
    f: &PackageFilter,
    today: Date,
    warn_days: i32,
) -> DbResult<Vec<ClientPackage>> {
    let q =
        f.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        ClientPackage,
        r#"SELECT p.id, p.client_id, c.full_name AS client_name, p.template_id, p.name, p.price_cents, p.sold_on,
                  p.expires_on, p.seller_id, s.display_name AS "seller_name?", p.order_id, o.number AS "order_number?",
                  p.cancelled_at, p.cancel_reason, p.refund_cents, p.warned_at,
                  coalesce(b.sessions, 0)::bigint AS "sessions!", coalesce(b.used, 0)::bigint AS "used!", p.version
           FROM client_packages p
           JOIN clients c ON c.id = p.client_id
           LEFT JOIN professionals s ON s.id = p.seller_id
           LEFT JOIN orders o ON o.id = p.order_id
           LEFT JOIN LATERAL (SELECT sum(sessions) AS sessions, sum(used) AS used
                              FROM client_package_items WHERE package_id = p.id) b ON true
           WHERE ($1::uuid IS NULL OR p.client_id = $1)
             AND ($2::text IS NULL OR c.full_name ILIKE $2 OR p.name ILIKE $2)
             AND (CASE $3::text
                    WHEN 'active' THEN p.cancelled_at IS NULL AND p.expires_on >= $4 AND coalesce(b.used, 0) < coalesce(b.sessions, 0)
                    WHEN 'expiring' THEN p.cancelled_at IS NULL AND p.expires_on BETWEEN $4 AND $4 + $5::int
                                         AND coalesce(b.used, 0) < coalesce(b.sessions, 0)
                    WHEN 'expired' THEN p.cancelled_at IS NULL AND p.expires_on < $4 AND coalesce(b.used, 0) < coalesce(b.sessions, 0)
                    WHEN 'exhausted' THEN p.cancelled_at IS NULL AND coalesce(b.used, 0) >= coalesce(b.sessions, 0)
                    WHEN 'cancelled' THEN p.cancelled_at IS NOT NULL
                    ELSE true END)
           ORDER BY p.sold_on DESC, p.created_at DESC
           LIMIT 500"#,
        f.client_id,
        q,
        f.status.as_deref(),
        today,
        warn_days
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<ClientPackage>> {
    Ok(sqlx::query_as!(
        ClientPackage,
        r#"SELECT p.id, p.client_id, c.full_name AS client_name, p.template_id, p.name, p.price_cents, p.sold_on,
                  p.expires_on, p.seller_id, s.display_name AS "seller_name?", p.order_id, o.number AS "order_number?",
                  p.cancelled_at, p.cancel_reason, p.refund_cents, p.warned_at,
                  coalesce(b.sessions, 0)::bigint AS "sessions!", coalesce(b.used, 0)::bigint AS "used!", p.version
           FROM client_packages p
           JOIN clients c ON c.id = p.client_id
           LEFT JOIN professionals s ON s.id = p.seller_id
           LEFT JOIN orders o ON o.id = p.order_id
           LEFT JOIN LATERAL (SELECT sum(sessions) AS sessions, sum(used) AS used
                              FROM client_package_items WHERE package_id = p.id) b ON true
           WHERE p.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Trava o pacote (venda, uso, cancelamento) para o saldo não correr.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "SELECT id FROM client_packages WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PackageItem {
    pub id: Uuid,
    pub package_id: Uuid,
    pub service_id: Uuid,
    pub service_name: String,
    pub sessions: i32,
    pub used: i32,
    pub value_cents: i64,
}

pub async fn items(tx: &mut TenantTx, package: Uuid) -> DbResult<Vec<PackageItem>> {
    Ok(sqlx::query_as!(
        PackageItem,
        r#"SELECT i.id, i.package_id, i.service_id, s.name AS service_name, i.sessions, i.used, i.value_cents
           FROM client_package_items i JOIN services s ON s.id = i.service_id
           WHERE i.package_id = $1 ORDER BY i.sort_order"#,
        package
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn item(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<PackageItem>> {
    Ok(sqlx::query_as!(
        PackageItem,
        r#"SELECT i.id, i.package_id, i.service_id, s.name AS service_name, i.sessions, i.used, i.value_cents
           FROM client_package_items i JOIN services s ON s.id = i.service_id
           WHERE i.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Sessão disponível para a comanda: pacotes do cliente com saldo do serviço.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Available {
    pub package_id: Uuid,
    pub package_item_id: Uuid,
    pub package_name: String,
    pub service_id: Uuid,
    pub service_name: String,
    pub remaining: i32,
    pub sessions: i32,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub expires_on: Date,
    pub expired: bool,
}

pub async fn available(tx: &mut TenantTx, client: Uuid, today: Date) -> DbResult<Vec<Available>> {
    Ok(sqlx::query_as!(
        Available,
        r#"SELECT p.id AS package_id, i.id AS package_item_id, p.name AS package_name, i.service_id,
                  s.name AS service_name, (i.sessions - i.used) AS "remaining!", i.sessions, p.expires_on,
                  (p.expires_on < $2) AS "expired!"
           FROM client_package_items i
           JOIN client_packages p ON p.id = i.package_id
           JOIN services s ON s.id = i.service_id
           WHERE p.client_id = $1 AND p.cancelled_at IS NULL AND i.used < i.sessions
           ORDER BY (p.expires_on < $2), p.expires_on, s.name"#,
        client,
        today
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct NewPackage<'a> {
    pub id: Uuid,
    pub client_id: Uuid,
    pub template_id: Option<Uuid>,
    pub name: &'a str,
    pub price_cents: i64,
    pub sold_on: Date,
    pub expires_on: Date,
    pub seller_id: Option<Uuid>,
    pub order_id: Option<Uuid>,
    pub order_item_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
}

pub async fn insert(tx: &mut TenantTx, p: &NewPackage<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO client_packages (tenant_id, id, client_id, template_id, name, price_cents, sold_on, expires_on,
               seller_id, order_id, order_item_id, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
        tenant,
        p.id,
        p.client_id,
        p.template_id,
        p.name,
        p.price_cents,
        p.sold_on,
        p.expires_on,
        p.seller_id,
        p.order_id,
        p.order_item_id,
        p.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn insert_item(
    tx: &mut TenantTx,
    package: Uuid,
    id: Uuid,
    service: Uuid,
    sessions: i32,
    value_cents: i64,
    sort: i32,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO client_package_items (tenant_id, id, package_id, service_id, sessions, value_cents, sort_order)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        tenant,
        id,
        package,
        service,
        sessions,
        value_cents,
        sort
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub struct NewMove<'a> {
    pub package_id: Uuid,
    pub package_item_id: Uuid,
    pub kind: &'a str,
    pub sessions: i32,
    pub value_cents: i64,
    pub order_id: Option<Uuid>,
    pub order_item_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub notes: &'a str,
    pub created_by: Option<Uuid>,
}

/// Grava o movimento e atualiza o saldo do item na mesma transação. Para a
/// venda (`sale`) só registra: o saldo nasce com o item.
pub async fn add_move(tx: &mut TenantTx, m: &NewMove<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO package_movements (tenant_id, id, package_id, package_item_id, kind, sessions, value_cents,
               order_id, order_item_id, professional_id, notes, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
        tenant,
        Uuid::now_v7(),
        m.package_id,
        m.package_item_id,
        m.kind,
        m.sessions,
        m.value_cents,
        m.order_id,
        m.order_item_id,
        m.professional_id,
        m.notes,
        m.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    if m.kind != "sale" {
        sqlx::query!(
            r#"UPDATE client_package_items SET used = used - $2, version = version + 1, updated_at = now()
               WHERE id = $1"#,
            m.package_item_id,
            m.sessions
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Movement {
    pub id: Uuid,
    pub package_item_id: Uuid,
    pub service_name: String,
    pub kind: String,
    pub sessions: i32,
    pub value_cents: i64,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    pub professional_name: Option<String>,
    pub notes: String,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn movements(tx: &mut TenantTx, package: Uuid) -> DbResult<Vec<Movement>> {
    Ok(sqlx::query_as!(
        Movement,
        r#"SELECT m.id, m.package_item_id, s.name AS service_name, m.kind, m.sessions, m.value_cents, m.order_id,
                  o.number AS "order_number?", p.display_name AS "professional_name?", m.notes,
                  u.full_name AS "created_by_name?", m.created_at
           FROM package_movements m
           JOIN client_package_items i ON i.id = m.package_item_id
           JOIN services s ON s.id = i.service_id
           LEFT JOIN orders o ON o.id = m.order_id
           LEFT JOIN professionals p ON p.id = m.professional_id
           LEFT JOIN users u ON u.id = m.created_by
           WHERE m.package_id = $1
           ORDER BY m.created_at, m.id"#,
        package
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Usos de pacote de uma comanda (para estornar ao reabrir).
pub async fn order_uses(
    tx: &mut TenantTx,
    order: Uuid,
) -> DbResult<Vec<(Uuid, Uuid, i32, i64, Option<Uuid>)>> {
    let rows = sqlx::query!(
        r#"SELECT package_id, package_item_id, sum(sessions)::int AS "sessions!", sum(value_cents)::bigint AS "value!",
                  order_item_id
           FROM package_movements WHERE order_id = $1 AND kind IN ('use', 'reversal')
           GROUP BY package_id, package_item_id, order_item_id
           HAVING sum(sessions) <> 0"#,
        order
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.package_id,
                r.package_item_id,
                r.sessions,
                r.value,
                r.order_item_id,
            )
        })
        .collect())
}

/// Pacotes vendidos numa comanda (não cancelados).
pub async fn sold_in_order(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM client_packages WHERE order_id = $1 AND cancelled_at IS NULL",
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str, refund_cents: i64) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE client_packages SET cancelled_at = now(), cancel_reason = $2, refund_cents = $3,
                  version = version + 1, updated_at = now()
           WHERE id = $1 AND cancelled_at IS NULL"#,
        id,
        reason,
        refund_cents
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn set_expiry(tx: &mut TenantTx, id: Uuid, expires_on: Date) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE client_packages SET expires_on = $2, warned_at = NULL, version = version + 1, updated_at = now()
           WHERE id = $1"#,
        id,
        expires_on
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

// ---- Aviso de vencimento (PC-03) ----

pub async fn warn_days(tx: &mut TenantTx) -> DbResult<i32> {
    Ok(sqlx::query_scalar!("SELECT package_warn_days FROM tenants")
        .fetch_one(tx.conn())
        .await?)
}

pub async fn set_warn_days(tx: &mut TenantTx, days: i32) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET package_warn_days = $1, updated_at = now()",
        days
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub struct ToWarn {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub phone: Option<String>,
    pub name: String,
    pub expires_on: Date,
    pub remaining: i64,
}

/// Pacotes com saldo que vencem até `until` e ainda não foram avisados.
pub async fn to_warn(tx: &mut TenantTx, today: Date, until: Date) -> DbResult<Vec<ToWarn>> {
    Ok(sqlx::query_as!(
        ToWarn,
        r#"SELECT p.id, p.client_id, c.full_name AS client_name, c.phone, p.name, p.expires_on,
                  (SELECT sum(sessions - used) FROM client_package_items WHERE package_id = p.id)::bigint AS "remaining!"
           FROM client_packages p JOIN clients c ON c.id = p.client_id
           WHERE p.cancelled_at IS NULL AND p.warned_at IS NULL AND p.expires_on BETWEEN $1 AND $2
             AND c.anonymized_at IS NULL
             AND EXISTS (SELECT 1 FROM client_package_items i WHERE i.package_id = p.id AND i.used < i.sessions)"#,
        today,
        until
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn mark_warned(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE client_packages SET warned_at = now() WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
