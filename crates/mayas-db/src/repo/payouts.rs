//! Repasse de comissões por Pix (CO-07): chaves das profissionais, lotes e
//! cada Pix enviado.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PixKey {
    pub professional_id: Uuid,
    pub key_type: String,
    pub key: String,
    pub holder_name: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

pub async fn key(tx: &mut TenantTx, professional: Uuid) -> DbResult<Option<PixKey>> {
    Ok(sqlx::query_as!(
        PixKey,
        "SELECT professional_id, key_type, key, holder_name, updated_at
           FROM professional_pix_keys WHERE professional_id = $1",
        professional
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn keys(tx: &mut TenantTx, professionals: &[Uuid]) -> DbResult<Vec<PixKey>> {
    Ok(sqlx::query_as!(
        PixKey,
        "SELECT professional_id, key_type, key, holder_name, updated_at
           FROM professional_pix_keys WHERE professional_id = ANY($1)",
        professionals
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_key(
    tx: &mut TenantTx,
    professional: Uuid,
    key_type: &str,
    key: &str,
    holder: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO professional_pix_keys (tenant_id, professional_id, key_type, key, holder_name, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (tenant_id, professional_id) DO UPDATE
            SET key_type = EXCLUDED.key_type, key = EXCLUDED.key,
                holder_name = EXCLUDED.holder_name, updated_by = EXCLUDED.updated_by",
        tenant,
        professional,
        key_type,
        key,
        holder,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn delete_key(tx: &mut TenantTx, professional: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "DELETE FROM professional_pix_keys WHERE professional_id = $1",
        professional
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

pub async fn insert_batch(
    tx: &mut TenantTx,
    id: Uuid,
    account: Uuid,
    total_cents: i64,
    items: i32,
    provider: &str,
    by: Option<Uuid>,
) -> DbResult<i32> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query_scalar!(
        "INSERT INTO payout_batches (tenant_id, id, number, account_id, total_cents, items, provider, created_by)
         VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM payout_batches), $3, $4, $5, $6, $7)
         RETURNING number",
        tenant,
        id,
        account,
        total_cents,
        items,
        provider,
        by
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)
}

pub struct NewPayout<'a> {
    pub id: Uuid,
    pub batch_id: Uuid,
    pub closing_id: Uuid,
    pub professional_id: Uuid,
    pub key_type: &'a str,
    pub key: &'a str,
    pub amount_cents: i64,
}

/// `Conflict` = o fechamento já tem um Pix vivo (trava contra pagamento duplo).
pub async fn insert(tx: &mut TenantTx, p: &NewPayout<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO payouts (tenant_id, id, batch_id, closing_id, professional_id, key_type, key, amount_cents)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        tenant,
        p.id,
        p.batch_id,
        p.closing_id,
        p.professional_id,
        p.key_type,
        p.key,
        p.amount_cents
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Payout {
    pub id: Uuid,
    pub batch_id: Uuid,
    pub batch_number: i32,
    pub account_id: Uuid,
    pub closing_id: Uuid,
    pub closing_number: i32,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_phone: Option<String>,
    pub key_type: String,
    pub key: String,
    pub amount_cents: i64,
    pub status: String,
    pub provider_id: Option<String>,
    pub end_to_end_id: Option<String>,
    pub error: Option<String>,
    pub attempts: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub sent_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Payout>> {
    Ok(sqlx::query_as!(
        Payout,
        r#"SELECT p.id, p.batch_id, b.number AS batch_number, b.account_id, p.closing_id, c.number AS closing_number,
                  p.professional_id, pr.display_name AS professional_name, pr.phone AS professional_phone,
                  p.key_type, p.key, p.amount_cents, p.status, p.provider_id, p.end_to_end_id, p.error,
                  p.attempts, p.sent_at, p.created_at
             FROM payouts p
             JOIN payout_batches b ON b.id = p.batch_id
             JOIN commission_closings c ON c.id = p.closing_id
             JOIN professionals pr ON pr.id = p.professional_id
            WHERE p.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Filtro: lote, fechamento, ou só os pendentes (rotina).
pub async fn list(
    tx: &mut TenantTx,
    batch: Option<Uuid>,
    closing: Option<Uuid>,
    pending_only: bool,
) -> DbResult<Vec<Payout>> {
    Ok(sqlx::query_as!(
        Payout,
        r#"SELECT p.id, p.batch_id, b.number AS batch_number, b.account_id, p.closing_id, c.number AS closing_number,
                  p.professional_id, pr.display_name AS professional_name, pr.phone AS professional_phone,
                  p.key_type, p.key, p.amount_cents, p.status, p.provider_id, p.end_to_end_id, p.error,
                  p.attempts, p.sent_at, p.created_at
             FROM payouts p
             JOIN payout_batches b ON b.id = p.batch_id
             JOIN commission_closings c ON c.id = p.closing_id
             JOIN professionals pr ON pr.id = p.professional_id
            WHERE ($1::uuid IS NULL OR p.batch_id = $1)
              AND ($2::uuid IS NULL OR p.closing_id = $2)
              AND (NOT $3 OR p.status = 'pending')
            ORDER BY p.created_at DESC, pr.display_name"#,
        batch,
        closing,
        pending_only
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Fechamentos com Pix vivo (pendente ou enviado), entre os pedidos.
pub async fn live_closings(tx: &mut TenantTx, closings: &[Uuid]) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT closing_id FROM payouts WHERE closing_id = ANY($1) AND status <> 'failed'",
        closings
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT status FROM payouts WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(tx.conn())
            .await?,
    )
}

pub async fn set_sent(
    tx: &mut TenantTx,
    id: Uuid,
    e2e: &str,
    transaction: Option<Uuid>,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE payouts SET status = 'sent', end_to_end_id = $2, transaction_id = $3, sent_at = now(),
                attempts = attempts + 1, error = NULL
          WHERE id = $1 AND status = 'pending'",
        id,
        e2e,
        transaction
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

pub async fn set_pending(tx: &mut TenantTx, id: Uuid, provider_id: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE payouts SET provider_id = $2, attempts = attempts + 1 WHERE id = $1 AND status = 'pending'",
        id,
        provider_id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_failed(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE payouts SET status = 'failed', error = $2, attempts = attempts + 1
          WHERE id = $1 AND status = 'pending'",
        id,
        reason
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        > 0)
}

/// Falha de comunicação: continua pendente, guarda o erro para a tela.
pub async fn note_error(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE payouts SET error = $2, attempts = attempts + 1 WHERE id = $1 AND status = 'pending'",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Batch {
    pub id: Uuid,
    pub number: i32,
    pub account_id: Uuid,
    pub account_name: String,
    pub total_cents: i64,
    pub items: i32,
    pub sent: i64,
    pub pending: i64,
    pub failed: i64,
    pub sent_cents: i64,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

pub async fn batches(tx: &mut TenantTx, limit: i64) -> DbResult<Vec<Batch>> {
    Ok(sqlx::query_as!(
        Batch,
        r#"SELECT b.id, b.number, b.account_id, a.name AS account_name, b.total_cents, b.items,
                  count(*) FILTER (WHERE p.status = 'sent') AS "sent!",
                  count(*) FILTER (WHERE p.status = 'pending') AS "pending!",
                  count(*) FILTER (WHERE p.status = 'failed') AS "failed!",
                  COALESCE(sum(p.amount_cents) FILTER (WHERE p.status = 'sent'), 0)::bigint AS "sent_cents!",
                  u.full_name AS "created_by_name?", b.created_at
             FROM payout_batches b
             JOIN finance_accounts a ON a.id = b.account_id
             LEFT JOIN payouts p ON p.batch_id = b.id
             LEFT JOIN users u ON u.id = b.created_by
            GROUP BY b.id, a.name, u.full_name
            ORDER BY b.number DESC
            LIMIT $1"#,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}
