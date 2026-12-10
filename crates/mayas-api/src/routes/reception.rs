//! Recepção (AG-14, AG-16): tela da recepção para TV/tablet com a fila do
//! dia e QR de check-in. A tela abre por um link secreto (sem login); a
//! cliente lê o QR, digita o telefone e a profissional recebe o aviso.

use axum::extract::State;
use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::{notifications, reception as repo, users};
use mayas_domain::access::{Action, Module};
use mayas_domain::agenda::{self as dom, QueueState, Status};
use mayas_domain::settings::{Channel, NotificationEvent};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult, AppState};

#[derive(Debug, Serialize, ToSchema)]
pub struct LinkInfo {
    pub active: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub created_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// Só vem na criação: o link não fica guardado, só o hash dele.
    pub url: Option<String>,
}

async fn info(tx: &mut TenantTx) -> ApiResult<LinkInfo> {
    let cur = repo::current_link(tx).await?;
    Ok(LinkInfo {
        active: cur.is_some(),
        created_at: cur.map(|c| c.0),
        expires_at: cur.map(|c| c.1),
        url: None,
    })
}

#[utoipa::path(get, path = "/api/agenda/reception", tag = "agenda", responses((status = 200, body = LinkInfo)))]
pub async fn get_link(mut ctx: Ctx) -> ApiResult<Json<LinkInfo>> {
    ctx.require(Module::Agenda, Action::Access)?;
    Ok(Json(info(&mut ctx.tx).await?))
}

/// Cria (ou troca) o link da tela da recepção. O anterior para de abrir.
#[utoipa::path(post, path = "/api/agenda/reception", tag = "agenda", responses((status = 201, body = LinkInfo)))]
pub async fn create_link(mut ctx: Ctx) -> ApiResult<(StatusCode, Json<LinkInfo>)> {
    ctx.require(Module::Settings, Action::Edit)?;
    repo::revoke_links(&mut ctx.tx).await?;
    let token = crate::auth::new_token()?;
    let tenant = ctx.tx.tenant().into_uuid();
    let expires = OffsetDateTime::now_utc() + Duration::days(365);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        repo::TOKEN_KIND,
        tenant,
        expires,
    )
    .await?;
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&checkin_token(&token))),
        repo::CHECKIN_KIND,
        tenant,
        expires,
    )
    .await?;
    ctx.audit("reception.link_created", "tenant", Some(tenant), NONE, NONE)
        .await?;
    let mut i = info(&mut ctx.tx).await?;
    i.url = Some(format!("/recepcao/{token}"));
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(i)))
}

#[utoipa::path(delete, path = "/api/agenda/reception", tag = "agenda", responses((status = 200, body = LinkInfo)))]
pub async fn delete_link(mut ctx: Ctx) -> ApiResult<Json<LinkInfo>> {
    ctx.require(Module::Settings, Action::Edit)?;
    repo::revoke_links(&mut ctx.tx).await?;
    let tenant = ctx.tx.tenant().into_uuid();
    ctx.audit("reception.link_revoked", "tenant", Some(tenant), NONE, NONE)
        .await?;
    let i = info(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(i))
}

/// Avisa as profissionais do atendimento que a cliente chegou (AG-14),
/// respeitando a preferência "Cliente chegou" de cada uma.
pub async fn notify_arrival(
    tx: &mut TenantTx,
    appointment: Uuid,
    client: &str,
    service: &str,
    start_min: i32,
) -> ApiResult<()> {
    for uid in repo::professional_users(tx, appointment).await? {
        let Some(u) = users::get(tx, uid.into()).await? else {
            continue;
        };
        if !u.active
            || !u
                .notification_prefs
                .wants(NotificationEvent::ClientArrived, Channel::Web)
        {
            continue;
        }
        let link = format!("/agenda?id={appointment}");
        notifications::push(
            tx,
            uid,
            NotificationEvent::ClientArrived.as_str(),
            &format!("{client} chegou"),
            &format!(
                "{service} às {:02}:{:02}. Está aguardando na recepção.",
                start_min / 60,
                start_min % 60
            ),
            Some(&link),
        )
        .await?;
    }
    Ok(())
}

// ---- Público (tela da recepção) ----

/// Token do QR de check-in, derivado do link da tela. Quem lê o QR na
/// parede consegue só fazer check-in, não abre a fila do dia.
fn checkin_token(screen_token: &str) -> String {
    let h = hex::encode(crate::auth::token_hash(&format!("checkin:{screen_token}")));
    h[..40].to_owned()
}

async fn public_tx(state: &AppState, token: &str, kind: &str) -> ApiResult<(TenantTx, String)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, _) = agenda_repo::resolve_public_token(&state.pool, &hash, kind)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, hash))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QueueItem {
    /// next, late, waiting, in_service ou done.
    #[schema(value_type = String)]
    pub state: QueueState,
    /// Primeiro nome + inicial (tela pública).
    pub client: String,
    pub professional: String,
    pub professional_color: String,
    pub service: String,
    pub start_min: i32,
    pub duration_min: i32,
    /// Minutos de espera desde a chegada.
    pub waiting_min: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceptionView {
    pub salon: String,
    /// Endereço do check-in (o QR da tela aponta para ele).
    pub checkin_url: String,
    pub checkin_qr_svg: String,
    /// Data e minuto atuais no fuso do salão (a TV pode estar em outro fuso).
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: time::Date,
    pub now_min: i32,
    pub items: Vec<QueueItem>,
}

#[utoipa::path(get, path = "/api/public/reception/{token}", tag = "public",
    responses((status = 200, body = ReceptionView), (status = 404)))]
pub async fn public_view(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<ReceptionView>> {
    let (mut tx, _) = public_tx(&state, &token, repo::TOKEN_KIND).await?;
    let tz = agenda_repo::timezone(&mut tx).await?;
    let (today, now_min) = agenda_repo::local_now(&mut tx, &tz).await?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let now = OffsetDateTime::now_utc();
    // Um atendimento com dois serviços aparece uma vez por item; tudo bem,
    // cada item é uma profissional/horário diferente.
    let items = repo::queue(&mut tx, &tz, today)
        .await?
        .into_iter()
        .filter_map(|r| {
            let st = Status::parse(&r.status)?;
            let state = dom::queue_state(st, i64::from(r.start_min), i64::from(now_min))?;
            Some(QueueItem {
                state,
                client: r
                    .client_name
                    .as_deref()
                    .map_or_else(|| "Cliente".to_owned(), dom::public_name),
                professional: r.professional_name,
                professional_color: r.professional_color,
                service: r.service_name,
                start_min: r.start_min,
                duration_min: r.duration_min,
                waiting_min: (state == QueueState::Waiting)
                    .then(|| r.arrived_at.map(|a| (now - a).whole_minutes().max(0)))
                    .flatten(),
            })
        })
        .collect();
    let checkin_url = format!(
        "https://{}/checkin/{}",
        state.config.public_domain,
        checkin_token(&token)
    );
    let checkin_qr_svg = qrcode::QrCode::new(checkin_url.as_bytes())
        .map(|q| {
            q.render::<qrcode::render::svg::Color<'_>>()
                .min_dimensions(240, 240)
                .quiet_zone(true)
                .build()
        })
        .unwrap_or_default();
    Ok(Json(ReceptionView {
        salon,
        checkin_url,
        checkin_qr_svg,
        today,
        now_min,
        items,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckInInput {
    pub phone: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CheckInResult {
    pub first_name: String,
    /// Horários de hoje marcados como chegada.
    pub starts: Vec<i32>,
    /// Já tinha feito check-in antes.
    pub already: bool,
}

/// Check-in pelo QR da recepção (AG-14): a cliente digita o telefone.
#[derive(Debug, Serialize, ToSchema)]
pub struct CheckInPage {
    pub salon: String,
}

/// Cabeçalho da página de check-in (só o nome do salão).
#[utoipa::path(get, path = "/api/public/checkin/{token}", tag = "public",
    responses((status = 200, body = CheckInPage), (status = 404)))]
pub async fn public_checkin_page(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<CheckInPage>> {
    let (mut tx, _) = public_tx(&state, &token, repo::CHECKIN_KIND).await?;
    Ok(Json(CheckInPage {
        salon: agenda_repo::salon_name(&mut tx).await?,
    }))
}

#[utoipa::path(post, path = "/api/public/checkin/{token}", tag = "public", request_body = CheckInInput,
    responses((status = 200, body = CheckInResult), (status = 404), (status = 429)))]
pub async fn public_checkin(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(i): Json<CheckInInput>,
) -> ApiResult<Json<CheckInResult>> {
    let (mut tx, hash) = public_tx(&state, &token, repo::CHECKIN_KIND).await?;
    let key = format!("checkin:{hash}");
    if state.checkin_limiter.is_blocked(&key) {
        return Err(ApiError::TooManyRequests);
    }
    let Some(phone) = mayas_domain::br::normalize_phone(&i.phone) else {
        return Err(ApiError::invalid("phone", "Digite o celular com DDD."));
    };
    let tz = agenda_repo::timezone(&mut tx).await?;
    let (today, _) = agenda_repo::local_now(&mut tx, &tz).await?;
    let found: Vec<_> = repo::candidates(&mut tx, &tz, today, &phone)
        .await?
        .into_iter()
        .filter(|c| Status::parse(&c.status).is_some_and(|s| s.occupies()))
        .collect();
    if found.is_empty() {
        state.checkin_limiter.fail(&key);
        return Err(ApiError::rule(
            "Não achamos horário para hoje com esse celular. Fale com a recepção.",
        ));
    }
    let first_name = found[0]
        .client_name
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned();
    let mut starts = Vec::new();
    for c in &found {
        if !Status::parse(&c.status).is_some_and(dom::can_check_in) {
            continue;
        }
        if repo::mark_arrived(&mut tx, c.appointment_id, "qr").await? {
            starts.push(c.start_min);
            audit_arrival(&mut tx, c.appointment_id, &c.status).await?;
            let service = first_service(&mut tx, &tz, c.appointment_id).await?;
            notify_arrival(
                &mut tx,
                c.appointment_id,
                &c.client_name,
                &service,
                c.start_min,
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(Json(CheckInResult {
        first_name,
        already: starts.is_empty(),
        starts,
    }))
}

async fn audit_arrival(tx: &mut TenantTx, id: Uuid, from: &str) -> ApiResult<()> {
    mayas_db::repo::audit::log(
        tx,
        None,
        "appointment.checked_in",
        "appointment",
        Some(id),
        Some(&serde_json::json!({"status": from})),
        Some(&serde_json::json!({"status": "waiting", "via": "qr"})),
    )
    .await?;
    Ok(())
}

async fn first_service(tx: &mut TenantTx, tz: &str, id: Uuid) -> ApiResult<String> {
    let (today, _) = agenda_repo::local_now(tx, tz).await?;
    Ok(repo::queue(tx, tz, today)
        .await?
        .into_iter()
        .find(|r| r.appointment_id == id)
        .map(|r| r.service_name)
        .unwrap_or_default())
}
