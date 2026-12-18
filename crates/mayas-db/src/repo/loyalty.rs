//! Fidelidade e indicação (MK-11).

use mayas_domain::loyalty::Settings;
use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

pub async fn settings(tx: &mut TenantTx) -> DbResult<Settings> {
    let v = sqlx::query_scalar!(
        r#"SELECT loyalty_settings AS "c: Json<serde_json::Value>" FROM tenants
           WHERE id = current_setting('app.tenant_id', true)::uuid"#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(serde_json::from_value(v.0).unwrap_or_default())
}

pub async fn set_settings(tx: &mut TenantTx, s: &Settings) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET loyalty_settings = $1 WHERE id = current_setting('app.tenant_id', true)::uuid",
        Json(s) as Json<&Settings>
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- Extrato ----

pub struct NewPoints<'a> {
    pub client_id: Uuid,
    pub kind: &'a str,
    pub points: i64,
    pub expires_on: Option<Date>,
    pub order_id: Option<Uuid>,
    pub reward_id: Option<Uuid>,
    pub referral_id: Option<Uuid>,
    pub reason: &'a str,
    pub by: Option<Uuid>,
}

pub async fn add(tx: &mut TenantTx, p: &NewPoints<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    let points = i32::try_from(p.points).unwrap_or(i32::MAX);
    sqlx::query!(
        r#"INSERT INTO loyalty_points (tenant_id, id, client_id, kind, points, expires_on, order_id, reward_id,
               referral_id, reason, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
        tenant,
        id,
        p.client_id,
        p.kind,
        points,
        p.expires_on,
        p.order_id,
        p.reward_id,
        p.referral_id,
        p.reason,
        p.by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

/// Lançamentos da cliente para o saldo: (data local, pontos, validade).
pub async fn entries(
    tx: &mut TenantTx,
    tz: &str,
    client: Uuid,
) -> DbResult<Vec<(Date, i64, Option<Date>)>> {
    Ok(sqlx::query!(
        r#"SELECT (created_at AT TIME ZONE $1)::date AS "on!", points::bigint AS "points!", expires_on
             FROM loyalty_points WHERE client_id = $2 ORDER BY created_at"#,
        tz,
        client
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.on, r.points, r.expires_on))
    .collect())
}

/// Pontos ganhos (comandas e indicações, menos estornos) desde a data.
pub async fn earned_since(tx: &mut TenantTx, tz: &str, client: Uuid, since: Date) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(sum(points), 0)::bigint AS "n!" FROM loyalty_points
            WHERE client_id = $1 AND kind IN ('earn', 'referral', 'reversal')
              AND (created_at AT TIME ZONE $2)::date >= $3"#,
        client,
        tz,
        since
    )
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PointRow {
    pub id: Uuid,
    pub kind: String,
    pub points: i32,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expires_on: Option<Date>,
    pub reason: String,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    pub reward_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

pub async fn history(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<PointRow>> {
    Ok(sqlx::query_as!(
        PointRow,
        r#"SELECT p.id, p.kind, p.points, p.expires_on, p.reason, p.order_id, o.number AS "order_number?",
                  r.name AS "reward_name?", p.created_at
             FROM loyalty_points p
             LEFT JOIN orders o ON o.id = p.order_id
             LEFT JOIN loyalty_rewards r ON r.id = p.reward_id
            WHERE p.client_id = $1 ORDER BY p.created_at DESC LIMIT 200"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Pontos lançados por uma comanda, por cliente/tipo/indicação (para estornar).
pub async fn order_points(
    tx: &mut TenantTx,
    order: Uuid,
) -> DbResult<Vec<(Uuid, i64, Option<Uuid>)>> {
    Ok(sqlx::query!(
        r#"SELECT client_id, sum(points)::bigint AS "points!", referral_id
             FROM loyalty_points WHERE order_id = $1
            GROUP BY client_id, referral_id HAVING sum(points) <> 0"#,
        order
    )
    .fetch_all(tx.conn())
    .await?
    .into_iter()
    .map(|r| (r.client_id, r.points, r.referral_id))
    .collect())
}

// ---- Prêmios ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Reward {
    pub id: Uuid,
    pub name: String,
    pub points: i32,
    pub credit_cents: i64,
    pub active: bool,
    pub redeemed: i64,
    pub version: i64,
}

pub async fn rewards(tx: &mut TenantTx) -> DbResult<Vec<Reward>> {
    Ok(sqlx::query_as!(
        Reward,
        r#"SELECT r.id, r.name, r.points, r.credit_cents, r.active, r.version,
                  (SELECT count(*) FROM loyalty_points p WHERE p.reward_id = r.id AND p.kind = 'redeem') AS "redeemed!"
             FROM loyalty_rewards r ORDER BY r.active DESC, r.points, r.name"#
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn reward(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Reward>> {
    Ok(sqlx::query_as!(
        Reward,
        r#"SELECT r.id, r.name, r.points, r.credit_cents, r.active, r.version,
                  (SELECT count(*) FROM loyalty_points p WHERE p.reward_id = r.id AND p.kind = 'redeem') AS "redeemed!"
             FROM loyalty_rewards r WHERE r.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn insert_reward(
    tx: &mut TenantTx,
    id: Uuid,
    name: &str,
    points: i32,
    credit: i64,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO loyalty_rewards (tenant_id, id, name, points, credit_cents) VALUES ($1, $2, $3, $4, $5)",
        tenant,
        id,
        name,
        points,
        credit
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn update_reward(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    name: &str,
    points: i32,
    credit: i64,
    active: bool,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE loyalty_rewards SET name = $3, points = $4, credit_cents = $5, active = $6
            WHERE id = $1 AND version = $2"#,
        id,
        version,
        name,
        points,
        credit,
        active
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

// ---- Indicação ----

pub async fn code(tx: &mut TenantTx, client: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT referral_code FROM clients WHERE id = $1", client)
            .fetch_optional(tx.conn())
            .await?
            .flatten(),
    )
}

/// Grava o código se ainda não houver e se ninguém usa; `false` se não gravou.
/// (Checa antes: uma violação de unicidade abortaria a transação.)
pub async fn set_code(tx: &mut TenantTx, client: Uuid, code: &str) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE clients SET referral_code = $2
            WHERE id = $1 AND referral_code IS NULL
              AND NOT EXISTS (SELECT 1 FROM clients x WHERE x.referral_code = $2)"#,
        client,
        code
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Cliente dona do código: (id, nome, bloqueada).
pub async fn by_code(tx: &mut TenantTx, code: &str) -> DbResult<Option<(Uuid, String, bool)>> {
    Ok(sqlx::query!(
        "SELECT id, full_name, blocked FROM clients WHERE referral_code = $1 AND deleted_at IS NULL AND anonymized_at IS NULL",
        code
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.id, r.full_name, r.blocked)))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Referral {
    pub id: Uuid,
    pub referrer_id: Uuid,
    pub referrer_name: String,
    pub referred_id: Uuid,
    pub referred_name: String,
    pub origin: String,
    pub status: String,
    pub referrer_points: i32,
    pub referred_points: i32,
    pub order_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub rewarded_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

pub async fn referrals(
    tx: &mut TenantTx,
    client: Option<Uuid>,
    limit: i64,
) -> DbResult<Vec<Referral>> {
    Ok(sqlx::query_as!(
        Referral,
        r#"SELECT f.id, f.referrer_id, a.full_name AS referrer_name, f.referred_id, b.full_name AS referred_name,
                  f.origin, f.status, f.referrer_points, f.referred_points, f.order_id, f.rewarded_at, f.created_at
             FROM referrals f JOIN clients a ON a.id = f.referrer_id JOIN clients b ON b.id = f.referred_id
            WHERE ($1::uuid IS NULL OR f.referrer_id = $1 OR f.referred_id = $1)
            ORDER BY f.created_at DESC LIMIT $2"#,
        client,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Indicação da cliente (como indicada): (id, quem indicou, situação).
pub async fn referral_of(
    tx: &mut TenantTx,
    referred: Uuid,
) -> DbResult<Option<(Uuid, Uuid, String)>> {
    Ok(sqlx::query!(
        "SELECT id, referrer_id, status FROM referrals WHERE referred_id = $1 FOR UPDATE",
        referred
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.id, r.referrer_id, r.status)))
}

pub async fn insert_referral(
    tx: &mut TenantTx,
    referrer: Uuid,
    referred: Uuid,
    origin: &str,
    by: Option<Uuid>,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO referrals (tenant_id, id, referrer_id, referred_id, origin, created_by)
           VALUES ($1, $2, $3, $4, $5, $6)"#,
        tenant,
        id,
        referrer,
        referred,
        origin,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    // Também fica no cadastro, como "indicada por".
    sqlx::query!(
        "UPDATE clients SET referred_by_id = $2 WHERE id = $1 AND referred_by_id IS NULL",
        referred,
        referrer
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn set_referral(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    order: Option<Uuid>,
    referrer_points: i64,
    referred_points: i64,
) -> DbResult<()> {
    let (rp, dp) = (
        i32::try_from(referrer_points).unwrap_or(0),
        i32::try_from(referred_points).unwrap_or(0),
    );
    sqlx::query!(
        r#"UPDATE referrals SET status = $2, order_id = $3, referrer_points = $4, referred_points = $5,
                  rewarded_at = CASE WHEN $2 = 'rewarded' THEN now() END
            WHERE id = $1"#,
        id,
        status,
        order,
        rp,
        dp
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Quem indicou no cadastro ("indicada por").
pub async fn referred_by(tx: &mut TenantTx, client: Uuid) -> DbResult<Option<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT referred_by_id FROM clients WHERE id = $1", client)
            .fetch_optional(tx.conn())
            .await?
            .flatten(),
    )
}

/// Comandas fechadas da cliente (sem contar `except`).
pub async fn billed_orders(tx: &mut TenantTx, client: Uuid, except: Option<Uuid>) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM orders WHERE client_id = $1 AND status = 'billed'
              AND ($2::uuid IS NULL OR id <> $2)"#,
        client,
        except
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Contato da cliente: (nome, telefone, pode receber mensagem não promocional).
pub async fn contact(
    tx: &mut TenantTx,
    client: Uuid,
) -> DbResult<Option<(String, Option<String>, bool)>> {
    Ok(sqlx::query!(
        r#"SELECT c.full_name, c.phone, mayas_can_message(c, false) AS "ok!" FROM clients c WHERE c.id = $1"#,
        client
    )
    .fetch_optional(tx.conn())
    .await?
    .map(|r| (r.full_name, r.phone, r.ok)))
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct Overview {
    pub members: i64,
    pub earned_30d: i64,
    pub redeemed_30d: i64,
    pub referrals_pending: i64,
    pub referrals_rewarded: i64,
}

pub async fn overview(tx: &mut TenantTx) -> DbResult<Overview> {
    let r = sqlx::query!(
        r#"SELECT
             (SELECT count(DISTINCT client_id) FROM loyalty_points) AS "members!",
             (SELECT COALESCE(sum(points), 0) FROM loyalty_points
               WHERE kind IN ('earn', 'referral') AND created_at > now() - interval '30 days')::bigint AS "earned!",
             (SELECT COALESCE(-sum(points), 0) FROM loyalty_points
               WHERE kind = 'redeem' AND created_at > now() - interval '30 days')::bigint AS "redeemed!",
             (SELECT count(*) FROM referrals WHERE status = 'pending') AS "pending!",
             (SELECT count(*) FROM referrals WHERE status = 'rewarded') AS "rewarded!""#
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(Overview {
        members: r.members,
        earned_30d: r.earned,
        redeemed_30d: r.redeemed,
        referrals_pending: r.pending,
        referrals_rewarded: r.rewarded,
    })
}
