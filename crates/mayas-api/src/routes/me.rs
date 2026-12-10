//! Preferências do próprio usuário e central de notificações (CF-01, CF-03).

use std::collections::BTreeSet;

use axum::http::StatusCode;
use mayas_db::repo::{metrics, notifications, users};
use mayas_domain::settings::{Channel, NotificationEvent, NotificationPrefs, UserPreferences};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ApiResult;
use crate::auth::Ctx;
use crate::extract::{Json, Path};

/// Tema, densidade e Modo leve do usuário.
#[utoipa::path(put, path = "/api/me/preferences", tag = "me", request_body = Object,
    responses((status = 204)))]
pub async fn put_preferences(
    mut ctx: Ctx,
    Json(p): Json<UserPreferences>,
) -> ApiResult<StatusCode> {
    let id = ctx.user.id;
    users::set_preferences(&mut ctx.tx, id, &p).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventPrefs {
    pub event: String,
    pub label: String,
    pub channels: Vec<String>,
}

fn channel_str(c: Channel) -> &'static str {
    match c {
        Channel::Web => "web",
        Channel::App => "app",
        Channel::Email => "email",
    }
}

fn prefs_view(p: &NotificationPrefs) -> Vec<EventPrefs> {
    NotificationEvent::ALL
        .iter()
        .map(|e| EventPrefs {
            event: e.as_str().into(),
            label: e.label().into(),
            channels: p
                .channels(*e)
                .into_iter()
                .map(|c| channel_str(c).into())
                .collect(),
        })
        .collect()
}

#[utoipa::path(get, path = "/api/me/notification-prefs", tag = "me",
    responses((status = 200, body = [EventPrefs])))]
pub async fn get_notification_prefs(ctx: Ctx) -> ApiResult<Json<Vec<EventPrefs>>> {
    Ok(Json(prefs_view(&ctx.user.notification_prefs)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EventPrefsInput {
    pub event: String,
    pub channels: Vec<String>,
}

/// Notificações por evento e canal (web, app, e-mail).
#[utoipa::path(put, path = "/api/me/notification-prefs", tag = "me", request_body = [EventPrefsInput],
    responses((status = 200, body = [EventPrefs])))]
pub async fn put_notification_prefs(
    mut ctx: Ctx,
    Json(input): Json<Vec<EventPrefsInput>>,
) -> ApiResult<Json<Vec<EventPrefs>>> {
    let mut prefs = ctx.user.notification_prefs.clone();
    for item in input {
        let Some(event) = NotificationEvent::parse(&item.event) else {
            return Err(crate::ApiError::invalid("event", "Evento desconhecido."));
        };
        let mut set = BTreeSet::new();
        for c in item.channels {
            set.insert(match c.as_str() {
                "web" => Channel::Web,
                "app" => Channel::App,
                "email" => Channel::Email,
                _ => return Err(crate::ApiError::invalid("channels", "Canal desconhecido.")),
            });
        }
        prefs.set(event, set);
    }
    let id = ctx.user.id;
    users::set_notification_prefs(&mut ctx.tx, id, &prefs).await?;
    ctx.commit().await?;
    Ok(Json(prefs_view(&prefs)))
}

#[utoipa::path(get, path = "/api/me/notifications", tag = "me",
    responses((status = 200, body = [notifications::Notification])))]
pub async fn list_notifications(mut ctx: Ctx) -> ApiResult<Json<Vec<notifications::Notification>>> {
    let uid = ctx.user.id.into_uuid();
    Ok(Json(notifications::list(&mut ctx.tx, uid, 50).await?))
}

#[utoipa::path(post, path = "/api/me/notifications/{id}/read", tag = "me", responses((status = 204)))]
pub async fn read_notification(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let uid = ctx.user.id.into_uuid();
    notifications::mark_read(&mut ctx.tx, uid, Some(id)).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/api/me/notifications/read-all", tag = "me", responses((status = 204)))]
pub async fn read_all_notifications(mut ctx: Ctx) -> ApiResult<StatusCode> {
    let uid = ctx.user.id.into_uuid();
    notifications::mark_read(&mut ctx.tx, uid, None).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Envia uma notificação a todos os usuários ativos dos papéis informados,
/// respeitando as preferências de cada um (canal web). E-mail e push saem
/// pela fila de jobs.
#[allow(dead_code)] // usado pelos módulos de agenda, estoque e marketing
pub async fn notify(
    tx: &mut mayas_db::TenantTx,
    event: NotificationEvent,
    roles: &[&str],
    title: &str,
    body: &str,
    link: Option<&str>,
) -> ApiResult<()> {
    for uid in users::active_ids_with_roles(tx, roles).await? {
        let Some(u) = users::get(tx, uid).await? else {
            continue;
        };
        if u.notification_prefs.wants(event, Channel::Web) {
            notifications::push(tx, uid.into_uuid(), event.as_str(), title, body, link).await?;
        }
    }
    Ok(())
}

// ---- Pesquisa de NPS com o dono (métricas do negócio, V1.5) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct NpsSurvey {
    /// Mostrar a pergunta agora.
    pub ask: bool,
}

/// Só o dono responde, e nunca numa sessão de suporte ou com chave de API.
fn nps_eligible(ctx: &Ctx) -> bool {
    ctx.grants.is_owner() && ctx.support_staff.is_none() && ctx.api_key_id.is_none()
}

#[utoipa::path(get, path = "/api/me/nps", tag = "me", responses((status = 200, body = NpsSurvey)))]
pub async fn get_nps(mut ctx: Ctx) -> ApiResult<Json<NpsSurvey>> {
    if !nps_eligible(&ctx) {
        ctx.commit().await?;
        return Ok(Json(NpsSurvey { ask: false }));
    }
    let me = ctx.user.id.into_uuid();
    let signup = metrics::tenant_created(&mut ctx.tx).await?;
    let (answered, dismissed) = metrics::nps_state(&mut ctx.tx, me).await?;
    ctx.commit().await?;
    Ok(Json(NpsSurvey {
        ask: mayas_domain::metrics::should_ask_nps(
            signup,
            answered,
            dismissed,
            time::OffsetDateTime::now_utc(),
        ),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NpsInput {
    /// 0 a 10; sem nota = "agora não".
    pub score: Option<i32>,
    #[serde(default)]
    pub comment: String,
}

#[utoipa::path(post, path = "/api/me/nps", tag = "me", request_body = NpsInput,
    responses((status = 204), (status = 400), (status = 403)))]
pub async fn post_nps(mut ctx: Ctx, Json(i): Json<NpsInput>) -> ApiResult<StatusCode> {
    if !nps_eligible(&ctx) {
        return Err(crate::ApiError::Forbidden);
    }
    let comment = mayas_domain::metrics::check_nps(i.score, &i.comment)
        .map_err(|(f, m)| crate::ApiError::invalid(f, m))?;
    let me = ctx.user.id.into_uuid();
    let (answered, _) = metrics::nps_state(&mut ctx.tx, me).await?;
    if i.score.is_some()
        && answered.is_some_and(|a| {
            time::OffsetDateTime::now_utc() - a
                < time::Duration::days(mayas_domain::metrics::NPS_EVERY_DAYS)
        })
    {
        return Err(crate::ApiError::rule(
            "Você já respondeu a pesquisa. Obrigado!",
        ));
    }
    let id = metrics::insert_nps(&mut ctx.tx, me, i.score, &comment).await?;
    ctx.audit(
        if i.score.is_some() {
            "nps.answered"
        } else {
            "nps.dismissed"
        },
        "platform_nps",
        Some(id),
        crate::auth::NONE,
        i.score.map(|s| serde_json::json!({"score": s})).as_ref(),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
