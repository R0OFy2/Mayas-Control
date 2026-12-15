//! Cashback por item (MK-10): regras do salão, percentual por serviço ou
//! produto e números do programa. O saldo de cada cliente continua em
//! `client_ledger` (carteira `cashback`, com validade).

use std::collections::HashMap;

use mayas_domain::cashback::Settings;
use mayas_domain::clients::{self as cdom, LedgerEntry};
use serde::Serialize;
use sqlx::types::Json;
use time::Date;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT cashback_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET cashback_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Item {
    /// service ou product.
    pub kind: String,
    pub id: Uuid,
    pub name: String,
    pub category: Option<String>,
    pub price_cents: i64,
    /// Percentual próprio; vazio = padrão do salão.
    pub cashback_bp: Option<i32>,
}

/// Serviços e produtos de venda ativos, com o percentual de cada um.
pub async fn items(tx: &mut TenantTx) -> DbResult<Vec<Item>> {
    Ok(sqlx::query_as!(
        Item,
        r#"SELECT kind AS "kind!", id AS "id!", name AS "name!", category, price_cents AS "price_cents!", cashback_bp
           FROM (
               SELECT 'service' AS kind, s.id, s.name, c.name AS category, s.price_cents, s.cashback_bp
               FROM services s LEFT JOIN catalog_categories c ON c.id = s.category_id
               WHERE s.deleted_at IS NULL AND s.active
               UNION ALL
               SELECT 'product', p.id, p.name, c.name, p.sale_price_cents, p.cashback_bp
               FROM products p LEFT JOIN catalog_categories c ON c.id = p.category_id
               WHERE p.deleted_at IS NULL AND p.active AND p.sellable
           ) t
           ORDER BY kind DESC, category NULLS LAST, lower(name)"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Grava o percentual de um item. Devolve o anterior (`None` se não achou).
pub async fn set_rate(
    tx: &mut TenantTx,
    kind: &str,
    id: Uuid,
    bp: Option<i32>,
) -> DbResult<Option<(String, Option<i32>)>> {
    let before = if kind == "service" {
        sqlx::query!(
            "SELECT name, cashback_bp FROM services WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
            id
        )
        .fetch_optional(tx.conn())
        .await?
        .map(|r| (r.name, r.cashback_bp))
    } else {
        sqlx::query!(
            "SELECT name, cashback_bp FROM products WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
            id
        )
        .fetch_optional(tx.conn())
        .await?
        .map(|r| (r.name, r.cashback_bp))
    };
    if before.is_none() {
        return Ok(None);
    }
    if kind == "service" {
        sqlx::query!("UPDATE services SET cashback_bp = $2 WHERE id = $1", id, bp)
            .execute(tx.conn())
            .await?;
    } else {
        sqlx::query!("UPDATE products SET cashback_bp = $2 WHERE id = $1", id, bp)
            .execute(tx.conn())
            .await?;
    }
    Ok(before)
}

/// Percentual próprio dos serviços e produtos pedidos.
pub async fn rates(
    tx: &mut TenantTx,
    services: &[Uuid],
    products: &[Uuid],
) -> DbResult<HashMap<Uuid, Option<i32>>> {
    let mut out = HashMap::new();
    for r in sqlx::query!(
        "SELECT id, cashback_bp FROM services WHERE id = ANY($1)",
        services
    )
    .fetch_all(tx.conn())
    .await?
    {
        out.insert(r.id, r.cashback_bp);
    }
    for r in sqlx::query!(
        "SELECT id, cashback_bp FROM products WHERE id = ANY($1)",
        products
    )
    .fetch_all(tx.conn())
    .await?
    {
        out.insert(r.id, r.cashback_bp);
    }
    Ok(out)
}

/// Fotografia do que a comanda gerou.
pub async fn set_earned(tx: &mut TenantTx, order: Uuid, per_item: &[(Uuid, i64)]) -> DbResult<i64> {
    for (item, cents) in per_item {
        sqlx::query!(
            "UPDATE order_items SET cashback_cents = $2 WHERE id = $1",
            item,
            cents
        )
        .execute(tx.conn())
        .await?;
    }
    let total: i64 = per_item.iter().map(|x| x.1).sum();
    sqlx::query!(
        "UPDATE orders SET cashback_earned_cents = $2 WHERE id = $1",
        order,
        total
    )
    .execute(tx.conn())
    .await?;
    Ok(total)
}

pub async fn earned(tx: &mut TenantTx, order: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        "SELECT cashback_earned_cents FROM orders WHERE id = $1",
        order
    )
    .fetch_optional(tx.conn())
    .await?
    .unwrap_or(0))
}

/// Comanda reaberta: zera o que ela tinha gerado.
pub async fn clear_earned(tx: &mut TenantTx, order: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_items SET cashback_cents = 0 WHERE order_id = $1 AND cashback_cents <> 0",
        order
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE orders SET cashback_earned_cents = 0 WHERE id = $1",
        order
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Validade para devolver cashback usado numa comanda reaberta: a mais
/// longa entre os créditos da cliente (sem créditos com validade, nenhuma).
pub async fn refund_expiry(tx: &mut TenantTx, client: Uuid) -> DbResult<Option<Date>> {
    Ok(sqlx::query_scalar!(
        "SELECT max(expires_on) FROM client_ledger
         WHERE client_id = $1 AND wallet = 'cashback' AND amount_cents > 0",
        client
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Copy, Default, Serialize, utoipa::ToSchema)]
pub struct Summary {
    /// Saldo válido somado de todas as clientes (o que o salão "deve").
    pub outstanding_cents: i64,
    pub clients_with_balance: i64,
    /// Vence nos próximos 30 dias (ainda não usado).
    pub expiring_30d_cents: i64,
    /// Gerado e usado no mês corrente.
    pub earned_month_cents: i64,
    pub used_month_cents: i64,
}

fn epoch_day(d: Date) -> i64 {
    i64::from(d.to_julian_day()) - 2_440_588
}

/// Números do programa. `month_start` é o 1º dia do mês local.
pub async fn summary(tx: &mut TenantTx, today: Date, month_start: Date) -> DbResult<Summary> {
    let rows = sqlx::query!(
        r#"SELECT client_id, amount_cents, expires_on, created_at FROM client_ledger
           WHERE wallet = 'cashback' ORDER BY client_id, created_at, id"#
    )
    .fetch_all(tx.conn())
    .await?;
    let mut per: HashMap<Uuid, Vec<LedgerEntry>> = HashMap::new();
    for r in &rows {
        per.entry(r.client_id).or_default().push(LedgerEntry {
            amount_cents: r.amount_cents,
            expires_on_day: r.expires_on.map(epoch_day),
            day: epoch_day(r.created_at.date()),
        });
    }
    let t = epoch_day(today);
    let mut s = Summary::default();
    for entries in per.values() {
        let now = cdom::wallet_balance(entries, t);
        if now > 0 {
            s.outstanding_cents += now;
            s.clients_with_balance += 1;
            // O que ainda vale hoje mas não valerá daqui a 30 dias.
            let later = cdom::wallet_balance(entries, t + 30);
            s.expiring_30d_cents += (now - later).max(0);
        }
    }
    let start = month_start.midnight().assume_utc();
    let r = sqlx::query!(
        r#"SELECT coalesce(sum(amount_cents) FILTER (WHERE amount_cents > 0 AND source_type = 'order'
                                                      AND reason NOT LIKE 'Estorno%'), 0)::bigint AS "earned!",
                  (coalesce(-sum(amount_cents) FILTER (WHERE amount_cents < 0 AND source_type = 'order'
                                                        AND reason NOT LIKE 'Estorno%'), 0)
                   - coalesce(sum(amount_cents) FILTER (WHERE amount_cents > 0 AND source_type = 'order'
                                                        AND reason LIKE 'Estorno da comanda%'), 0))::bigint AS "used!"
           FROM client_ledger WHERE wallet = 'cashback' AND created_at >= $1"#,
        start
    )
    .fetch_one(tx.conn())
    .await?;
    s.earned_month_cents = r.earned;
    s.used_month_cents = r.used;
    Ok(s)
}
