//! Contratos de parceria (CO-09, Lei 13.352/2016).

use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use mayas_domain::partnership::ContractData;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Contract {
    pub id: Uuid,
    pub number: i32,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_phone: Option<String>,
    pub professional_user_id: Option<Uuid>,
    /// `draft`, `sent`, `signed` ou `terminated`.
    pub status: String,
    #[schema(value_type = Object)]
    pub data: Json<ContractData>,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub starts_on: Date,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub ends_on: Option<Date>,
    pub salon_share_bp: i32,
    pub body: Option<String>,
    pub body_hash: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub sent_at: Option<OffsetDateTime>,
    pub sent_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub signed_at: Option<OffsetDateTime>,
    pub signer_name: Option<String>,
    pub signature_svg: Option<String>,
    pub ip: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub terminated_at: Option<OffsetDateTime>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub terminated_on: Option<Date>,
    pub termination_reason: Option<String>,
    pub renewed_from: Option<Uuid>,
    pub renewed_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

pub async fn list(
    tx: &mut TenantTx,
    pro: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<Contract>> {
    Ok(sqlx::query_as!(
        Contract,
        r#"SELECT c.id, c.number, c.professional_id, p.display_name AS professional_name, p.phone AS professional_phone,
                  p.user_id AS professional_user_id, c.status, c.data AS "data: Json<ContractData>", c.starts_on, c.ends_on,
                  c.salon_share_bp, c.body, c.body_hash, c.sent_at, su.full_name AS "sent_by_name?", c.signed_at, c.signer_name,
                  c.signature_svg, c.ip, c.terminated_at, c.terminated_on, c.termination_reason, c.renewed_from,
                  (SELECT n.id FROM partner_contracts n WHERE n.renewed_from = c.id ORDER BY n.created_at DESC LIMIT 1) AS "renewed_by?",
                  cu.full_name AS "created_by_name?", c.created_at, c.version
           FROM partner_contracts c JOIN professionals p ON p.id = c.professional_id
           LEFT JOIN users su ON su.id = c.sent_by
           LEFT JOIN users cu ON cu.id = c.created_by
           WHERE ($1::uuid IS NULL OR c.professional_id = $1) AND ($2::uuid IS NULL OR c.id = $2)
           ORDER BY c.starts_on DESC, c.number DESC"#,
        pro,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Contract>> {
    Ok(list(tx, None, Some(id)).await?.pop())
}

/// Trava a linha para mudar a situação.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM partner_contracts WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(tx.conn())
    .await?
    .is_some())
}

pub async fn insert(
    tx: &mut TenantTx,
    id: Uuid,
    pro: Uuid,
    data: &ContractData,
    renewed_from: Option<Uuid>,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    let starts = data.starts_on.unwrap_or(Date::MIN);
    sqlx::query!(
        r#"INSERT INTO partner_contracts (tenant_id, id, number, professional_id, data, starts_on, ends_on, salon_share_bp,
                  renewed_from, created_by)
           VALUES ($1, $2, (SELECT coalesce(max(number), 0) + 1 FROM partner_contracts), $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        id,
        pro,
        Json(data) as _,
        starts,
        data.ends_on,
        data.salon_share_bp,
        renewed_from,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Edita o rascunho. `false` = não é rascunho ou versão desatualizada.
pub async fn update_draft(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    data: &ContractData,
) -> DbResult<bool> {
    let starts = data.starts_on.unwrap_or(Date::MIN);
    Ok(sqlx::query!(
        r#"UPDATE partner_contracts SET data = $3, starts_on = $4, ends_on = $5, salon_share_bp = $6
           WHERE id = $1 AND version = $2 AND status = 'draft'"#,
        id,
        version,
        Json(data) as _,
        starts,
        data.ends_on,
        data.salon_share_bp
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Congela o texto e marca como enviado. Os dados do salão e da
/// profissional entram como estavam na hora do envio.
pub async fn send(
    tx: &mut TenantTx,
    id: Uuid,
    data: &ContractData,
    body: &str,
    hash: &str,
    by: Uuid,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE partner_contracts SET status = 'sent', data = $2, body = $3, body_hash = $4, sent_at = now(), sent_by = $5
           WHERE id = $1 AND status = 'draft'"#,
        id,
        Json(data) as _,
        body,
        hash,
        by
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

pub struct Signature<'a> {
    pub name: &'a str,
    pub svg: &'a str,
    pub ip: Option<&'a str>,
    pub agent: Option<&'a str>,
}

pub async fn sign(tx: &mut TenantTx, id: Uuid, s: &Signature<'_>) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE partner_contracts SET status = 'signed', signed_at = now(), signer_name = $2, signature_svg = $3,
                  ip = $4, user_agent = $5
           WHERE id = $1 AND status = 'sent'"#,
        id,
        s.name,
        s.svg,
        s.ip,
        s.agent
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

pub async fn terminate(
    tx: &mut TenantTx,
    id: Uuid,
    on: Date,
    reason: &str,
    by: Uuid,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE partner_contracts SET status = 'terminated', terminated_at = now(), terminated_on = $2,
                  termination_reason = $3, terminated_by = $4
           WHERE id = $1 AND status IN ('draft', 'sent', 'signed')"#,
        id,
        on,
        reason,
        by
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// Outros contratos assinados ou enviados da mesma profissional (para
/// não haver dois valendo no mesmo período).
pub async fn others_in_force(
    tx: &mut TenantTx,
    pro: Uuid,
    except: Uuid,
) -> DbResult<Vec<(Uuid, i32, Date, Option<Date>)>> {
    let rows = sqlx::query!(
        r#"SELECT id, number, starts_on, coalesce(terminated_on, ends_on) AS ends_on
           FROM partner_contracts WHERE professional_id = $1 AND id <> $2
             AND (status IN ('sent', 'signed') OR (status = 'terminated' AND signed_at IS NOT NULL))"#,
        pro,
        except
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.id, r.number, r.starts_on, r.ends_on))
        .collect())
}

/// Assinados que vencem até `until` e ainda não foram avisados.
pub async fn expiring(tx: &mut TenantTx, until: Date) -> DbResult<Vec<(Uuid, i32, String, Date)>> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.number, p.display_name AS name, c.ends_on AS "ends_on!"
           FROM partner_contracts c JOIN professionals p ON p.id = c.professional_id
           WHERE c.status = 'signed' AND c.ends_on IS NOT NULL AND c.ends_on <= $1 AND c.warned_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM partner_contracts n WHERE n.renewed_from = c.id AND n.status <> 'terminated')"#,
        until
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.id, r.number, r.name, r.ends_on))
        .collect())
}

pub async fn mark_warned(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE partner_contracts SET warned_at = now() WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Liga ou desliga a marca de parceira na profissional.
pub async fn set_partner_flag(tx: &mut TenantTx, pro: Uuid, on: bool) -> DbResult<()> {
    sqlx::query!(
        "UPDATE professionals SET is_partner = $2 WHERE id = $1",
        pro,
        on
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
