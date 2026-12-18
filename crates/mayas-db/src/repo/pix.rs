//! Cobranças Pix (FN-07). O webhook do banco chega sem sessão: `pix_directory`
//! (global) aponta o `txid` para o salão.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, PgPool, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Charge {
    pub id: Uuid,
    pub txid: String,
    pub order_id: Option<Uuid>,
    pub method_id: Uuid,
    pub amount_cents: i64,
    /// `pending`, `paid`, `expired` ou `used` (já virou pagamento da comanda).
    pub status: String,
    /// Pix copia e cola (BR Code).
    pub payload: String,
    pub provider: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub paid_at: Option<OffsetDateTime>,
    pub end_to_end_id: Option<String>,
    pub payer_name: Option<String>,
}

pub struct NewCharge<'a> {
    pub id: Uuid,
    pub txid: &'a str,
    pub order_id: Option<Uuid>,
    pub method_id: Uuid,
    pub amount_cents: i64,
    pub payload: &'a str,
    pub provider: &'a str,
    pub expires_at: OffsetDateTime,
    pub created_by: Option<Uuid>,
}

pub async fn insert(tx: &mut TenantTx, c: &NewCharge<'_>) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO pix_charges (tenant_id, id, txid, order_id, method_id, amount_cents, payload, provider, expires_at, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        t,
        c.id,
        c.txid,
        c.order_id,
        c.method_id,
        c.amount_cents,
        c.payload,
        c.provider,
        c.expires_at,
        c.created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    sqlx::query!(
        "INSERT INTO pix_directory (txid, tenant_id) VALUES ($1, $2)",
        c.txid,
        t
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Charge>> {
    Ok(sqlx::query_as!(
        Charge,
        r#"SELECT id, txid, order_id, method_id, amount_cents,
                  CASE WHEN status = 'pending' AND expires_at < now() THEN 'expired' ELSE status END AS "status!",
                  payload, provider, expires_at, paid_at, end_to_end_id, payer_name
           FROM pix_charges WHERE id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Salão dono do `txid` (consulta global, antes de abrir a transação do salão).
pub async fn tenant_of(pool: &PgPool, txid: &str) -> DbResult<Option<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT tenant_id FROM pix_directory WHERE txid = $1", txid)
            .fetch_optional(pool)
            .await?,
    )
}

/// Marca como pago se o valor conferir. Devolve o id da cobrança quando mudou.
pub async fn mark_paid(
    tx: &mut TenantTx,
    txid: &str,
    amount_cents: i64,
    e2e: &str,
    payer: Option<&str>,
    at: OffsetDateTime,
) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"UPDATE pix_charges SET status = 'paid', paid_at = $4, end_to_end_id = $3, payer_name = $5
           WHERE txid = $1 AND amount_cents = $2 AND status IN ('pending', 'expired')
           RETURNING id"#,
        txid,
        amount_cents,
        e2e,
        at,
        payer
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn mark_used(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE pix_charges SET status = 'used' WHERE id = $1 AND status = 'paid'",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

/// Volta a `paid` quando a comanda é reaberta (o dinheiro já entrou).
pub async fn release_order(tx: &mut TenantTx, order: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE pix_charges SET status = 'paid' WHERE order_id = $1 AND status = 'used'",
        order
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Cobranças pagas e ainda não usadas da comanda.
pub async fn paid_for_order(tx: &mut TenantTx, order: Uuid) -> DbResult<Vec<Charge>> {
    Ok(sqlx::query_as!(
        Charge,
        r#"SELECT id, txid, order_id, method_id, amount_cents, status AS "status!", payload, provider, expires_at, paid_at,
                  end_to_end_id, payer_name
           FROM pix_charges WHERE order_id = $1 AND status = 'paid' ORDER BY paid_at"#,
        order
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn link_payment(tx: &mut TenantTx, payment: Uuid, charge: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE order_payments SET pix_charge_id = $2 WHERE id = $1",
        payment,
        charge
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
