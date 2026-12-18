//! Anamneses e documentos (AN-01 a AN-03). Conteúdo sensível chega e sai
//! cifrado (bytea): quem cifra é a API.

use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use mayas_domain::forms::Field;

use crate::{DbError, DbResult, TenantTx};

pub const TOKEN_KIND: &str = "client_form";

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Template {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub description: String,
    #[schema(value_type = Vec<Object>)]
    pub fields: Json<Vec<Field>>,
    pub body: String,
    pub active: bool,
    /// Fichas já geradas com este modelo.
    pub uses: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub version: i64,
}

pub async fn templates(tx: &mut TenantTx, id: Option<Uuid>) -> DbResult<Vec<Template>> {
    Ok(sqlx::query_as!(
        Template,
        r#"SELECT t.id, t.kind, t.name, t.description, t.fields AS "fields: Json<Vec<Field>>", t.body, t.active,
                  (SELECT count(*) FROM client_forms f WHERE f.template_id = t.id) AS "uses!", t.updated_at, t.version
           FROM form_templates t
           WHERE ($1::uuid IS NULL OR t.id = $1)
           ORDER BY t.active DESC, t.kind, lower(t.name)"#,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn template(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Template>> {
    Ok(templates(tx, Some(id)).await?.pop())
}

pub struct NewTemplate<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub fields: &'a [Field],
    pub body: &'a str,
    pub by: Option<Uuid>,
}

pub async fn insert_template(tx: &mut TenantTx, t: &NewTemplate<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO form_templates (tenant_id, id, kind, name, description, fields, body, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
        tenant,
        t.id,
        t.kind,
        t.name,
        t.description,
        Json(t.fields) as _,
        t.body,
        t.by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub struct TemplateUpdate<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub fields: &'a [Field],
    pub body: &'a str,
    pub active: bool,
}

/// Edita o modelo (fichas já enviadas guardam a própria cópia).
pub async fn update_template(
    tx: &mut TenantTx,
    id: Uuid,
    version: i64,
    t: &TemplateUpdate<'_>,
) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE form_templates SET name = $3, description = $4, fields = $5, body = $6, active = $7
           WHERE id = $1 AND version = $2"#,
        id,
        version,
        t.name,
        t.description,
        Json(t.fields) as _,
        t.body,
        t.active
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected()
        == 1)
}

/// Marca o salão como já tendo recebido os modelos prontos. `true` = era a primeira vez.
pub async fn claim_seed(tx: &mut TenantTx) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE tenants SET form_templates_seeded = true WHERE id = current_setting('app.tenant_id', true)::uuid AND NOT form_templates_seeded"
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Form {
    pub id: Uuid,
    pub client_id: Uuid,
    pub client_name: String,
    pub template_id: Uuid,
    pub kind: String,
    pub title: String,
    #[schema(value_type = Vec<Object>)]
    pub fields: Json<Vec<Field>>,
    #[serde(skip)]
    pub body_enc: Option<Vec<u8>>,
    #[serde(skip)]
    pub answers_enc: Option<Vec<u8>>,
    pub alert_count: i32,
    pub content_hash: Option<String>,
    pub appointment_id: Option<Uuid>,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub sent_at: Option<OffsetDateTime>,
    pub sent_by_name: Option<String>,
    pub signer_name: Option<String>,
    pub signature_svg: Option<String>,
    pub ip: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub signed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cancelled_at: Option<OffsetDateTime>,
    pub cancel_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub erased_at: Option<OffsetDateTime>,
    pub created_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

pub async fn forms(
    tx: &mut TenantTx,
    client: Option<Uuid>,
    id: Option<Uuid>,
) -> DbResult<Vec<Form>> {
    Ok(sqlx::query_as!(
        Form,
        r#"SELECT f.id, f.client_id, c.full_name AS client_name, f.template_id, f.kind, f.title,
                  f.fields AS "fields: Json<Vec<Field>>", f.body_enc, f.answers_enc, f.alert_count, f.content_hash,
                  f.appointment_id, f.status, f.sent_at, su.full_name AS "sent_by_name?", f.signer_name, f.signature_svg,
                  f.ip, f.signed_at, f.cancelled_at, f.cancel_reason, f.erased_at, cu.full_name AS "created_by_name?",
                  f.created_at, f.version
           FROM client_forms f JOIN clients c ON c.id = f.client_id
           LEFT JOIN users su ON su.id = f.sent_by
           LEFT JOIN users cu ON cu.id = f.created_by
           WHERE ($1::uuid IS NULL OR f.client_id = $1) AND ($2::uuid IS NULL OR f.id = $2)
           ORDER BY f.created_at DESC"#,
        client,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn form(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Form>> {
    Ok(forms(tx, None, Some(id)).await?.pop())
}

/// Trava a ficha para assinar ou cancelar.
pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM client_forms WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(tx.conn())
            .await?
            .is_some(),
    )
}

pub struct NewForm<'a> {
    pub id: Uuid,
    pub client: Uuid,
    pub template: Uuid,
    pub kind: &'a str,
    pub title: &'a str,
    pub fields: &'a [Field],
    pub body_enc: Option<&'a [u8]>,
    pub appointment: Option<Uuid>,
    pub by: Option<Uuid>,
}

pub async fn insert_form(tx: &mut TenantTx, f: &NewForm<'_>) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO client_forms (tenant_id, id, client_id, template_id, kind, title, fields, body_enc, appointment_id, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        tenant,
        f.id,
        f.client,
        f.template,
        f.kind,
        f.title,
        Json(f.fields) as _,
        f.body_enc,
        f.appointment,
        f.by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn mark_sent(tx: &mut TenantTx, id: Uuid, by: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE client_forms SET sent_at = now(), sent_by = coalesce($2, sent_by) WHERE id = $1 AND status = 'pending'",
        id,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub struct Signed<'a> {
    pub answers_enc: Option<&'a [u8]>,
    pub alert_count: i32,
    pub hash: &'a str,
    pub name: &'a str,
    pub svg: &'a str,
    pub ip: Option<&'a str>,
    pub agent: Option<&'a str>,
}

pub async fn sign(tx: &mut TenantTx, id: Uuid, s: &Signed<'_>) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE client_forms SET status = 'signed', answers_enc = $2, alert_count = $3, content_hash = $4,
                  signer_name = $5, signature_svg = $6, ip = $7, user_agent = $8, signed_at = now()
           WHERE id = $1 AND status = 'pending'"#,
        id,
        s.answers_enc,
        s.alert_count,
        s.hash,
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

pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str, by: Option<Uuid>) -> DbResult<bool> {
    Ok(sqlx::query!(
        r#"UPDATE client_forms SET status = 'cancelled', cancelled_at = now(), cancelled_by = $3, cancel_reason = $2
           WHERE id = $1 AND status = 'pending'"#,
        id,
        reason,
        by
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

/// LGPD: anonimização da cliente apaga o conteúdo das fichas.
pub async fn erase_client(tx: &mut TenantTx, client: Uuid) -> DbResult<u64> {
    Ok(sqlx::query!(
        r#"UPDATE client_forms SET body_enc = NULL, answers_enc = NULL, signature_svg = NULL, signer_name = NULL,
                  ip = NULL, user_agent = NULL, alert_count = 0, erased_at = now()
           WHERE client_id = $1 AND erased_at IS NULL"#,
        client
    )
    .execute(tx.conn())
    .await?
    .rows_affected())
}

/// Atendimento escolhido para preencher {servico}, {profissional} e {valor}.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ApptSummary {
    pub id: Uuid,
    pub client_id: Option<Uuid>,
    pub services: String,
    pub professionals: String,
    pub total_cents: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub starts_at: OffsetDateTime,
}

/// Atendimentos da cliente (últimos 60 dias e próximos), para escolher no envio.
pub async fn appointments(
    tx: &mut TenantTx,
    client: Uuid,
    id: Option<Uuid>,
) -> DbResult<Vec<ApptSummary>> {
    Ok(sqlx::query_as!(
        ApptSummary,
        r#"SELECT a.id, a.client_id, string_agg(s.name, ', ' ORDER BY i.sort_order, i.starts_at) AS "services!",
                  string_agg(DISTINCT p.display_name, ', ') AS "professionals!", sum(i.price_cents)::bigint AS "total_cents!",
                  min(i.starts_at) AS "starts_at!"
           FROM appointments a
           JOIN appointment_items i ON i.appointment_id = a.id
           JOIN services s ON s.id = i.service_id
           JOIN professionals p ON p.id = i.professional_id
           WHERE a.client_id = $1 AND a.status NOT IN ('cancelled', 'no_show')
             AND ($2::uuid IS NULL OR a.id = $2)
           GROUP BY a.id
           HAVING $2::uuid IS NOT NULL OR min(i.starts_at) > now() - interval '60 days'
           ORDER BY min(i.starts_at) DESC
           LIMIT 20"#,
        client,
        id
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Data e hora no fuso do salão, "10/12/2026 14:03".
pub async fn local_text(tx: &mut TenantTx, at: OffsetDateTime) -> DbResult<String> {
    Ok(sqlx::query_scalar!(
        r#"SELECT to_char($1 AT TIME ZONE t.timezone, 'DD/MM/YYYY "às" HH24:MI') AS "s!"
           FROM tenants t WHERE t.id = current_setting('app.tenant_id', true)::uuid"#,
        at
    )
    .fetch_one(tx.conn())
    .await?)
}
