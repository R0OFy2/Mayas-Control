//! Galeria de antes e depois (CL-04) e termo de uso de imagem assinado.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

pub const TOKEN_KIND: &str = "image_term";

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ImageTerm {
    pub id: Uuid,
    pub client_id: Uuid,
    /// `internal` (só prontuário) ou `social` (também divulgação).
    pub scope: String,
    pub term_text: String,
    pub term_hash: String,
    pub signer_name: String,
    pub signature_svg: String,
    #[serde(skip)]
    pub ip: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub signed_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
}

pub struct NewTerm<'a> {
    pub client: Uuid,
    pub scope: &'a str,
    pub text: &'a str,
    pub hash: &'a str,
    pub name: &'a str,
    pub signature: &'a str,
    pub ip: Option<&'a str>,
    pub agent: Option<&'a str>,
}

pub async fn insert_term(tx: &mut TenantTx, t: &NewTerm<'_>) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO image_terms (tenant_id, id, client_id, scope, term_text, term_hash,
                                    signer_name, signature_svg, ip, user_agent)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        tenant,
        id,
        t.client,
        t.scope,
        t.text,
        t.hash,
        t.name,
        t.signature,
        t.ip,
        t.agent
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

/// Termos da cliente, do mais novo ao mais antigo (histórico preservado).
pub async fn terms(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<ImageTerm>> {
    Ok(sqlx::query_as!(
        ImageTerm,
        r#"SELECT id, client_id, scope, term_text, term_hash, signer_name, signature_svg, ip,
                  signed_at, revoked_at
           FROM image_terms WHERE client_id = $1 ORDER BY signed_at DESC, id DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Termo em vigor (o mais recente não revogado).
pub async fn active_term(tx: &mut TenantTx, client: Uuid) -> DbResult<Option<ImageTerm>> {
    Ok(terms(tx, client)
        .await?
        .into_iter()
        .find(|t| t.revoked_at.is_none()))
}

/// Revoga todos os termos em vigor; devolve quantos.
pub async fn revoke_terms(tx: &mut TenantTx, client: Uuid, by: Option<Uuid>) -> DbResult<u64> {
    Ok(sqlx::query!(
        "UPDATE image_terms SET revoked_at = now(), revoked_by = $2
         WHERE client_id = $1 AND revoked_at IS NULL",
        client,
        by
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct GalleryPhoto {
    pub id: Uuid,
    /// `before` ou `after`.
    pub kind: String,
    pub pair_id: Option<Uuid>,
    pub caption: String,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn photos(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<GalleryPhoto>> {
    Ok(sqlx::query_as!(
        GalleryPhoto,
        r#"SELECT id, kind, pair_id, caption, name, created_at FROM files
           WHERE owner_type = 'client' AND owner_id = $1 AND kind IN ('before', 'after')
             AND deleted_at IS NULL
           ORDER BY created_at DESC, id DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Liga a foto a um par e muda a legenda.
pub async fn set_photo(
    tx: &mut TenantTx,
    file: Uuid,
    pair: Option<Uuid>,
    caption: &str,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE files SET pair_id = $2, caption = $3 WHERE id = $1",
        file,
        pair,
        caption
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Tipo e par de uma foto da galeria da cliente.
pub async fn photo(tx: &mut TenantTx, client: Uuid, file: Uuid) -> DbResult<Option<GalleryPhoto>> {
    Ok(photos(tx, client).await?.into_iter().find(|p| p.id == file))
}
