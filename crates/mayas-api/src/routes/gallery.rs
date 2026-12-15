//! Clientes V1.5: galeria de antes e depois com termo de uso de imagem
//! assinado (CL-04) e segmentação RFM automática (CL-08).
//!
//! O termo é assinado pela cliente no celular dela (link enviado por
//! WhatsApp) ou no tablet do salão (o mesmo link aberto ali). Sem termo em
//! vigor não entram fotos de antes e depois; revogar o termo bloqueia fotos
//! novas e fica no histórico, junto com o texto exato que foi assinado.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::clients as clients_repo;
use mayas_db::repo::gallery::{self as repo, GalleryPhoto, ImageTerm, NewTerm};
use mayas_db::repo::rfm;
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::clients::{ImageScope, Segment, image_term_text};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::commissions::{SignInput, check_signature, client_meta};
use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult, AppState};

const LINK_DAYS: i64 = 7;

async fn visible_client(ctx: &mut Ctx, id: Uuid) -> ApiResult<clients_repo::Client> {
    super::clients::load_visible(ctx, id).await
}

// ---- Termo de uso de imagem ----

#[derive(Debug, Serialize, ToSchema)]
pub struct Gallery {
    /// Termo em vigor; sem ele não entram fotos novas.
    pub term: Option<ImageTerm>,
    /// Todos os termos, inclusive revogados (prova do que foi assinado).
    pub history: Vec<ImageTerm>,
    pub photos: Vec<GalleryPhoto>,
}

#[utoipa::path(get, path = "/api/clients/{id}/gallery", tag = "clients",
    responses((status = 200, body = Gallery)))]
pub async fn gallery(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Gallery>> {
    ctx.require(Module::Clients, Action::Access)?;
    visible_client(&mut ctx, id).await?;
    let history = repo::terms(&mut ctx.tx, id).await?;
    let term = history.iter().find(|t| t.revoked_at.is_none()).cloned();
    let photos = repo::photos(&mut ctx.tx, id).await?;
    Ok(Json(Gallery {
        term,
        history,
        photos,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TermLinkInput {
    /// Enviar o link por WhatsApp para a cliente (precisa de celular).
    #[serde(default)]
    pub send: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TermLink {
    pub url: String,
    pub queued: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// Gera o link para a cliente assinar o termo (no celular dela ou no tablet).
#[utoipa::path(post, path = "/api/clients/{id}/image-term/link", tag = "clients", request_body = TermLinkInput,
    responses((status = 200, body = TermLink)))]
pub async fn term_link(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<TermLinkInput>,
) -> ApiResult<Json<TermLink>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let client = visible_client(&mut ctx, id).await?;
    if client.anonymized_at.is_some() {
        return Err(ApiError::rule("Cliente anonimizada não assina termos."));
    }
    let token = crate::auth::new_token()?;
    let expires_at = OffsetDateTime::now_utc() + Duration::days(LINK_DAYS);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        repo::TOKEN_KIND,
        id,
        expires_at,
    )
    .await?;
    let url = format!("https://{}/termo/{token}", ctx.state.config.public_domain);
    let queued = match (i.send, client.phone.as_deref()) {
        (true, Some(phone)) => {
            let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
            let first = client.full_name.split_whitespace().next().unwrap_or("");
            let body = format!(
                "Oi, {first}! O {salon} pede sua autorização para registrar fotos de antes e depois dos seus atendimentos. Leia e assine aqui (vale por {LINK_DAYS} dias): {url}"
            );
            agenda_repo::enqueue_message(
                &mut ctx.tx,
                "whatsapp",
                phone,
                Some(id),
                "image_term",
                &body,
                Some(("client", id)),
            )
            .await?;
            true
        }
        (true, None) => {
            return Err(ApiError::rule(
                "A cliente não tem celular cadastrado. Abra o link no tablet do salão.",
            ));
        }
        _ => false,
    };
    ctx.audit(
        "client.image_term_requested",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"queued": queued})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(TermLink {
        url,
        queued,
        expires_at,
    }))
}

/// Revoga o termo: fotos novas ficam bloqueadas; as antigas seguem no
/// prontuário e deixam de poder ser divulgadas.
#[utoipa::path(delete, path = "/api/clients/{id}/image-term", tag = "clients",
    responses((status = 204), (status = 409)))]
pub async fn revoke(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Clients, Action::Edit)?;
    visible_client(&mut ctx, id).await?;
    let by = Some(ctx.user.id.into_uuid());
    let n = repo::revoke_terms(&mut ctx.tx, id, by).await?;
    if n == 0 {
        return Err(ApiError::rule("Não há termo em vigor para revogar."));
    }
    clients_repo::record_consent(&mut ctx.tx, id, "image", false, "reception", by).await?;
    ctx.audit("client.image_term_revoked", "client", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TermOption {
    #[schema(value_type = String)]
    pub scope: ImageScope,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicTerm {
    pub salon: String,
    pub client_first_name: String,
    pub options: Vec<TermOption>,
}

async fn public_tx(state: &AppState, token: &str) -> ApiResult<(TenantTx, Uuid, String)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, repo::TOKEN_KIND)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, id, hash))
}

fn options(salon: &str, client: &str) -> Vec<TermOption> {
    [
        (ImageScope::Internal, "Só no meu histórico"),
        (ImageScope::Social, "Histórico e divulgação"),
    ]
    .into_iter()
    .map(|(scope, title)| TermOption {
        scope,
        title: title.into(),
        text: image_term_text(salon, client, scope),
    })
    .collect()
}

#[utoipa::path(get, path = "/api/public/image-term/{token}", tag = "public",
    responses((status = 200, body = PublicTerm), (status = 404)))]
pub async fn public_term(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicTerm>> {
    let (mut tx, id, _) = public_tx(&state, &token).await?;
    let client = clients_repo::get(&mut tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    Ok(Json(PublicTerm {
        client_first_name: client
            .full_name
            .split_whitespace()
            .next()
            .unwrap_or("")
            .into(),
        options: options(&salon, &client.full_name),
        salon,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TermSignInput {
    #[schema(value_type = String)]
    pub scope: ImageScope,
    #[serde(flatten)]
    pub sign: SignInput,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SignedTerm {
    pub salon: String,
    #[schema(value_type = String)]
    pub scope: ImageScope,
    pub term_text: String,
    pub term_hash: String,
    pub signer_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub signed_at: OffsetDateTime,
}

#[utoipa::path(post, path = "/api/public/image-term/{token}", tag = "public", request_body = TermSignInput,
    responses((status = 200, body = SignedTerm), (status = 400), (status = 404)))]
pub async fn public_sign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(i): Json<TermSignInput>,
) -> ApiResult<Json<SignedTerm>> {
    let (name, signature) = check_signature(&i.sign)?;
    let (mut tx, id, hash) = public_tx(&state, &token).await?;
    let client = clients_repo::get(&mut tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let text = image_term_text(&salon, &client.full_name, i.scope);
    let term_hash = hex::encode(Sha256::digest(
        format!("{text}\n{name}\n{signature}").as_bytes(),
    ));
    let (ip, agent) = client_meta(&headers);
    let scope = match i.scope {
        ImageScope::Internal => "internal",
        ImageScope::Social => "social",
    };
    // Um termo novo substitui o anterior (ex.: passou a autorizar divulgação).
    repo::revoke_terms(&mut tx, id, None).await?;
    let term_id = repo::insert_term(
        &mut tx,
        &NewTerm {
            client: id,
            scope,
            text: &text,
            hash: &term_hash,
            name: &name,
            signature: &signature,
            ip: ip.as_deref(),
            agent: agent.as_deref(),
        },
    )
    .await?;
    clients_repo::record_consent(&mut tx, id, "image", true, "signature", None).await?;
    agenda_repo::use_public_token(&mut tx, &hash).await?;
    mayas_db::repo::audit::log(
        &mut tx,
        None,
        "client.image_term_signed",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"term": term_id, "scope": scope, "hash": term_hash})),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(SignedTerm {
        salon,
        scope: i.scope,
        term_text: text,
        term_hash,
        signer_name: name,
        signed_at: OffsetDateTime::now_utc(),
    }))
}

// ---- Pares de antes e depois ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct PhotoInput {
    /// Foto que forma o par (a outra metade); `null` desfaz o par.
    pub pair_with: Option<Uuid>,
    #[serde(default)]
    pub caption: String,
}

/// Junta uma foto de antes com uma de depois e muda a legenda.
#[utoipa::path(put, path = "/api/clients/{id}/gallery/{file}", tag = "clients", request_body = PhotoInput,
    responses((status = 200, body = [GalleryPhoto]), (status = 409)))]
pub async fn set_photo(
    mut ctx: Ctx,
    Path((id, file)): Path<(Uuid, Uuid)>,
    Json(i): Json<PhotoInput>,
) -> ApiResult<Json<Vec<GalleryPhoto>>> {
    ctx.require(Module::Clients, Action::Edit)?;
    visible_client(&mut ctx, id).await?;
    let caption = i.caption.trim();
    if caption.chars().count() > 160 {
        return Err(ApiError::invalid("caption", "Legenda até 160 caracteres."));
    }
    let me = repo::photo(&mut ctx.tx, id, file)
        .await?
        .ok_or(ApiError::NotFound)?;
    // Desfaz o par antigo das duas metades.
    if let Some(old) = me.pair_id {
        for p in repo::photos(&mut ctx.tx, id).await? {
            if p.pair_id == Some(old) && p.id != file {
                repo::set_photo(&mut ctx.tx, p.id, None, &p.caption).await?;
            }
        }
    }
    let pair = match i.pair_with {
        None => None,
        Some(other) => {
            let o = repo::photo(&mut ctx.tx, id, other)
                .await?
                .ok_or_else(|| ApiError::invalid("pair_with", "Foto não encontrada."))?;
            if o.kind == me.kind || o.id == me.id {
                return Err(ApiError::rule(
                    "O par junta uma foto de antes com uma de depois.",
                ));
            }
            if let Some(op) = o.pair_id {
                for p in repo::photos(&mut ctx.tx, id).await? {
                    if p.pair_id == Some(op) && p.id != o.id {
                        repo::set_photo(&mut ctx.tx, p.id, None, &p.caption).await?;
                    }
                }
            }
            let pid = Uuid::now_v7();
            repo::set_photo(&mut ctx.tx, o.id, Some(pid), &o.caption).await?;
            Some(pid)
        }
    };
    repo::set_photo(&mut ctx.tx, file, pair, caption).await?;
    ctx.audit(
        "client.gallery_updated",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"file": file, "pair_with": i.pair_with, "caption": caption})),
    )
    .await?;
    let list = repo::photos(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

// ---- Segmentação RFM ----

#[derive(Debug, Serialize, ToSchema)]
pub struct SegmentRow {
    #[schema(value_type = String)]
    pub segment: Segment,
    pub label: String,
    pub advice: String,
    pub clients: i64,
    pub revenue_cents: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Segments {
    #[serde(with = "time::serde::rfc3339::option")]
    pub computed_at: Option<OffsetDateTime>,
    pub segments: Vec<SegmentRow>,
}

async fn segments_tx(tx: &mut TenantTx) -> ApiResult<Segments> {
    let (rows, computed_at) = rfm::summary(tx).await?;
    let segments = Segment::ALL
        .into_iter()
        .map(|s| {
            let (clients, revenue_cents) = rows
                .iter()
                .find(|r| r.0 == s.as_str())
                .map_or((0, 0), |r| (r.1, r.2));
            SegmentRow {
                segment: s,
                label: s.label().into(),
                advice: s.advice().into(),
                clients,
                revenue_cents,
            }
        })
        .collect();
    Ok(Segments {
        computed_at,
        segments,
    })
}

fn require_all_clients(ctx: &Ctx) -> ApiResult<()> {
    ctx.require(Module::Clients, Action::Access)?;
    if ctx.scope(Module::Clients) == Scope::Own {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

/// Clientes por segmento (recência, frequência e valor em 12 meses).
#[utoipa::path(get, path = "/api/clients/segments", tag = "clients",
    responses((status = 200, body = Segments)))]
pub async fn segments(mut ctx: Ctx) -> ApiResult<Json<Segments>> {
    require_all_clients(&ctx)?;
    if rfm::stale(&mut ctx.tx).await? {
        rfm::recompute(&mut ctx.tx).await?;
    }
    let s = segments_tx(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(s))
}

/// Recalcula agora (a rotina recalcula sozinha uma vez por dia).
#[utoipa::path(post, path = "/api/clients/segments", tag = "clients",
    responses((status = 200, body = Segments)))]
pub async fn recompute(mut ctx: Ctx) -> ApiResult<Json<Segments>> {
    require_all_clients(&ctx)?;
    let n = rfm::recompute(&mut ctx.tx).await?;
    ctx.audit(
        "client.segments_recomputed",
        "client",
        None,
        NONE,
        Some(&serde_json::json!({"clients": n})),
    )
    .await?;
    let s = segments_tx(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(s))
}

/// Rotina diária: recalcula o RFM dos salões com cálculo de mais de 20 h.
pub async fn rfm_all(pool: &mayas_db::PgPool) -> Result<usize, mayas_db::DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        if rfm::stale(&mut tx).await? {
            rfm::recompute(&mut tx).await?;
            n += 1;
        }
        tx.commit().await?;
    }
    Ok(n)
}
