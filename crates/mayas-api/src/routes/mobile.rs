//! App Profissional (V2): avisos no celular e aparelhos cadastrados.
//!
//! A tela "Minha agenda" usa a agenda de sempre (`GET /api/agenda`), que já
//! limita a profissional aos próprios atendimentos. Aqui ficam o cadastro de
//! aparelhos, a entrega de avisos (web e push, conforme a preferência de
//! cada pessoa) e a rotina que esvazia a fila de envio.

use axum::http::StatusCode;
use mayas_db::repo::{notifications, push as repo, reception, users};
use mayas_db::{DbError, TenantTx};
use mayas_domain::settings::{Channel, NotificationEvent};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::integrations::push::{PushError, PushMessage};
use crate::{ApiError, ApiResult, AppState};

/// Tentativas antes de desistir de um aviso.
const MAX_ATTEMPTS: i32 = 5;

/// Entrega o aviso a uma pessoa da equipe pelos canais que ela escolheu:
/// central de notificações (web) e/ou push nos aparelhos dela.
pub async fn deliver(
    tx: &mut TenantTx,
    user: Uuid,
    event: NotificationEvent,
    title: &str,
    body: &str,
    link: Option<&str>,
) -> ApiResult<()> {
    let Some(u) = users::get(tx, user.into()).await? else {
        return Ok(());
    };
    if !u.active {
        return Ok(());
    }
    if u.notification_prefs.wants(event, Channel::Web) {
        notifications::push(tx, user, event.as_str(), title, body, link).await?;
    }
    if u.notification_prefs.wants(event, Channel::App) {
        repo::enqueue(tx, user, event.as_str(), title, body, link).await?;
    }
    Ok(())
}

/// O agendamento de que se fala no aviso.
pub struct ApptInfo<'a> {
    pub id: Uuid,
    pub client: &'a str,
    pub service: &'a str,
    pub day: Date,
    pub start_min: i32,
}

/// Avisa as profissionais de um agendamento (menos quem fez a alteração).
pub async fn notify_appointment(
    tx: &mut TenantTx,
    a: &ApptInfo<'_>,
    actor: Uuid,
    event: NotificationEvent,
) -> ApiResult<()> {
    let title = match event {
        NotificationEvent::AppointmentCancelled => format!("{} cancelou", a.client),
        _ => format!("Novo agendamento: {}", a.client),
    };
    let body = format!(
        "{}, {:02}/{:02} às {:02}:{:02}.",
        a.service,
        a.day.day(),
        u8::from(a.day.month()),
        a.start_min / 60,
        a.start_min % 60
    );
    let link = format!("/minha-agenda?id={}", a.id);
    for uid in reception::professional_users(tx, a.id).await? {
        if uid == actor {
            continue;
        }
        deliver(tx, uid, event, &title, &body, Some(&link)).await?;
    }
    Ok(())
}

// ---- Aparelhos ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeviceInput {
    /// `android`, `ios` ou `web`.
    pub platform: String,
    /// Token do provedor de push (ou, no navegador, um código do aparelho).
    pub token: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceList {
    pub devices: Vec<repo::Device>,
    /// `true` enquanto o provedor de push for o simulado.
    pub simulated: bool,
}

/// Aparelhos que recebem avisos da pessoa logada.
#[utoipa::path(get, path = "/api/me/push-devices", tag = "app-profissional",
    responses((status = 200, body = DeviceList)))]
pub async fn list(
    mut ctx: Ctx,
    axum::extract::State(st): axum::extract::State<AppState>,
) -> ApiResult<Json<DeviceList>> {
    let devices = repo::list(&mut ctx.tx, ctx.user.id.into_uuid()).await?;
    ctx.commit().await?;
    Ok(Json(DeviceList {
        devices,
        simulated: st.push.simulated(),
    }))
}

/// Cadastra o aparelho para receber avisos. Repetir o mesmo token só o reativa.
#[utoipa::path(post, path = "/api/me/push-devices", tag = "app-profissional",
    request_body = DeviceInput, responses((status = 201, body = repo::Device)))]
pub async fn register(
    mut ctx: Ctx,
    Json(i): Json<DeviceInput>,
) -> ApiResult<(StatusCode, Json<repo::Device>)> {
    let platform = i.platform.trim();
    if !["android", "ios", "web"].contains(&platform) {
        return Err(ApiError::invalid("platform", "Use android, ios ou web."));
    }
    let token = i.token.trim();
    if token.len() < 8 || token.len() > 400 {
        return Err(ApiError::invalid("token", "Código do aparelho inválido."));
    }
    let label = i.label.trim();
    if label.chars().count() > 80 {
        return Err(ApiError::invalid("label", "Nome de até 80 caracteres."));
    }
    let d = repo::register(&mut ctx.tx, ctx.user.id.into_uuid(), platform, token, label).await?;
    ctx.audit(
        "push_device.registered",
        "push_device",
        Some(d.id),
        NONE,
        Some(&serde_json::json!({"platform": platform, "label": label})),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Para de enviar avisos a este aparelho.
#[utoipa::path(delete, path = "/api/me/push-devices/{id}", tag = "app-profissional",
    responses((status = 204)))]
pub async fn revoke(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    if !repo::revoke(&mut ctx.tx, ctx.user.id.into_uuid(), id).await? {
        return Err(ApiError::NotFound);
    }
    ctx.audit("push_device.revoked", "push_device", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Rotina de envio ----

/// Envia os avisos pendentes de um salão. Devolve quantos saíram.
pub async fn run(state: &AppState, tenant: mayas_domain::TenantId) -> Result<u64, DbError> {
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    let due = repo::due(&mut tx, 100).await?;
    tx.commit().await?;
    let mut sent = 0;
    for d in due {
        let msg = PushMessage {
            title: d.title.clone(),
            body: d.body.clone(),
            link: d.link.clone(),
        };
        let res = state.push.send(&d.platform, &d.token, &msg).await;
        let mut tx = TenantTx::begin(&state.pool, tenant).await?;
        match res {
            Ok(()) => {
                repo::mark_sent(&mut tx, d.id).await?;
                sent += 1;
            }
            Err(PushError::InvalidToken) => repo::invalidate_device(&mut tx, d.device_id).await?,
            Err(PushError::Failed(e)) => repo::mark_failed(&mut tx, d.id, &e, MAX_ATTEMPTS).await?,
        }
        tx.commit().await?;
    }
    Ok(sent)
}

pub async fn run_all(state: &AppState) -> Result<u64, DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT tenant_id FROM tenant_directory")
        .fetch_all(&state.pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        match run(state, t.into()).await {
            Ok(k) => n += k,
            Err(e) => tracing::warn!(error = ?e, "falha na rotina de avisos push"),
        }
    }
    Ok(n)
}
