//! Google e Instagram (MK-13): o salão liga Reserve with Google, o link no
//! Perfil da Empresa e o botão Reservar do Instagram; o Google consulta
//! horários e marca pelo booking server (`/api/partners/google/v3/*`).

use axum::extract::State;
use axum::http::HeaderMap;
use mayas_db::TenantTx;
use mayas_db::repo::agenda::{self as agenda_repo};
use mayas_db::repo::listing::{self as repo, OriginCount};
use mayas_db::repo::{
    audit, booking as booking_repo, clients, concierge as svc_repo, notifications, reviews,
};
use mayas_domain::access::{Action, Module};
use mayas_domain::listing::{self as dom, Channel, Check, Facts, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::routes::agenda::online_slots;
use crate::{ApiError, ApiResult, AppState};

// ---- Tela (Marketing > Google e Instagram) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelView {
    pub channel: String,
    pub label: String,
    pub enabled: bool,
    /// off, pending, live, error.
    pub status: String,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub synced_at: Option<time::OffsetDateTime>,
    /// Link da página de agendamento com a origem marcada.
    pub link: String,
    /// O que falta para ligar.
    pub missing: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ListingView {
    pub channels: Vec<ChannelView>,
    #[schema(value_type = Vec<Object>)]
    pub checks: Vec<Check>,
    pub origins: Vec<OriginCount>,
    pub provider: String,
    pub simulated: bool,
    /// Booking server do Google configurado na plataforma.
    pub booking_server: bool,
    pub merchant_id: String,
    pub can_edit: bool,
}

struct Ctx2 {
    facts: Facts,
    slug: String,
    name: String,
    business_type: String,
}

async fn load_facts(tx: &mut TenantTx) -> ApiResult<Ctx2> {
    let page = booking_repo::page(tx).await?;
    let b = booking_repo::settings(tx).await?;
    let salon = booking_repo::salon(tx).await?;
    let facts = Facts {
        page_enabled: page.enabled,
        booking_enabled: b.enabled,
        address: dom::Address::from_json(&salon.address),
        phone: salon.phone.clone(),
        online_services: svc_repo::services(tx).await?.len(),
        online_professionals: svc_repo::professionals(tx).await?.len(),
        requires_prepay: !b.pay_local,
    };
    Ok(Ctx2 {
        facts,
        slug: salon.slug,
        name: salon.name,
        business_type: repo::business_type(tx).await?,
    })
}

async fn view(ctx: &mut Ctx) -> ApiResult<ListingView> {
    let s = repo::settings(&mut ctx.tx).await?;
    let c = load_facts(&mut ctx.tx).await?;
    let checks = dom::readiness(&c.facts);
    let rows = repo::channels(&mut ctx.tx).await?;
    let domain = ctx.state.config.public_domain.clone();
    let channels = Channel::ALL
        .into_iter()
        .map(|ch| {
            let row = rows.iter().find(|r| r.channel == ch.as_str());
            ChannelView {
                channel: ch.as_str().into(),
                label: ch.label().into(),
                enabled: s.on(ch),
                status: row.map_or_else(|| "off".into(), |r| r.status.clone()),
                error: row.and_then(|r| r.error.clone()),
                synced_at: row.and_then(|r| r.synced_at),
                link: dom::link(&domain, &c.slug, ch),
                missing: dom::missing(&checks, ch)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            }
        })
        .collect();
    Ok(ListingView {
        channels,
        checks,
        origins: repo::origins(&mut ctx.tx).await?,
        provider: ctx.state.listings.name().into(),
        simulated: ctx.state.listings.simulated(),
        booking_server: ctx.state.config.google_booking_token.is_some(),
        merchant_id: c.slug,
        can_edit: ctx.can(Module::Marketing, Action::Edit),
    })
}

#[utoipa::path(get, path = "/api/listings", tag = "marketing", responses((status = 200, body = ListingView)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<ListingView>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

/// Dados que vão para o parceiro (feed do salão e serviços).
async fn payload(state: &AppState, tx: &mut TenantTx, c: &Ctx2, ch: Channel) -> ApiResult<Value> {
    let a = agenda_repo::settings(tx).await?;
    let link = dom::link(&state.config.public_domain, &c.slug, ch);
    let merchant = dom::merchant_feed(&dom::Merchant {
        id: &c.slug,
        name: &c.name,
        phone: c.facts.phone.as_deref().unwrap_or(""),
        url: link.clone(),
        category: dom::category(&c.business_type),
        address: &c.facts.address,
    });
    let services: Vec<Value> = svc_repo::services(tx)
        .await?
        .iter()
        .map(|s| {
            dom::service_feed(
                &c.slug,
                &dom::FeedService {
                    id: s.id.to_string(),
                    name: &s.name,
                    price_cents: s.price_cents,
                    price_type: &s.price_type,
                    duration_min: s.duration_min,
                },
                a.online_max_days,
                a.online_min_notice_min,
                a.online_cancel_hours,
            )
        })
        .collect();
    Ok(json!({"merchant": merchant, "services": services, "link": link}))
}

/// Publica (ou tira) cada canal conforme o que está ligado.
async fn sync(state: &AppState, tx: &mut TenantTx, s: &Settings) -> ApiResult<()> {
    let c = load_facts(tx).await?;
    let checks = dom::readiness(&c.facts);
    for ch in Channel::ALL {
        if !s.on(ch) {
            repo::set_channel(tx, ch.as_str(), "off", None, None).await?;
            continue;
        }
        let missing = dom::missing(&checks, ch);
        if !missing.is_empty() {
            let msg = format!("Falta: {}.", missing.join(", ").to_lowercase());
            repo::set_channel(tx, ch.as_str(), "error", None, Some(&msg)).await?;
            continue;
        }
        let p = payload(state, tx, &c, ch).await?;
        match state.listings.publish(ch, &c.slug, &p).await {
            Ok(r) => {
                repo::set_channel(
                    tx,
                    ch.as_str(),
                    if r.live { "live" } else { "pending" },
                    Some(&r.external_id),
                    None,
                )
                .await?;
            }
            Err(e) => {
                tracing::warn!(channel = ch.as_str(), error = %e, "publicação recusada");
                repo::set_channel(tx, ch.as_str(), "error", None, Some(&e)).await?;
            }
        }
    }
    Ok(())
}

#[utoipa::path(put, path = "/api/listings/settings", tag = "marketing", request_body = Object,
    responses((status = 200, body = ListingView), (status = 409)))]
pub async fn put_settings(mut ctx: Ctx, Json(s): Json<Settings>) -> ApiResult<Json<ListingView>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let before = repo::settings(&mut ctx.tx).await?;
    // Ligar exige o básico pronto; desligar sempre pode.
    let c = load_facts(&mut ctx.tx).await?;
    let checks = dom::readiness(&c.facts);
    for ch in Channel::ALL {
        if s.on(ch) && !before.on(ch) {
            let missing = dom::missing(&checks, ch);
            if !missing.is_empty() {
                return Err(ApiError::rule(format!(
                    "Para ligar {}, falta: {}.",
                    ch.label(),
                    missing.join(", ").to_lowercase()
                )));
            }
        }
    }
    repo::set_settings(&mut ctx.tx, &s).await?;
    let state = ctx.state.clone();
    sync(&state, &mut ctx.tx, &s).await?;
    ctx.audit("listing.settings", "tenant", None, Some(&before), Some(&s))
        .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(post, path = "/api/listings/sync", tag = "marketing", responses((status = 200, body = ListingView)))]
pub async fn post_sync(mut ctx: Ctx) -> ApiResult<Json<ListingView>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let s = repo::settings(&mut ctx.tx).await?;
    let state = ctx.state.clone();
    sync(&state, &mut ctx.tx, &s).await?;
    ctx.audit("listing.synced", "tenant", None, NONE, Some(&s))
        .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FeedQuery {
    /// Dias de horários (1 a 7) no feed de disponibilidade.
    #[serde(default)]
    pub days: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FeedPreview {
    #[schema(value_type = Object)]
    pub merchant: Value,
    #[schema(value_type = Vec<Object>)]
    pub services: Vec<Value>,
    #[schema(value_type = Vec<Object>)]
    pub availability: Vec<Value>,
}

/// Prévia do que o Google recebe (feeds do Actions Center).
#[utoipa::path(get, path = "/api/listings/feed", tag = "marketing", params(("days" = Option<i64>, Query)),
    responses((status = 200, body = FeedPreview)))]
pub async fn feed(mut ctx: Ctx, Query(q): Query<FeedQuery>) -> ApiResult<Json<FeedPreview>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let c = load_facts(&mut ctx.tx).await?;
    let state = ctx.state.clone();
    let p = payload(&state, &mut ctx.tx, &c, Channel::GoogleBooking).await?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let (today, _) = agenda_repo::local_now(&mut ctx.tx, &tz).await?;
    let mut availability = Vec::new();
    for s in svc_repo::services(&mut ctx.tx).await? {
        for k in 0..q.days.unwrap_or(1).clamp(1, 7) {
            let d = today + Duration::days(k);
            let spots = spots(&mut ctx.tx, &tz, d, s.id, None).await?;
            availability.extend(dom::availability_feed(&c.slug, &s.id.to_string(), &spots));
        }
    }
    ctx.commit().await?;
    Ok(Json(FeedPreview {
        merchant: p["merchant"].clone(),
        services: p["services"].as_array().cloned().unwrap_or_default(),
        availability,
    }))
}

async fn spots(
    tx: &mut TenantTx,
    tz: &str,
    d: Date,
    service: Uuid,
    staff: Option<Uuid>,
) -> ApiResult<Vec<dom::Spot>> {
    let mut out = Vec::new();
    for p in online_slots(tx, tz, d, &[service], staff).await? {
        let dur: i64 = p.parts.iter().map(|x| i64::from(x.duration_min)).sum();
        for st in p.starts {
            out.push(dom::Spot {
                start_sec: repo::unix_of(tx, tz, d, st).await?,
                duration_sec: dur * 60,
                staff_id: p.professional_id.to_string(),
                staff_name: p.display_name.clone(),
            });
        }
    }
    Ok(out)
}

// ---- Booking server do Google (Maps Booking API v3) ----

fn authorized(state: &AppState, headers: &HeaderMap) -> ApiResult<()> {
    let Some(expected) = state.config.google_booking_token.as_deref() else {
        return Err(ApiError::NotFound);
    };
    let got = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let ok = got.len() == expected.len()
        && got
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if ok {
        Ok(())
    } else {
        Err(ApiError::Unauthorized)
    }
}

/// Salão pelo `merchant_id` (= slug), só se o Reserve with Google está no ar.
async fn merchant(state: &AppState, id: &str) -> ApiResult<TenantTx> {
    let mut tx = super::booking::open(state, id).await?;
    if !repo::is_live(&mut tx, Channel::GoogleBooking.as_str()).await?
        || !booking_repo::settings(&mut tx).await?.enabled
    {
        return Err(ApiError::NotFound);
    }
    Ok(tx)
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GSlot {
    pub merchant_id: String,
    pub service_id: String,
    pub start_sec: i64,
    #[serde(default)]
    pub duration_sec: i64,
    #[serde(default)]
    pub resources: Option<GResources>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GResources {
    #[serde(default)]
    pub staff_id: Option<String>,
    #[serde(default)]
    pub staff_name: Option<String>,
}

fn uuid_of(s: &str) -> ApiResult<Uuid> {
    s.parse()
        .map_err(|_| ApiError::invalid("service_id", "Id inválido."))
}

/// Profissional livre no horário do slot (a pedida ou a primeira livre).
async fn free_pro(
    tx: &mut TenantTx,
    tz: &str,
    slot: &GSlot,
) -> ApiResult<Option<crate::routes::agenda::OnlinePro>> {
    // Horários da agenda caem em minutos cheios.
    if slot.start_sec % 60 != 0 {
        return Ok(None);
    }
    let service = uuid_of(&slot.service_id)?;
    let staff = match slot.resources.as_ref().and_then(|r| r.staff_id.as_deref()) {
        Some(s) => Some(uuid_of(s)?),
        None => None,
    };
    let (d, m) = repo::local_of(tx, tz, slot.start_sec).await?;
    let list = online_slots(tx, tz, d, &[service], staff).await?;
    Ok(list.into_iter().find(|p| p.starts.contains(&m)))
}

pub async fn google(
    State(state): State<AppState>,
    Path(method): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    authorized(&state, &headers)?;
    match method.as_str() {
        "HealthCheck" => Ok(Json(json!({}))),
        "CheckAvailability" => {
            let slot: GSlot = serde_json::from_value(body["slot"].clone())
                .map_err(|_| ApiError::invalid("slot", "Slot inválido."))?;
            let mut tx = merchant(&state, &slot.merchant_id).await?;
            let tz = agenda_repo::timezone(&mut tx).await?;
            let n = i32::from(free_pro(&mut tx, &tz, &slot).await?.is_some());
            tx.commit().await?;
            Ok(Json(
                json!({"slot": slot, "count_available": n, "duration_requirement": "MUST_SHOW_DURATION"}),
            ))
        }
        "BatchAvailabilityLookup" => {
            let mid = body["merchant_id"].as_str().unwrap_or("").to_owned();
            let mut tx = merchant(&state, &mid).await?;
            let tz = agenda_repo::timezone(&mut tx).await?;
            let mut out = Vec::new();
            for st in body["slot_time"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .take(200)
            {
                let slot = GSlot {
                    merchant_id: mid.clone(),
                    service_id: st["service_id"].as_str().unwrap_or("").to_owned(),
                    start_sec: st["start_sec"].as_i64().unwrap_or(0),
                    duration_sec: st["duration_sec"].as_i64().unwrap_or(0),
                    resources: serde_json::from_value(st["resource_ids"].clone()).ok(),
                };
                let ok = free_pro(&mut tx, &tz, &slot).await.ok().flatten().is_some();
                out.push(json!({"slot_time": st, "available": ok}));
            }
            tx.commit().await?;
            Ok(Json(json!({"slot_time_availability": out})))
        }
        "CreateBooking" => create_booking(&state, &body).await.map(Json),
        "UpdateBooking" => update_booking(&state, &body).await.map(Json),
        "GetBookingStatus" => {
            let id = uuid_of(body["booking_id"].as_str().unwrap_or(""))?;
            let mid = body["merchant_id"].as_str().unwrap_or("");
            let mut tx = super::booking::open(&state, mid).await?;
            let a = repo::partner_appointment(&mut tx, id)
                .await?
                .ok_or(ApiError::NotFound)?;
            tx.commit().await?;
            Ok(Json(
                json!({"booking_id": id, "booking_status": g_status(&a.status)}),
            ))
        }
        _ => Err(ApiError::NotFound),
    }
}

fn g_status(s: &str) -> &'static str {
    match s {
        "cancelled" => "CANCELED",
        "no_show" => "NO_SHOW",
        "billed" => "FULFILLED",
        _ => "CONFIRMED",
    }
}

fn failure(cause: &str, msg: &str) -> Value {
    json!({"booking_failure": {"cause": cause, "description": msg}})
}

async fn booking_json(
    tx: &mut TenantTx,
    mid: &str,
    a: &repo::PartnerAppointment,
) -> ApiResult<Value> {
    let start = a.starts_at.unix_timestamp();
    let user = match a.client_id {
        Some(c) => clients::get(tx, c)
            .await?
            .map(|c| json!({"given_name": c.full_name, "telephone": c.phone})),
        None => None,
    };
    Ok(json!({"booking": {
        "booking_id": a.id.to_string(),
        "slot": {"merchant_id": mid, "service_id": a.service_id.to_string(), "start_sec": start,
                 "duration_sec": (a.ends_at - a.starts_at).whole_seconds(),
                 "resources": {"staff_id": a.professional_id.to_string()}},
        "user_information": user,
        "status": g_status(&a.status),
    }}))
}

#[allow(clippy::too_many_lines)]
async fn create_booking(state: &AppState, body: &Value) -> ApiResult<Value> {
    let slot: GSlot = serde_json::from_value(body["slot"].clone())
        .map_err(|_| ApiError::invalid("slot", "Slot inválido."))?;
    let token = body["idempotency_token"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_owned();
    if token.is_empty() || token.len() > 200 {
        return Err(ApiError::invalid("idempotency_token", "Token obrigatório."));
    }
    let mut tx = merchant(state, &slot.merchant_id).await?;
    let tz = agenda_repo::timezone(&mut tx).await?;
    // Repetição da mesma chamada: devolve a reserva já feita.
    if let Some(id) = repo::booking_by_token(&mut tx, &token).await? {
        let a = repo::partner_appointment(&mut tx, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let v = booking_json(&mut tx, &slot.merchant_id, &a).await?;
        tx.commit().await?;
        return Ok(v);
    }
    let u = &body["user_information"];
    let Some(phone) = u["telephone"]
        .as_str()
        .and_then(mayas_domain::br::normalize_phone)
    else {
        return Ok(failure("USER_CANNOT_USE_SERVICE", "Telefone obrigatório."));
    };
    let Some(pro) = free_pro(&mut tx, &tz, &slot).await? else {
        return Ok(failure("SLOT_UNAVAILABLE", "Horário ocupado."));
    };
    let name = dom::user_name(
        u["given_name"].as_str().unwrap_or(""),
        u["family_name"].as_str().unwrap_or(""),
    );
    let email = u["email"]
        .as_str()
        .map(str::trim)
        .filter(|e| e.contains('@') && e.len() <= 160)
        .map(str::to_lowercase);
    let client = match booking_repo::client_by_phone(&mut tx, &phone).await? {
        Some((_, true)) => {
            return Ok(failure(
                "USER_CANNOT_USE_SERVICE",
                "Cliente sem reserva online.",
            ));
        }
        Some((id, false)) => id,
        None => {
            let f = crate::routes::clients::clean(clients::ClientFields {
                full_name: name.clone(),
                phone: Some(phone.clone()),
                email,
                origin: Some("online".into()),
                address: json!({}),
                ..clients::ClientFields::default()
            })?;
            let id = Uuid::now_v7();
            clients::create(&mut tx, id, &f, None).await?;
            id
        }
    };
    let (d, start) = repo::local_of(&mut tx, &tz, slot.start_sec).await?;
    let unit = mayas_db::repo::units::of_professional(&mut tx, pro.professional_id).await?;
    let appt = Uuid::now_v7();
    let notes: String = body["additional_request"]
        .as_str()
        .unwrap_or("")
        .trim()
        .chars()
        .take(500)
        .collect();
    agenda_repo::create_appointment(
        &mut tx,
        appt,
        unit,
        Some(client),
        "confirmed",
        "google",
        &notes,
        None,
        None,
    )
    .await?;
    let durations: Vec<i64> = pro
        .parts
        .iter()
        .map(|x| i64::from(x.duration_min))
        .collect();
    let starts = mayas_domain::booking::sequence(start, &durations);
    for (k, (part, st)) in pro.parts.iter().zip(&starts).enumerate() {
        agenda_repo::insert_item(
            &mut tx,
            &tz,
            appt,
            &agenda_repo::NewItem {
                id: Uuid::now_v7(),
                service_id: part.service_id,
                professional_id: pro.professional_id,
                day: d,
                start_min: i32::try_from(*st).unwrap_or(0),
                duration_min: part.duration_min,
                processing_offset_min: part.processing_offset_min,
                processing_min: part.processing_min,
                price_cents: part.price_cents,
                fit_in: false,
            },
            i32::try_from(k).unwrap_or(0),
        )
        .await?;
    }
    repo::insert_booking(&mut tx, &token, appt).await?;
    audit::log(
        &mut tx,
        None,
        "appointment.created",
        "appointment",
        Some(appt),
        NONE,
        Some(&json!({"via": "google", "professional_id": pro.professional_id, "day": d.to_string(), "start_min": start})),
    )
    .await?;
    let when = format!(
        "{:02}/{:02} às {:02}:{:02}",
        d.day(),
        u8::from(d.month()),
        start / 60,
        start % 60
    );
    for m in reviews::managers(&mut tx).await? {
        notifications::push(
            &mut tx,
            m,
            "appointment.online",
            &format!("Reserva pelo Google: {name}"),
            &format!("Com {} em {when}", pro.display_name),
            Some(&format!("/agenda?id={appt}")),
        )
        .await?;
    }
    let a = repo::partner_appointment(&mut tx, appt)
        .await?
        .ok_or(ApiError::NotFound)?;
    let v = booking_json(&mut tx, &slot.merchant_id, &a).await?;
    tx.commit().await?;
    Ok(v)
}

async fn update_booking(state: &AppState, body: &Value) -> ApiResult<Value> {
    let b = &body["booking"];
    let id = uuid_of(b["booking_id"].as_str().unwrap_or(""))?;
    let mid = b["slot"]["merchant_id"]
        .as_str()
        .or_else(|| body["merchant_id"].as_str())
        .unwrap_or("");
    let mut tx = super::booking::open(state, mid).await?;
    let a = repo::partner_appointment(&mut tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if b["status"].as_str() != Some("CANCELED") {
        // Só cancelamento pelo Google; remarcar é pela página do salão.
        return Ok(failure(
            "BOOKING_NOT_CANCELLABLE",
            "Só é possível cancelar por aqui.",
        ));
    }
    if a.status != "cancelled" {
        let hours = agenda_repo::settings(&mut tx).await?.online_cancel_hours;
        let left = (a.starts_at - time::OffsetDateTime::now_utc()).whole_minutes();
        if left < i64::from(hours) * 60 || !matches!(a.status.as_str(), "unconfirmed" | "confirmed")
        {
            return Ok(failure(
                "BOOKING_NOT_CANCELLABLE",
                "Fora do prazo de cancelamento.",
            ));
        }
        agenda_repo::set_status(
            &mut tx,
            id,
            "cancelled",
            Some("Cancelado pela cliente no Google"),
        )
        .await?;
        audit::log(
            &mut tx,
            None,
            "appointment.cancelled",
            "appointment",
            Some(id),
            NONE,
            Some(&json!({"via": "google"})),
        )
        .await?;
        for m in reviews::managers(&mut tx).await? {
            notifications::push(
                &mut tx,
                m,
                "appointment.cancelled_by_client",
                "Cancelado pelo Google",
                "A cliente cancelou a reserva feita no Google.",
                Some(&format!("/agenda?id={id}")),
            )
            .await?;
        }
    }
    let a = repo::partner_appointment(&mut tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let v = booking_json(&mut tx, mid, &a).await?;
    tx.commit().await?;
    Ok(v)
}
