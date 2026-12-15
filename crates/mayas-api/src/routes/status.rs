//! Página pública de status (PL-05), recursos liberados por salão (feature
//! flags) e autorização de acesso do suporte, dada pelo dono (seção 4.5).

use axum::extract::State;
use mayas_db::repo::ops::{self as repo, Grant, Incident};
use mayas_domain::ops::{self as dom, COMPONENTS, SUPPORT_HOURS};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{Ctx, NONE};
use crate::extract::Json;
use crate::{ApiError, ApiResult, AppState};

/// Flags ligadas para o salão da requisição.
pub async fn features(ctx: &mut Ctx) -> ApiResult<Vec<String>> {
    let tenant = ctx.tenant().into_uuid();
    let plan = repo::current_plan(&mut ctx.tx).await?;
    Ok(repo::flags_for(&ctx.state.pool, tenant)
        .await?
        .into_iter()
        .filter(|(f, o)| {
            dom::flag_enabled(
                f.enabled,
                &f.plans,
                f.rollout_pct,
                &f.key,
                tenant,
                &plan,
                *o,
            )
        })
        .map(|(f, _)| f.key)
        .collect())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ComponentStatus {
    pub key: &'static str,
    pub label: &'static str,
    /// `operational`, `maintenance`, `degraded` ou `outage`.
    pub status: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StatusPage {
    pub overall: &'static str,
    pub components: Vec<ComponentStatus>,
    /// Abertos e agendados.
    pub active: Vec<Incident>,
    /// Resolvidos nos últimos 90 dias.
    pub history: Vec<Incident>,
}

/// Situação do sistema e histórico de incidentes (público, sem login).
#[utoipa::path(get, path = "/api/public/status", tag = "public",
    responses((status = 200, body = StatusPage)))]
pub async fn public(State(state): State<AppState>) -> ApiResult<Json<StatusPage>> {
    let all = repo::incidents(&state.pool, 90).await?;
    let (active, history): (Vec<Incident>, Vec<Incident>) =
        all.into_iter().partition(|i| i.resolved_at.is_none());
    let (overall, parts) = dom::health(active.iter().map(|i| {
        (
            i.impact.as_str(),
            i.status.as_str(),
            i.components.as_slice(),
        )
    }));
    Ok(Json(StatusPage {
        overall: overall.as_str(),
        components: parts
            .into_iter()
            .map(|(key, h)| ComponentStatus {
                key,
                label: COMPONENTS
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or("", |(_, l)| *l),
                status: h.as_str(),
            })
            .collect(),
        active,
        history,
    }))
}

// ---------------------------------------------------------------- suporte

#[derive(Debug, Serialize, ToSchema)]
pub struct SupportView {
    pub grants: Vec<Grant>,
    /// Prazos possíveis, em horas.
    pub hours: Vec<i64>,
}

async fn support_view(ctx: &mut Ctx) -> ApiResult<SupportView> {
    Ok(SupportView {
        grants: repo::grants(&mut ctx.tx).await?,
        hours: SUPPORT_HOURS.to_vec(),
    })
}

/// Autorizações de acesso do suporte Mayas.
#[utoipa::path(get, path = "/api/support-access", tag = "settings",
    responses((status = 200, body = SupportView)))]
pub async fn support_get(mut ctx: Ctx) -> ApiResult<Json<SupportView>> {
    ctx.require_owner()?;
    let v = support_view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GrantInput {
    pub hours: i64,
    #[serde(default)]
    pub note: String,
}

/// Autoriza o suporte a entrar na conta por um prazo.
#[utoipa::path(post, path = "/api/support-access", tag = "settings", request_body = GrantInput,
    responses((status = 200, body = SupportView)))]
pub async fn support_grant(
    mut ctx: Ctx,
    Json(i): Json<GrantInput>,
) -> ApiResult<Json<SupportView>> {
    ctx.require_owner()?;
    if !SUPPORT_HOURS.contains(&i.hours) {
        return Err(ApiError::invalid(
            "hours",
            "Escolha 24 horas, 3 dias ou 7 dias.",
        ));
    }
    let note = i.note.trim();
    if note.chars().count() > 200 {
        return Err(ApiError::invalid("note", "Até 200 caracteres."));
    }
    let me = ctx.user_id().into_uuid();
    let id = repo::grant(&mut ctx.tx, me, i.hours, note).await?;
    ctx.audit(
        "support.granted",
        "support_grant",
        Some(id),
        NONE,
        Some(&serde_json::json!({"hours": i.hours, "note": note})),
    )
    .await?;
    let v = support_view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

/// Retira a autorização e encerra sessões de suporte abertas.
#[utoipa::path(delete, path = "/api/support-access", tag = "settings",
    responses((status = 200, body = SupportView)))]
pub async fn support_revoke(mut ctx: Ctx) -> ApiResult<Json<SupportView>> {
    ctx.require_owner()?;
    if repo::revoke_grants(&mut ctx.tx).await? > 0 {
        ctx.audit("support.revoked", "support_grant", None, NONE, NONE)
            .await?;
    }
    let v = support_view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}
