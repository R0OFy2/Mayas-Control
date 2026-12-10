//! Página pública do salão e reserva online (MK-01 a MK-03, FN-12).

use mayas_domain::booking::{BookingSettings, PublicPage};
use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, PgPool, TenantTx};

/// Salão pelo endereço público. Fora de transação de tenant.
pub async fn tenant_by_slug(pool: &PgPool, slug: &str) -> DbResult<Option<(Uuid, String)>> {
    let r = sqlx::query!(
        "SELECT tenant_id, status FROM tenant_directory WHERE slug = $1",
        slug
    )
    .fetch_optional(pool)
    .await?;
    Ok(r.map(|r| (r.tenant_id, r.status)))
}

pub async fn page(tx: &mut TenantTx) -> DbResult<PublicPage> {
    let v =
        sqlx::query_scalar!(r#"SELECT public_page AS "p: Json<serde_json::Value>" FROM tenants"#)
            .fetch_one(tx.conn())
            .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_page(tx: &mut TenantTx, p: &PublicPage) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET public_page = $1",
        Json(p) as Json<&PublicPage>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn settings(tx: &mut TenantTx) -> DbResult<BookingSettings> {
    let v = sqlx::query_scalar!(
        r#"SELECT booking_settings AS "b: Json<serde_json::Value>" FROM tenants"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, b: &BookingSettings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET booking_settings = $1",
        Json(b) as Json<&BookingSettings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalonInfo {
    pub name: String,
    pub slug: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    #[schema(value_type = Object)]
    pub address: serde_json::Value,
}

pub async fn salon(tx: &mut TenantTx) -> DbResult<SalonInfo> {
    let r = sqlx::query!("SELECT name, slug, phone, email, address FROM tenants")
        .fetch_one(tx.conn())
        .await?;
    Ok(SalonInfo {
        name: r.name,
        slug: r.slug,
        phone: r.phone,
        email: r.email,
        address: r.address,
    })
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PublicService {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub category: Option<String>,
    /// fixed, from ou on_request.
    pub price_type: String,
    pub price_cents: i64,
    pub duration_min: i32,
}

/// Serviços ativos marcados para agendamento online.
pub async fn services(tx: &mut TenantTx) -> DbResult<Vec<PublicService>> {
    Ok(sqlx::query_as!(
        PublicService,
        r#"SELECT s.id, s.name, s.description, c.name AS "category?", s.price_type, s.price_cents, s.duration_min
           FROM services s LEFT JOIN catalog_categories c ON c.id = s.category_id
           WHERE s.active AND s.bookable_online AND s.deleted_at IS NULL
           ORDER BY c.sort_order NULLS LAST, c.name NULLS LAST, s.sort_order, s.name"#
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Cliente pelo telefone (E.164): (id, bloqueado).
pub async fn client_by_phone(tx: &mut TenantTx, phone: &str) -> DbResult<Option<(Uuid, bool)>> {
    let r = sqlx::query!(
        "SELECT id, blocked FROM clients
         WHERE phone = $1 AND deleted_at IS NULL AND merged_into_id IS NULL AND anonymized_at IS NULL
         ORDER BY created_at LIMIT 1",
        phone
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.map(|r| (r.id, r.blocked)))
}

// ---- Sinal ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Deposit {
    pub id: Uuid,
    pub appointment_id: Uuid,
    pub client_id: Uuid,
    pub method: String,
    pub amount_cents: i64,
    /// pending, paid ou expired.
    pub status: String,
    pub pix_charge_id: Option<Uuid>,
    pub provider: String,
    pub checkout_url: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub paid_at: Option<OffsetDateTime>,
}

pub struct NewDeposit<'a> {
    pub id: Uuid,
    pub appointment_id: Uuid,
    pub client_id: Uuid,
    pub method: &'a str,
    pub amount_cents: i64,
    pub pix_charge_id: Option<Uuid>,
    pub provider: &'a str,
    pub provider_ref: Option<&'a str>,
    pub checkout_url: Option<&'a str>,
    pub expires_at: OffsetDateTime,
}

pub async fn insert_deposit(tx: &mut TenantTx, d: &NewDeposit<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO online_deposits (tenant_id, id, appointment_id, client_id, method, amount_cents,
                pix_charge_id, provider, provider_ref, checkout_url, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        tenant,
        d.id,
        d.appointment_id,
        d.client_id,
        d.method,
        d.amount_cents,
        d.pix_charge_id,
        d.provider,
        d.provider_ref,
        d.checkout_url,
        d.expires_at
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn deposit_for(tx: &mut TenantTx, appointment: Uuid) -> DbResult<Option<Deposit>> {
    Ok(sqlx::query_as!(
        Deposit,
        "SELECT id, appointment_id, client_id, method, amount_cents, status, pix_charge_id, provider,
                checkout_url, expires_at, paid_at
         FROM online_deposits WHERE appointment_id = $1 ORDER BY created_at DESC LIMIT 1",
        appointment
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn deposit_by_charge(tx: &mut TenantTx, charge: Uuid) -> DbResult<Option<Deposit>> {
    Ok(sqlx::query_as!(
        Deposit,
        "SELECT id, appointment_id, client_id, method, amount_cents, status, pix_charge_id, provider,
                checkout_url, expires_at, paid_at
         FROM online_deposits WHERE pix_charge_id = $1",
        charge
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Marca pago (só se ainda pendente ou vencido). `false` se já estava pago.
pub async fn mark_deposit_paid(
    tx: &mut TenantTx,
    id: Uuid,
    ledger: Uuid,
    transaction: Uuid,
) -> DbResult<bool> {
    let n = sqlx::query!(
        "UPDATE online_deposits SET status = 'paid', paid_at = now(), ledger_id = $2, transaction_id = $3
         WHERE id = $1 AND status IN ('pending', 'expired')",
        id,
        ledger,
        transaction
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Sinais vencidos sem pagamento: marca e devolve os agendamentos, com
/// `true` quando o horário deve ser liberado (reserva online) e `false`
/// quando o sinal foi pedido depois de marcar (a equipe decide).
pub async fn expire_due(tx: &mut TenantTx) -> DbResult<Vec<(Uuid, bool)>> {
    Ok(sqlx::query!(
        "UPDATE online_deposits SET status = 'expired'
         WHERE status = 'pending' AND expires_at < now() RETURNING appointment_id, release_on_expiry"
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.appointment_id, r.release_on_expiry))
    .collect())
}

/// Fotos do salão (arquivos com dono `salon`).
pub async fn photo(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<(String, String)>> {
    let r = sqlx::query!(
        "SELECT storage_key, content_type FROM files
         WHERE id = $1 AND owner_type = 'salon' AND deleted_at IS NULL",
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.map(|r| (r.storage_key, r.content_type)))
}

/// Média e quantidade das notas (0 a 10) para a página.
pub async fn rating(tx: &mut TenantTx) -> DbResult<(i64, i64)> {
    let r = sqlx::query!(
        r#"SELECT count(*) AS "n!", coalesce(round(avg(score) * 10), 0)::bigint AS "avg_x10!" FROM reviews"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.n, r.avg_x10))
}
