//! Avaliações pós-atendimento (MK-09).

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Review {
    pub id: Uuid,
    pub order_id: Uuid,
    pub order_number: i64,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub professional_id: Option<Uuid>,
    pub professional_name: Option<String>,
    pub score: i32,
    pub comment: String,
    pub allow_public: bool,
    pub hidden: bool,
    /// `none`, `open` (nota baixa aguardando o gerente) ou `done`.
    pub followup: String,
    pub followup_notes: String,
    pub followup_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub followup_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReviewFilter {
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    pub professional_id: Option<Uuid>,
    /// Só notas baixas com tarefa em aberto.
    #[serde(default)]
    pub open: bool,
}

pub async fn list(
    tx: &mut TenantTx,
    tz: &str,
    f: &ReviewFilter,
    own: Option<Uuid>,
) -> DbResult<Vec<Review>> {
    Ok(sqlx::query_as!(
        Review,
        r#"SELECT r.id, r.order_id, o.number AS order_number, r.client_id, c.full_name AS "client_name?",
                  r.professional_id, p.display_name AS "professional_name?", r.score, r.comment, r.allow_public,
                  r.hidden, r.followup, r.followup_notes, u.full_name AS "followup_by_name?", r.followup_at,
                  r.created_at, r.version
           FROM reviews r
           JOIN orders o ON o.id = r.order_id
           LEFT JOIN clients c ON c.id = r.client_id
           LEFT JOIN professionals p ON p.id = r.professional_id
           LEFT JOIN users u ON u.id = r.followup_by
           WHERE ($1::date IS NULL OR r.created_at >= ($1::date::timestamp AT TIME ZONE $5))
             AND ($2::date IS NULL OR r.created_at < (($2::date + 1)::timestamp AT TIME ZONE $5))
             AND ($3::uuid IS NULL OR r.professional_id = $3)
             AND (NOT $4 OR r.followup = 'open')
             AND ($6::uuid IS NULL OR r.professional_id = $6)
           ORDER BY r.created_at DESC
           LIMIT 500"#,
        f.from,
        f.to,
        f.professional_id,
        f.open,
        tz,
        own
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Review>> {
    let all = list(tx, "UTC", &ReviewFilter::default(), None).await?;
    Ok(all.into_iter().find(|r| r.id == id))
}

pub async fn for_order(tx: &mut TenantTx, order: Uuid) -> DbResult<Option<Uuid>> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM reviews WHERE order_id = $1", order)
            .fetch_optional(tx.conn())
            .await?,
    )
}

pub struct NewReview<'a> {
    pub order_id: Uuid,
    pub client_id: Option<Uuid>,
    pub professional_id: Option<Uuid>,
    pub score: i32,
    pub comment: &'a str,
    pub allow_public: bool,
    pub followup: &'a str,
}

pub async fn insert(tx: &mut TenantTx, r: &NewReview<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO reviews (tenant_id, id, order_id, client_id, professional_id, score, comment, allow_public, followup)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        tenant,
        id,
        r.order_id,
        r.client_id,
        r.professional_id,
        r.score,
        r.comment,
        r.allow_public,
        r.followup
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

pub async fn set_followup(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    notes: &str,
    by: Uuid,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE reviews SET followup = $2, followup_notes = $3, followup_by = $4, followup_at = now(),
                  version = version + 1, updated_at = now()
           WHERE id = $1"#,
        id,
        status,
        notes,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_hidden(tx: &mut TenantTx, id: Uuid, hidden: bool) -> DbResult<()> {
    sqlx::query!(
        "UPDATE reviews SET hidden = $2, version = version + 1, updated_at = now() WHERE id = $1",
        id,
        hidden
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Avaliações que podem aparecer na página pública.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PublicReview {
    pub score: i32,
    pub comment: String,
    pub first_name: String,
    pub professional: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
}

pub async fn public(tx: &mut TenantTx, limit: i64) -> DbResult<Vec<PublicReview>> {
    Ok(sqlx::query_as!(
        PublicReview,
        r#"SELECT r.score, r.comment, split_part(coalesce(c.full_name, 'Cliente'), ' ', 1) AS "first_name!",
                  p.display_name AS "professional?", r.created_at
           FROM reviews r
           LEFT JOIN clients c ON c.id = r.client_id
           LEFT JOIN professionals p ON p.id = r.professional_id
           WHERE r.allow_public AND NOT r.hidden AND r.score >= 7 AND length(trim(r.comment)) > 0
           ORDER BY r.created_at DESC LIMIT $1"#,
        limit
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Todas as notas (para o NPS geral da página pública).
pub async fn scores(tx: &mut TenantTx) -> DbResult<Vec<i32>> {
    Ok(sqlx::query_scalar!("SELECT score FROM reviews")
        .fetch_all(tx.conn())
        .await?)
}

/// Donos e gerentes ativos (recebem a tarefa de nota baixa).
pub async fn managers(tx: &mut TenantTx) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM users WHERE role IN ('owner', 'manager') AND deleted_at IS NULL"
    )
    .fetch_all(tx.conn())
    .await?)
}
