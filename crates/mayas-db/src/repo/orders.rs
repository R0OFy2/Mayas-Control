//! Comandas: cabeçalho, itens, gorjetas, pagamentos e comissões.

use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

/// Próximo número da sequência da unidade (CM-07). A linha do contador fica
/// travada até o fim da transação, então dois caixas nunca pegam o mesmo.
pub async fn next_number(tx: &mut TenantTx, unit: Uuid, kind: &str) -> DbResult<i64> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query_scalar!(
        r#"INSERT INTO unit_counters (tenant_id, id, unit_id, kind, next_value) VALUES ($1, $2, $3, $4, 2)
           ON CONFLICT (tenant_id, unit_id, kind) DO UPDATE SET next_value = unit_counters.next_value + 1
           RETURNING next_value - 1 AS "n!""#,
        tenant,
        Uuid::now_v7(),
        unit,
        kind
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Order {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub number: i64,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub client_phone: Option<String>,
    pub status: String,
    pub notes: String,
    pub discount_cents: i64,
    /// Cupom aplicado (MK-08) e o desconto dele (ao vivo na comanda aberta).
    pub coupon_id: Option<Uuid>,
    pub coupon_code: Option<String>,
    pub coupon_name: Option<String>,
    pub coupon_cents: i64,
    pub subtotal_cents: i64,
    pub item_discount_cents: i64,
    pub courtesy_cents: i64,
    pub total_cents: i64,
    pub tip_cents: i64,
    pub change_cents: i64,
    pub debt_cents: i64,
    pub opened_by: Option<Uuid>,
    pub opened_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub billed_at: Option<OffsetDateTime>,
    pub billed_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    /// Soma ao vivo dos itens (para a lista de comandas abertas).
    pub items_cents: i64,
    pub items_count: i64,
    /// Profissionais dos itens.
    pub professional_names: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OrderFilter {
    /// `open`, `billed` ou `cancelled`.
    pub status: Option<String>,
    /// Faturadas (ou abertas) a partir deste dia (fuso do salão).
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    pub client_id: Option<Uuid>,
    pub number: Option<i64>,
    pub limit: Option<i64>,
    /// Só desta unidade (ausente = a escolhida no topo ou todas).
    pub unit_id: Option<Uuid>,
}

#[allow(clippy::too_many_arguments)]
pub async fn list(
    tx: &mut TenantTx,
    tz: &str,
    f: &OrderFilter,
    professional: Option<Uuid>,
    opened_by: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<Order>> {
    Ok(sqlx::query_as!(
        Order,
        r#"SELECT o.id, o.unit_id, o.number, o.client_id, c.full_name AS "client_name?", c.phone AS "client_phone?",
                  o.status, o.notes, o.discount_cents, o.coupon_id, cp.code AS "coupon_code?", cp.name AS "coupon_name?",
                  o.coupon_cents, o.subtotal_cents, o.item_discount_cents, o.courtesy_cents,
                  o.total_cents, o.tip_cents, o.change_cents, o.debt_cents, o.opened_by, ou.full_name AS "opened_by_name?",
                  o.billed_at, bu.full_name AS "billed_by_name?", o.cancelled_at, o.cancel_reason,
                  greatest(coalesce((SELECT sum(CASE WHEN i.courtesy THEN 0 ELSE
                               round(i.unit_price_cents::numeric * i.qty_milli / 1000) - i.discount_cents END)
                            FROM order_items i WHERE i.order_id = o.id), 0) - o.discount_cents, 0)::bigint AS "items_cents!",
                  (SELECT count(*) FROM order_items i WHERE i.order_id = o.id) AS "items_count!",
                  coalesce((SELECT array_agg(DISTINCT p.display_name) FROM order_items i
                            JOIN professionals p ON p.id = i.professional_id WHERE i.order_id = o.id), '{}') AS "professional_names!",
                  o.created_at, o.version
           FROM orders o
           LEFT JOIN clients c ON c.id = o.client_id
           LEFT JOIN promotions cp ON cp.id = o.coupon_id
           LEFT JOIN users ou ON ou.id = o.opened_by
           LEFT JOIN users bu ON bu.id = o.billed_by
           WHERE ($1::uuid IS NULL OR o.id = $1)
             AND ($2::text IS NULL OR o.status = $2)
             AND ($3::date IS NULL OR coalesce(o.billed_at, o.created_at) >= ($3::date::timestamp AT TIME ZONE $9))
             AND ($4::date IS NULL OR coalesce(o.billed_at, o.created_at) < (($4::date + 1)::timestamp AT TIME ZONE $9))
             AND ($5::uuid IS NULL OR o.client_id = $5)
             AND ($6::bigint IS NULL OR o.number = $6)
             AND ($7::uuid IS NULL OR o.opened_by = $8 OR EXISTS (
                    SELECT 1 FROM order_items i WHERE i.order_id = o.id AND (i.professional_id = $7 OR i.assistant_id = $7)))
             AND ($11::uuid IS NULL OR o.unit_id = $11)
           ORDER BY CASE WHEN o.status = 'open' THEN o.created_at END ASC, coalesce(o.billed_at, o.created_at) DESC
           LIMIT $10"#,
        id,
        f.status,
        f.from,
        f.to,
        f.client_id,
        f.number,
        professional,
        opened_by,
        tz,
        f.limit.unwrap_or(200).clamp(1, 500),
        f.unit_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Order>> {
    Ok(
        list(tx, "UTC", &OrderFilter::default(), None, None, Some(id))
            .await?
            .into_iter()
            .next(),
    )
}

/// Trava a comanda para faturar, editar ou reabrir.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<(String, i64)>> {
    let r = sqlx::query!(
        "SELECT status, version FROM orders WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.map(|r| (r.status, r.version)))
}

pub async fn create(
    tx: &mut TenantTx,
    id: Uuid,
    unit: Uuid,
    number: i64,
    client: Option<Uuid>,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO orders (tenant_id, id, unit_id, number, client_id, notes, opened_by) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        tenant,
        id,
        unit,
        number,
        client,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_header(
    tx: &mut TenantTx,
    id: Uuid,
    client: Option<Uuid>,
    notes: &str,
    discount_cents: i64,
    expected: i64,
) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE orders SET client_id = $3, notes = $4, discount_cents = $5 WHERE id = $1 AND version = $2 AND status = 'open'",
        id,
        expected,
        client,
        notes,
        discount_cents
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub async fn touch(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!("UPDATE orders SET updated_at = now() WHERE id = $1", id)
        .execute(tx.conn())
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OrderItem {
    pub id: Uuid,
    pub order_id: Uuid,
    pub kind: String,
    pub service_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    pub description: String,
    pub professional_id: Option<Uuid>,
    pub professional_name: Option<String>,
    pub assistant_id: Option<Uuid>,
    pub assistant_name: Option<String>,
    pub qty_milli: i64,
    pub unit_price_cents: i64,
    pub discount_cents: i64,
    pub courtesy: bool,
    pub appointment_item_id: Option<Uuid>,
    /// Venda de pacote: o modelo vendido.
    pub package_template_id: Option<Uuid>,
    /// Sessão de pacote usada neste serviço.
    pub package_item_id: Option<Uuid>,
    pub package_name: Option<String>,
    /// Assinatura do cliente que cobre este serviço (PC-04).
    pub membership_id: Option<Uuid>,
    pub membership_name: Option<String>,
    /// Promoção automática que deu o desconto do item.
    pub promotion_id: Option<Uuid>,
    pub promotion_name: Option<String>,
    pub sort_order: i32,
    pub general_discount_cents: i64,
    pub net_cents: i64,
    pub cost_cents: i64,
    /// Cashback que o item gerou no faturamento (MK-10).
    pub cashback_cents: i64,
    pub version: i64,
}

pub async fn items(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<OrderItem>> {
    Ok(sqlx::query_as!(
        OrderItem,
        r#"SELECT i.id, i.order_id, i.kind, i.service_id, i.product_id, i.description, i.professional_id,
                  p.display_name AS "professional_name?", i.assistant_id, a.display_name AS "assistant_name?",
                  i.qty_milli, i.unit_price_cents, i.discount_cents, i.courtesy, i.appointment_item_id,
                  i.package_template_id, i.package_item_id, cp.name AS "package_name?",
                  mu.membership_id AS "membership_id?", ms.name AS "membership_name?",
                  i.promotion_id, pr.name AS "promotion_name?", i.sort_order,
                  i.general_discount_cents, i.net_cents, i.cost_cents, i.cashback_cents, i.version
           FROM order_items i
           LEFT JOIN professionals p ON p.id = i.professional_id
           LEFT JOIN professionals a ON a.id = i.assistant_id
           LEFT JOIN client_package_items cpi ON cpi.id = i.package_item_id
           LEFT JOIN client_packages cp ON cp.id = cpi.package_id
           LEFT JOIN promotions pr ON pr.id = i.promotion_id
           LEFT JOIN membership_uses mu ON mu.order_item_id = i.id
           LEFT JOIN memberships ms ON ms.id = mu.membership_id
           WHERE i.order_id = $1 ORDER BY i.sort_order, i.created_at"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone)]
pub struct ItemFields<'a> {
    pub kind: &'a str,
    pub service_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    pub description: &'a str,
    pub professional_id: Option<Uuid>,
    pub assistant_id: Option<Uuid>,
    pub qty_milli: i64,
    pub unit_price_cents: i64,
    pub discount_cents: i64,
    pub courtesy: bool,
    pub appointment_item_id: Option<Uuid>,
    pub package_template_id: Option<Uuid>,
    pub package_item_id: Option<Uuid>,
    pub promotion_id: Option<Uuid>,
}

pub async fn insert_item(
    tx: &mut TenantTx,
    order: Uuid,
    id: Uuid,
    f: &ItemFields<'_>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO order_items (tenant_id, id, order_id, kind, service_id, product_id, description, professional_id,
               assistant_id, qty_milli, unit_price_cents, discount_cents, courtesy, appointment_item_id,
               package_template_id, package_item_id, promotion_id, sort_order)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
                   coalesce((SELECT max(sort_order) + 1 FROM order_items WHERE order_id = $3), 0))"#,
        tenant,
        id,
        order,
        f.kind,
        f.service_id,
        f.product_id,
        f.description,
        f.professional_id,
        f.assistant_id,
        f.qty_milli,
        f.unit_price_cents,
        f.discount_cents,
        f.courtesy,
        f.appointment_item_id,
        f.package_template_id,
        f.package_item_id,
        f.promotion_id
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_item(tx: &mut TenantTx, id: Uuid, f: &ItemFields<'_>) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE order_items SET description = $2, professional_id = $3, assistant_id = $4, qty_milli = $5,
                  unit_price_cents = $6, discount_cents = $7, courtesy = $8, package_item_id = $9,
                  promotion_id = $10
           WHERE id = $1"#,
        id,
        f.description,
        f.professional_id,
        f.assistant_id,
        f.qty_milli,
        f.unit_price_cents,
        f.discount_cents,
        f.courtesy,
        f.package_item_id,
        f.promotion_id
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

pub async fn delete_item(tx: &mut TenantTx, order: Uuid, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "DELETE FROM order_items WHERE id = $1 AND order_id = $2",
        id,
        order
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Fotografia do faturamento em cada item.
pub async fn snapshot_item(
    tx: &mut TenantTx,
    id: Uuid,
    general_discount: i64,
    net: i64,
    cost: i64,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_items SET general_discount_cents = $2, net_cents = $3, cost_cents = $4 WHERE id = $1",
        id,
        general_discount,
        net,
        cost
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Tip {
    pub professional_id: Uuid,
    pub professional_name: String,
    pub amount_cents: i64,
}

pub async fn tips(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<Tip>> {
    Ok(sqlx::query_as!(
        Tip,
        r#"SELECT t.professional_id, p.display_name AS professional_name, t.amount_cents
           FROM order_tips t JOIN professionals p ON p.id = t.professional_id
           WHERE t.order_id = $1 ORDER BY p.display_name"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_tips(tx: &mut TenantTx, order: Uuid, tips: &[(Uuid, i64)]) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!("DELETE FROM order_tips WHERE order_id = $1", order)
        .execute(tx.conn())
        .await?;
    for (p, v) in tips {
        sqlx::query!(
            "INSERT INTO order_tips (tenant_id, order_id, professional_id, amount_cents) VALUES ($1, $2, $3, $4)",
            tenant,
            order,
            p,
            v
        )
        .execute(tx.conn())
        .await
        .map_err(DbError::from_write)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OrderPayment {
    pub id: Uuid,
    pub kind: String,
    pub method_id: Option<Uuid>,
    pub method_name: Option<String>,
    pub method_kind: Option<String>,
    pub amount_cents: i64,
    pub installments: i32,
    pub fee_cents: i64,
    pub payer_name: Option<String>,
    pub card_brand: Option<String>,
    pub card_nsu: Option<String>,
    pub card_auth: Option<String>,
    pub card_last4: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub voided_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn payments(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<OrderPayment>> {
    Ok(sqlx::query_as!(
        OrderPayment,
        r#"SELECT p.id, p.kind, p.method_id, m.name AS "method_name?", m.kind AS "method_kind?", p.amount_cents,
                  p.installments, p.fee_cents, p.payer_name, p.card_brand, p.card_nsu, p.card_auth, p.card_last4, p.voided_at, p.created_at
           FROM order_payments p LEFT JOIN payment_methods m ON m.id = p.method_id
           WHERE p.order_id = $1 ORDER BY p.created_at, p.id"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Dados da maquininha (bandeira, NSU, autorização, final do cartão).
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::ToSchema)]
pub struct CardData {
    pub brand: Option<String>,
    pub nsu: Option<String>,
    pub auth_code: Option<String>,
    pub last4: Option<String>,
}

pub async fn set_card(tx: &mut TenantTx, payment: Uuid, c: &CardData) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_payments SET card_brand = $2, card_nsu = $3, card_auth = $4, card_last4 = $5 WHERE id = $1",
        payment,
        c.brand,
        c.nsu,
        c.auth_code,
        c.last4
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_payment(
    tx: &mut TenantTx,
    id: Uuid,
    order: Uuid,
    kind: &str,
    method: Option<Uuid>,
    amount: i64,
    installments: i32,
    fee: i64,
    payer: Option<&str>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO order_payments (tenant_id, id, order_id, kind, method_id, amount_cents, installments, fee_cents, payer_name)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        id,
        order,
        kind,
        method,
        amount,
        installments,
        fee,
        payer
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn void_payments(tx: &mut TenantTx, order: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_payments SET voided_at = now() WHERE order_id = $1 AND voided_at IS NULL",
        order
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BillSnapshot {
    pub subtotal_cents: i64,
    pub item_discount_cents: i64,
    pub courtesy_cents: i64,
    pub total_cents: i64,
    pub tip_cents: i64,
    pub change_cents: i64,
    pub debt_cents: i64,
}

pub async fn mark_billed(
    tx: &mut TenantTx,
    id: Uuid,
    s: &BillSnapshot,
    by: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE orders SET status = 'billed', subtotal_cents = $2, item_discount_cents = $3, courtesy_cents = $4,
                  total_cents = $5, tip_cents = $6, change_cents = $7, debt_cents = $8, billed_at = now(), billed_by = $9
           WHERE id = $1"#,
        id,
        s.subtotal_cents,
        s.item_discount_cents,
        s.courtesy_cents,
        s.total_cents,
        s.tip_cents,
        s.change_cents,
        s.debt_cents,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn reopen(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE orders SET status = 'open', billed_at = NULL, billed_by = NULL, change_cents = 0, debt_cents = 0, tip_cents = 0
           WHERE id = $1"#,
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE orders SET status = 'cancelled', cancelled_at = now(), cancel_reason = $2 WHERE id = $1",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Comissões ----

#[derive(Debug, Clone)]
pub struct NewCommission<'a> {
    pub professional_id: Uuid,
    pub order_id: Uuid,
    pub order_item_id: Option<Uuid>,
    pub kind: &'a str,
    pub base_cents: i64,
    pub rate_bp: i32,
    pub amount_cents: i64,
    pub competence_on: Date,
    pub detail: serde_json::Value,
}

pub async fn add_commission(tx: &mut TenantTx, c: &NewCommission<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO commission_entries (tenant_id, id, professional_id, order_id, order_item_id, kind, base_cents,
               rate_bp, amount_cents, competence_on, detail)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
        tenant,
        Uuid::now_v7(),
        c.professional_id,
        c.order_id,
        c.order_item_id,
        c.kind,
        c.base_cents,
        c.rate_bp,
        c.amount_cents,
        c.competence_on,
        Json(&c.detail) as _
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommissionEntry {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub order_item_id: Option<Uuid>,
    pub kind: String,
    pub base_cents: i64,
    pub rate_bp: i32,
    pub amount_cents: i64,
    pub status: String,
    #[schema(value_type = Object)]
    pub detail: Json<serde_json::Value>,
}

pub async fn order_commissions(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<CommissionEntry>> {
    Ok(sqlx::query_as!(
        CommissionEntry,
        r#"SELECT e.id, e.professional_id, p.display_name AS professional_name, e.order_item_id, e.kind, e.base_cents,
                  e.rate_bp, e.amount_cents, e.status, e.detail AS "detail: Json<serde_json::Value>"
           FROM commission_entries e JOIN professionals p ON p.id = e.professional_id
           WHERE e.order_id = $1 AND e.status <> 'reversed' ORDER BY e.created_at"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Estorna as comissões ainda não fechadas. Devolve quantas já estavam
/// fechadas ou pagas (nesse caso nada muda e a comanda não reabre).
pub async fn reverse_commissions(tx: &mut TenantTx, order: Uuid) -> DbResult<i64> {
    let locked = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM commission_entries WHERE order_id = $1 AND status IN ('closed', 'paid')"#,
        order
    )
    .fetch_one(tx.conn())
    .await?;
    if locked > 0 {
        return Ok(locked);
    }
    sqlx::query!("UPDATE commission_entries SET status = 'reversed' WHERE order_id = $1 AND status = 'pending'", order)
        .execute(tx.conn())
        .await?;
    Ok(0)
}

/// Data e hora do faturamento no fuso do salão (dd/mm/aaaa hh:mm).
pub async fn billed_local(tx: &mut TenantTx, id: Uuid, tz: &str) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT to_char(billed_at AT TIME ZONE $2, 'DD/MM/YYYY HH24:MI') AS "s?" FROM orders WHERE id = $1"#,
        id,
        tz
    )
    .fetch_optional(tx.conn())
    .await?
    .flatten())
}
