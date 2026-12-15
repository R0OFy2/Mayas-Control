//! Estoque V1.5: pedidos de produto (ES-03), inventário por contagem
//! (ES-06), códigos de produto por fornecedor para a NF-e (ES-05) e avisos
//! de estoque já enviados.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---- Pedidos de produto ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ProductRequest {
    pub id: Uuid,
    pub number: i32,
    pub unit_id: Uuid,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub measure: String,
    pub qty_milli: i64,
    /// Saldo atual do produto na unidade.
    pub stock_milli: i64,
    pub notes: String,
    /// `open`, `picked`, `done` ou `cancelled`.
    pub status: String,
    pub requested_by: Option<Uuid>,
    pub requested_by_name: Option<String>,
    pub picked_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub picked_at: Option<OffsetDateTime>,
    pub done_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub done_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_request(
    tx: &mut TenantTx,
    id: Uuid,
    unit: Uuid,
    professional: Uuid,
    product: Uuid,
    qty_milli: i64,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO product_requests (tenant_id, id, number, unit_id, professional_id, product_id, qty_milli, notes, requested_by)
           VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM product_requests), $3, $4, $5, $6, $7, $8)"#,
        tenant,
        id,
        unit,
        professional,
        product,
        qty_milli,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Pedidos, do mais novo; filtra por situação e profissional.
pub async fn requests(
    tx: &mut TenantTx,
    status: Option<&str>,
    professional: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<ProductRequest>> {
    Ok(sqlx::query_as!(
        ProductRequest,
        r#"SELECT r.id, r.number, r.unit_id, r.professional_id, pr.display_name AS professional_name, r.product_id,
                  p.name AS product_name, p.measure, r.qty_milli,
                  COALESCE((SELECT qty_milli FROM stock_balances b WHERE b.unit_id = r.unit_id AND b.product_id = r.product_id), 0)::bigint AS "stock_milli!",
                  r.notes, r.status, r.requested_by, ru.full_name AS "requested_by_name?", pu.full_name AS "picked_by_name?",
                  r.picked_at, du.full_name AS "done_by_name?", r.done_at, r.cancel_reason, r.created_at
           FROM product_requests r
           JOIN professionals pr ON pr.id = r.professional_id
           JOIN products p ON p.id = r.product_id
           LEFT JOIN users ru ON ru.id = r.requested_by
           LEFT JOIN users pu ON pu.id = r.picked_by
           LEFT JOIN users du ON du.id = r.done_by
           WHERE ($1::text IS NULL OR r.status = $1)
             AND ($2::uuid IS NULL OR r.professional_id = $2)
             AND ($3::uuid IS NULL OR r.id = $3)
           ORDER BY CASE r.status WHEN 'open' THEN 0 WHEN 'picked' THEN 1 ELSE 2 END, r.created_at DESC
           LIMIT 300"#,
        status,
        professional,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Trava o pedido e devolve a situação.
pub async fn lock_request(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT status FROM product_requests WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn set_request_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    by: Option<Uuid>,
    reason: Option<&str>,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE product_requests SET status = $2,
               picked_by = CASE WHEN $2 = 'picked' THEN $3 WHEN $2 = 'open' THEN NULL ELSE picked_by END,
               picked_at = CASE WHEN $2 = 'picked' THEN now() WHEN $2 = 'open' THEN NULL ELSE picked_at END,
               done_by = CASE WHEN $2 = 'done' THEN $3 ELSE done_by END,
               done_at = CASE WHEN $2 = 'done' THEN now() ELSE done_at END,
               cancelled_by = CASE WHEN $2 = 'cancelled' THEN $3 ELSE cancelled_by END,
               cancelled_at = CASE WHEN $2 = 'cancelled' THEN now() ELSE cancelled_at END,
               cancel_reason = CASE WHEN $2 = 'cancelled' THEN $4 ELSE cancel_reason END
           WHERE id = $1"#,
        id,
        status,
        by,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Usuário ligado à profissional (para avisar que o pedido foi separado).
pub async fn professional_user(tx: &mut TenantTx, professional: Uuid) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT user_id FROM professionals WHERE id = $1",
        professional
    )
    .fetch_optional(tx.conn())
    .await?
    .flatten())
}

/// Usuários que cuidam do estoque: papéis de gestão/estoque e usuários de
/// profissionais marcadas como estoquistas.
pub async fn stock_keepers(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT u.id AS "id!" FROM users u
           WHERE u.active AND u.deleted_at IS NULL
             AND (u.role IN ('owner', 'manager', 'stock')
                  OR EXISTS (SELECT 1 FROM professionals p WHERE p.user_id = u.id AND p.is_stockist AND p.deleted_at IS NULL))"#
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Inventário ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct InventoryCount {
    pub id: Uuid,
    pub number: i32,
    pub unit_id: Uuid,
    pub unit_name: String,
    /// `open`, `closed` ou `cancelled`.
    pub status: String,
    pub notes: String,
    pub started_by_name: Option<String>,
    pub closed_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub closed_at: Option<OffsetDateTime>,
    pub counted: i64,
    pub differences: i64,
    /// Valor das diferenças pelo custo (negativo = falta).
    pub difference_cents: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn insert_count(
    tx: &mut TenantTx,
    id: Uuid,
    unit: Uuid,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO inventory_counts (tenant_id, id, number, unit_id, notes, started_by)
           VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM inventory_counts), $3, $4, $5)"#,
        tenant,
        id,
        unit,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn counts(tx: &mut TenantTx, id: Option<Uuid>) -> DbResult<Vec<InventoryCount>> {
    Ok(sqlx::query_as!(
        InventoryCount,
        r#"SELECT c.id, c.number, c.unit_id, un.name AS unit_name, c.status, c.notes,
                  su.full_name AS "started_by_name?", cu.full_name AS "closed_by_name?", c.closed_at,
                  (SELECT count(*) FROM inventory_count_items i WHERE i.count_id = c.id) AS "counted!",
                  (SELECT count(*) FROM inventory_count_items i WHERE i.count_id = c.id AND i.counted_milli <> i.expected_milli) AS "differences!",
                  COALESCE((SELECT sum((i.counted_milli - i.expected_milli) * p.cost_cents / p.content_milli)
                            FROM inventory_count_items i JOIN products p ON p.id = i.product_id
                            WHERE i.count_id = c.id), 0)::bigint AS "difference_cents!",
                  c.created_at
           FROM inventory_counts c
           JOIN units un ON un.id = c.unit_id
           LEFT JOIN users su ON su.id = c.started_by
           LEFT JOIN users cu ON cu.id = c.closed_by
           WHERE ($1::uuid IS NULL OR c.id = $1)
           ORDER BY c.created_at DESC LIMIT 100"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn lock_count(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<(String, Uuid)>> {
    Ok(sqlx::query!(
        "SELECT status, unit_id FROM inventory_counts WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.status, r.unit_id)))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CountLine {
    pub product_id: Uuid,
    pub name: String,
    pub brand_name: Option<String>,
    pub barcode: Option<String>,
    pub measure: String,
    pub content_milli: i64,
    pub cost_cents: i64,
    /// Saldo do sistema agora.
    pub stock_milli: i64,
    /// Preenchidos quando o item já foi contado.
    pub expected_milli: Option<i64>,
    pub counted_milli: Option<i64>,
    pub reason: Option<String>,
    pub reason_notes: Option<String>,
    pub counted_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub counted_at: Option<OffsetDateTime>,
}

/// Todos os produtos ativos com o que já foi contado neste inventário.
pub async fn count_lines(tx: &mut TenantTx, count: Uuid, unit: Uuid) -> DbResult<Vec<CountLine>> {
    Ok(sqlx::query_as!(
        CountLine,
        r#"SELECT p.id AS product_id, p.name, b.name AS "brand_name?", p.barcode, p.measure, p.content_milli, p.cost_cents,
                  COALESCE(sb.qty_milli, 0)::bigint AS "stock_milli!",
                  i.expected_milli AS "expected_milli?", i.counted_milli AS "counted_milli?", i.reason AS "reason?",
                  i.reason_notes AS "reason_notes?", u.full_name AS "counted_by_name?", i.counted_at AS "counted_at?"
           FROM products p
           LEFT JOIN brands b ON b.id = p.brand_id
           LEFT JOIN stock_balances sb ON sb.product_id = p.id AND sb.unit_id = $2
           LEFT JOIN inventory_count_items i ON i.product_id = p.id AND i.count_id = $1
           LEFT JOIN users u ON u.id = i.counted_by
           WHERE p.deleted_at IS NULL AND (p.active OR i.id IS NOT NULL)
           ORDER BY p.name"#,
        count,
        unit
    )
    .fetch_all(tx.conn())
    .await?)
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_count_item(
    tx: &mut TenantTx,
    count: Uuid,
    product: Uuid,
    expected: i64,
    counted: i64,
    reason: Option<&str>,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM inventory_count_items WHERE count_id = $1 AND product_id = $2",
        count,
        product
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        r#"INSERT INTO inventory_count_items (tenant_id, id, count_id, product_id, expected_milli, counted_milli, reason, reason_notes, counted_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        Uuid::now_v7(),
        count,
        product,
        expected,
        counted,
        reason,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn delete_count_item(tx: &mut TenantTx, count: Uuid, product: Uuid) -> DbResult<u64> {
    Ok(sqlx::query!(
        "DELETE FROM inventory_count_items WHERE count_id = $1 AND product_id = $2",
        count,
        product
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

pub async fn set_count_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE inventory_counts SET status = $2, closed_by = $3, closed_at = now() WHERE id = $1",
        id,
        status,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Códigos do fornecedor (NF-e) ----

/// Produto e fator lembrados para o código do item na nota do fornecedor.
pub async fn supplier_codes(
    tx: &mut TenantTx,
    supplier: Uuid,
) -> DbResult<Vec<(String, Uuid, i64)>> {
    Ok(sqlx::query!(
        r#"SELECT c.code, c.product_id, c.factor_milli FROM supplier_product_codes c
           JOIN products p ON p.id = c.product_id AND p.deleted_at IS NULL
           WHERE c.supplier_id = $1"#,
        supplier
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.code, r.product_id, r.factor_milli))
    .collect())
}

pub async fn save_supplier_code(
    tx: &mut TenantTx,
    supplier: Uuid,
    code: &str,
    product: Uuid,
    factor_milli: i64,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "DELETE FROM supplier_product_codes WHERE supplier_id = $1 AND code = $2",
        supplier,
        code
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "INSERT INTO supplier_product_codes (tenant_id, supplier_id, code, product_id, factor_milli) VALUES ($1, $2, $3, $4, $5)",
        tenant,
        supplier,
        code,
        product,
        factor_milli
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Fornecedor pelo CNPJ/CPF (só dígitos).
pub async fn supplier_by_document(tx: &mut TenantTx, document: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM suppliers WHERE document = $1 AND deleted_at IS NULL",
        document
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Compra não cancelada que já usou a chave da NF-e.
pub async fn purchase_by_nfe(tx: &mut TenantTx, key: &str) -> DbResult<Option<(Uuid, i32)>> {
    Ok(sqlx::query!(
        "SELECT id, number FROM purchases WHERE nfe_key = $1 AND status <> 'cancelled'",
        key
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.id, r.number)))
}

pub async fn set_purchase_nfe(
    tx: &mut TenantTx,
    id: Uuid,
    key: &str,
    dues: &serde_json::Value,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE purchases SET nfe_key = $2, nfe_dues = $3 WHERE id = $1",
        id,
        key,
        dues
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn purchase_nfe(
    tx: &mut TenantTx,
    id: Uuid,
) -> DbResult<(Option<String>, serde_json::Value)> {
    let r = sqlx::query!("SELECT nfe_key, nfe_dues FROM purchases WHERE id = $1", id)
        .fetch_one(tx.conn())
        .await?;
    Ok((r.nfe_key, r.nfe_dues))
}

// ---- Avisos ----

/// Marca o aviso como enviado; `false` se já tinha sido.
pub async fn claim_alert(tx: &mut TenantTx, key: &str) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query!(
        "INSERT INTO stock_alerts (tenant_id, key) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        tenant,
        key
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Esquece o aviso (o produto voltou ao mínimo e pode avisar de novo).
pub async fn release_alert(tx: &mut TenantTx, key: &str) -> DbResult<()> {
    sqlx::query!("DELETE FROM stock_alerts WHERE key = $1", key)
        .execute(tx.conn())
        .await?;
    Ok(())
}

/// Produtos abaixo do mínimo (somando as unidades) e os que voltaram.
pub async fn low_stock(tx: &mut TenantTx) -> DbResult<Vec<(Uuid, String, bool)>> {
    Ok(sqlx::query!(
        r#"SELECT p.id, p.name, (COALESCE(sum(b.qty_milli), 0) < p.min_stock_milli) AS "low!"
           FROM products p LEFT JOIN stock_balances b ON b.product_id = p.id
           WHERE p.deleted_at IS NULL AND p.active AND p.min_stock_milli > 0
           GROUP BY p.id, p.name, p.min_stock_milli"#
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.id, r.name, r.low))
    .collect())
}
