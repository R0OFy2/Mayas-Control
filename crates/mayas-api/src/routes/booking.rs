//! Página pública do salão (MK-01), reserva online com agrupamento de
//! serviços (MK-02) e sinal por Pix ou cartão (MK-03). O sinal pago vira
//! crédito da cliente (FN-12) e confirma o horário; sem pagamento no prazo,
//! o horário é liberado.

use axum::body::Body;
use axum::extract::{Multipart, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use mayas_db::repo::agenda::{self as agenda_repo, AgendaSettings};
use mayas_db::repo::booking::{self as repo, Deposit, NewDeposit, PublicService, SalonInfo};
use mayas_db::repo::finance::{self as finance_repo, NewTransaction};
use mayas_db::repo::{audit, catalog, clients, notifications, pix, professionals, reviews};
use mayas_db::{DbError, PgPool, TenantTx};
use mayas_domain::access::{Action, Module};
use mayas_domain::booking::{self as dom, BookingSettings, Flow, Pay, PublicPage};
use mayas_domain::catalog::brl;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::routes::agenda::{OnlinePro, online_slots};
use crate::storage::Storage;
use crate::{ApiError, ApiResult, AppState};

const WEEKDAYS: [&str; 7] = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];

fn hm(m: i64) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Abre a transação do salão pelo endereço público. Conta em modo leitura
/// ou cancelada não tem página.
pub(crate) async fn open(state: &AppState, slug: &str) -> ApiResult<TenantTx> {
    let (tenant, status) = repo::tenant_by_slug(&state.pool, slug)
        .await?
        .ok_or(ApiError::NotFound)?;
    if matches!(status.as_str(), "read_only" | "cancelled") {
        return Err(ApiError::NotFound);
    }
    Ok(TenantTx::begin(&state.pool, tenant.into()).await?)
}

/// Forma Pix ativa e chave cadastrada.
pub(crate) async fn pix_method(tx: &mut TenantTx) -> ApiResult<Option<(Uuid, String)>> {
    let Some(key) = finance_repo::pix_key(tx).await? else {
        return Ok(None);
    };
    let m = finance_repo::payment_methods(tx, true)
        .await?
        .into_iter()
        .find(|m| m.kind == "pix");
    Ok(m.map(|m| (m.id, key)))
}

/// Forma de cartão de crédito ativa (para lançar o sinal pago no cartão).
pub(crate) async fn card_method(
    tx: &mut TenantTx,
) -> ApiResult<Option<finance_repo::PaymentMethod>> {
    Ok(finance_repo::payment_methods(tx, true)
        .await?
        .into_iter()
        .find(|m| m.kind == "credit"))
}

// ---- Página pública ----

#[derive(Debug, Serialize, ToSchema)]
pub struct DayHours {
    /// 0 = domingo.
    pub weekday: u8,
    pub label: &'static str,
    /// "09:00" ou nulo quando fechado.
    pub open: Option<String>,
    pub close: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicPro {
    pub id: Uuid,
    pub display_name: String,
    pub bio: String,
    pub color: String,
    /// Serviços online que ela faz.
    pub service_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicBooking {
    pub enabled: bool,
    #[schema(value_type = String)]
    pub flow: Flow,
    pub max_services: i32,
    pub deposit_bp: i32,
    #[schema(value_type = Vec<String>)]
    pub options: Vec<Pay>,
    pub min_notice_min: i32,
    pub max_days: i32,
    pub cancel_hours: i32,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalonPage {
    pub salon: SalonInfo,
    pub about: String,
    pub amenities: Vec<String>,
    pub instagram: String,
    pub whatsapp: String,
    pub photos: Vec<Uuid>,
    pub hours: Vec<DayHours>,
    pub services: Vec<PublicService>,
    pub professionals: Vec<PublicPro>,
    pub reviews: Vec<reviews::PublicReview>,
    pub rating_count: i64,
    pub rating_avg_x10: i64,
    pub booking: PublicBooking,
}

/// Serviços online que cada profissional faz.
async fn pro_services(tx: &mut TenantTx, services: &[PublicService]) -> ApiResult<Vec<PublicPro>> {
    let mut by_service = Vec::new();
    for s in services {
        by_service.push((s.id, catalog::service_pros(tx, s.id).await?));
    }
    let mut out = Vec::new();
    for p in professionals::list(tx).await? {
        if !p.active || !p.takes_appointments || !p.bookable_online {
            continue;
        }
        let pid = p.id.into_uuid();
        let ids = by_service
            .iter()
            .filter(|(_, custom)| {
                custom
                    .iter()
                    .find(|c| c.professional_id == pid)
                    .is_none_or(|c| c.enabled && c.bookable_online != Some(false))
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            continue;
        }
        out.push(PublicPro {
            id: pid,
            display_name: p.display_name,
            bio: p.bio,
            color: p.color,
            service_ids: ids,
        });
    }
    Ok(out)
}

pub(crate) async fn options(
    state: &AppState,
    tx: &mut TenantTx,
    b: &BookingSettings,
) -> ApiResult<Vec<Pay>> {
    let pix = pix_method(tx).await?.is_some();
    let card = card_method(tx).await?.is_some() && (state.card.simulated() || b.pay_card);
    Ok(dom::options(b, pix, card))
}

#[utoipa::path(get, path = "/api/public/salon/{slug}", tag = "public",
    responses((status = 200, body = SalonPage), (status = 404)))]
pub async fn salon_page(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> ApiResult<Json<SalonPage>> {
    let mut tx = open(&state, &slug).await?;
    let page = repo::page(&mut tx).await?;
    let b = repo::settings(&mut tx).await?;
    if !page.enabled && !b.enabled {
        return Err(ApiError::NotFound);
    }
    let salon = repo::salon(&mut tx).await?;
    let services = repo::services(&mut tx).await?;
    let pros = pro_services(&mut tx, &services).await?;
    // Horário de funcionamento a partir dos expedientes.
    let scheds: Vec<[Vec<mayas_domain::schedule::Interval>; 7]> = professionals::list(&mut tx)
        .await?
        .into_iter()
        .filter(|p| p.active && p.takes_appointments)
        .map(|p| std::array::from_fn(|d| p.schedule.shifts(d)))
        .collect();
    let hours = dom::opening_hours(&scheds)
        .iter()
        .enumerate()
        .map(|(d, h)| DayHours {
            weekday: u8::try_from(d).unwrap_or(0),
            label: WEEKDAYS[d],
            open: h.map(|(a, _)| hm(a)),
            close: h.map(|(_, z)| hm(z)),
        })
        .collect();
    let (reviews, (rating_count, rating_avg_x10)) = if page.show_reviews {
        (
            reviews::public(&mut tx, 12).await?,
            repo::rating(&mut tx).await?,
        )
    } else {
        (Vec::new(), (0, 0))
    };
    let agenda = agenda_repo::settings(&mut tx).await?;
    let tz = agenda_repo::timezone(&mut tx).await?;
    let today = agenda_repo::local_now(&mut tx, &tz).await?.0;
    let options = options(&state, &mut tx, &b).await?;
    tx.commit().await?;
    Ok(Json(SalonPage {
        salon,
        about: page.about,
        amenities: page.amenities,
        instagram: page.instagram,
        whatsapp: page.whatsapp,
        photos: page.photos,
        hours,
        services,
        professionals: pros,
        reviews,
        rating_count,
        rating_avg_x10,
        booking: PublicBooking {
            enabled: b.enabled && !options.is_empty(),
            flow: b.flow,
            max_services: b.max_services,
            deposit_bp: b.deposit_bp,
            options,
            min_notice_min: agenda.online_min_notice_min,
            max_days: agenda.online_max_days,
            cancel_hours: agenda.online_cancel_hours,
            today,
        },
    }))
}

#[utoipa::path(get, path = "/api/public/salon/{slug}/photos/{id}", tag = "public",
    responses((status = 200, description = "Imagem"), (status = 404)))]
pub async fn photo(
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, Uuid)>,
) -> ApiResult<Response> {
    let mut tx = open(&state, &slug).await?;
    let page = repo::page(&mut tx).await?;
    if !page.photos.contains(&id) {
        return Err(ApiError::NotFound);
    }
    let (key, ct) = repo::photo(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    let bytes = state.storage.get(&key).await?;
    Response::builder()
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "public, max-age=86400")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(bytes))
        .map_err(|_| ApiError::Internal)
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SlotsQuery {
    #[serde(with = "mayas_db::fmt::date")]
    #[param(value_type = String)]
    pub date: Date,
    /// Ids dos serviços, separados por vírgula, na ordem.
    pub services: String,
    pub professional_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SlotPro {
    pub professional_id: Uuid,
    pub display_name: String,
    pub duration_min: i32,
    pub price_cents: i64,
    pub starts: Vec<i64>,
}

fn parse_services(s: &str, max: i32) -> ApiResult<Vec<Uuid>> {
    let ids: Vec<Uuid> = s
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .map(|x| x.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| ApiError::invalid("services", "Serviço inválido."))?;
    if ids.is_empty() {
        return Err(ApiError::invalid("services", "Escolha um serviço."));
    }
    if ids.len() > usize::try_from(max).unwrap_or(1) {
        return Err(ApiError::invalid(
            "services",
            format!("Escolha até {max} serviços por reserva."),
        ));
    }
    Ok(ids)
}

fn slot_view(p: OnlinePro) -> SlotPro {
    SlotPro {
        professional_id: p.professional_id,
        display_name: p.display_name,
        duration_min: p.parts.iter().map(|x| x.duration_min).sum(),
        price_cents: p.parts.iter().map(|x| x.price_cents).sum(),
        starts: p.starts,
    }
}

#[utoipa::path(get, path = "/api/public/salon/{slug}/slots", tag = "public", params(SlotsQuery),
    responses((status = 200, body = [SlotPro])))]
pub async fn slots(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<SlotsQuery>,
) -> ApiResult<Json<Vec<SlotPro>>> {
    let mut tx = open(&state, &slug).await?;
    let b = repo::settings(&mut tx).await?;
    if !b.enabled {
        return Err(ApiError::NotFound);
    }
    let ids = parse_services(&q.services, b.max_services)?;
    let tz = agenda_repo::timezone(&mut tx).await?;
    let list = online_slots(&mut tx, &tz, q.date, &ids, q.professional_id).await?;
    tx.commit().await?;
    Ok(Json(list.into_iter().map(slot_view).collect()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BookInput {
    pub services: Vec<Uuid>,
    /// Nulo = qualquer profissional.
    pub professional_id: Option<Uuid>,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub start_min: i64,
    pub name: String,
    pub phone: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub notes: String,
    /// Aceita receber novidades e promoções (consentimento de marketing).
    #[serde(default)]
    pub marketing_opt_in: bool,
    /// Aceite da política de privacidade e das regras de cancelamento.
    pub accept_terms: bool,
    #[schema(value_type = String)]
    pub pay: Pay,
    /// Código do link de indicação (`?indicacao=`), se veio por um.
    #[serde(default)]
    pub referral: Option<String>,
    /// De onde a cliente veio (`?origem=google|instagram`, MK-13).
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BookResult {
    /// Link da reserva: /horario/{token} (ver, pagar o sinal, cancelar).
    pub token: String,
}

#[utoipa::path(post, path = "/api/public/salon/{slug}/book", tag = "public", request_body = BookInput,
    responses((status = 201, body = BookResult), (status = 409), (status = 429)))]
#[allow(clippy::too_many_lines)]
pub async fn book(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Json(i): Json<BookInput>,
) -> ApiResult<(StatusCode, Json<BookResult>)> {
    if !i.accept_terms {
        return Err(ApiError::invalid(
            "accept_terms",
            "Para reservar, aceite a política de privacidade e as regras do salão.",
        ));
    }
    let name = i.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() < 2 || name.chars().count() > 160 {
        return Err(ApiError::invalid("name", "Informe seu nome."));
    }
    let phone = mayas_domain::br::normalize_phone(&i.phone)
        .ok_or_else(|| ApiError::invalid("phone", "Informe um celular com DDD."))?;
    let email = i
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_lowercase);
    if email
        .as_deref()
        .is_some_and(|e| !e.contains('@') || e.len() > 160)
    {
        return Err(ApiError::invalid("email", "E-mail inválido."));
    }
    // Limite de reservas por celular (evita robôs ocupando a agenda).
    let key = format!("book:{slug}:{phone}");
    if state.login_limiter.is_blocked(&key) {
        return Err(ApiError::TooManyRequests);
    }
    let mut tx = open(&state, &slug).await?;
    let b = repo::settings(&mut tx).await?;
    if !b.enabled {
        return Err(ApiError::NotFound);
    }
    let opts = options(&state, &mut tx, &b).await?;
    if !opts.contains(&i.pay) {
        return Err(ApiError::invalid("pay", "Forma de pagamento indisponível."));
    }
    let ids = parse_services(
        &i.services
            .iter()
            .map(Uuid::to_string)
            .collect::<Vec<_>>()
            .join(","),
        b.max_services,
    )?;
    let tz = agenda_repo::timezone(&mut tx).await?;
    let list = online_slots(&mut tx, &tz, i.date, &ids, i.professional_id).await?;
    // Qualquer profissional: a primeira com o horário livre.
    let Some(pro) = list.into_iter().find(|p| p.starts.contains(&i.start_min)) else {
        return Err(ApiError::Clash(
            "Esse horário acabou de ser ocupado. Escolha outro.".into(),
        ));
    };
    // Cliente pelo celular.
    let found = repo::client_by_phone(&mut tx, &phone).await?;
    // Previsão de falta (AG-15): cliente com histórico de faltas paga sinal.
    let mut b = b;
    if let Some((id, false)) = found
        && let Some(bp) = {
            let (today, now_min) = agenda_repo::local_now(&mut tx, &tz).await?;
            let lead = (i.date - today).whole_hours() + (i.start_min - i64::from(now_min)) / 60;
            crate::routes::noshow::online_requirement(&mut tx, id, lead).await?
        }
        && opts.iter().any(|p| matches!(p, Pay::Pix | Pay::Card))
    {
        if i.pay == Pay::Local {
            let total: i64 = pro.parts.iter().map(|x| x.price_cents).sum();
            let how = if opts.contains(&Pay::Pix) && opts.contains(&Pay::Card) {
                "por Pix ou cartão"
            } else if opts.contains(&Pay::Pix) {
                "por Pix"
            } else {
                "no cartão"
            };
            return Err(ApiError::invalid(
                "deposit_required",
                format!(
                    "Para reservar este horário, o salão pede um sinal de {} {how}. Ele vira crédito para usar no dia.",
                    brl(dom::deposit_cents(total, bp))
                ),
            ));
        }
        b.deposit_bp = b.deposit_bp.max(bp);
    }
    let client = match found {
        Some((_, true)) => {
            return Err(ApiError::rule(
                "Não foi possível reservar online. Fale com o salão.",
            ));
        }
        Some((id, false)) => id,
        None => {
            let f = crate::routes::clients::clean(clients::ClientFields {
                full_name: name.clone(),
                phone: Some(phone.clone()),
                email: email.clone(),
                origin: Some("online".into()),
                address: serde_json::json!({}),
                ..clients::ClientFields::default()
            })?;
            let id = Uuid::now_v7();
            clients::create(&mut tx, id, &f, None).await?;
            id
        }
    };
    if i.marketing_opt_in {
        clients::record_consent(&mut tx, client, "marketing", true, "online", None).await?;
    }
    if let Some(code) = i
        .referral
        .as_deref()
        .filter(|c| !c.trim().is_empty() && c.len() <= 12)
    {
        super::loyalty::attach_from_link(&mut tx, code, client).await?;
    }
    // Agendamento com os serviços em sequência.
    let durations: Vec<i64> = pro
        .parts
        .iter()
        .map(|x| i64::from(x.duration_min))
        .collect();
    let starts = dom::sequence(i.start_min, &durations);
    let total: i64 = pro.parts.iter().map(|x| x.price_cents).sum();
    let due = dom::due_now(&b, i.pay, total);
    let unit = mayas_db::repo::units::of_professional(&mut tx, pro.professional_id).await?;
    let appt = Uuid::now_v7();
    let notes: String = i.notes.trim().chars().take(500).collect();
    agenda_repo::create_appointment(
        &mut tx,
        appt,
        unit,
        Some(client),
        "unconfirmed",
        mayas_domain::listing::origin_from_source(i.source.as_deref()),
        &notes,
        None,
        None,
    )
    .await?;
    for (k, (part, start)) in pro.parts.iter().zip(&starts).enumerate() {
        agenda_repo::insert_item(
            &mut tx,
            &tz,
            appt,
            &agenda_repo::NewItem {
                id: Uuid::now_v7(),
                service_id: part.service_id,
                professional_id: pro.professional_id,
                day: i.date,
                start_min: i32::try_from(*start).unwrap_or(0),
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
    audit::log(
        &mut tx,
        None,
        "appointment.created",
        "appointment",
        Some(appt),
        NONE,
        Some(&serde_json::json!({
            "via": mayas_domain::listing::origin_from_source(i.source.as_deref()), "professional_id": pro.professional_id, "day": i.date.to_string(),
            "start_min": i.start_min, "services": ids, "pay": i.pay, "due_cents": due
        })),
    )
    .await?;
    // Link da reserva (ver, pagar, cancelar).
    let token = crate::auth::new_token()?;
    let start_at = sqlx::query_scalar!(
        "SELECT min(starts_at) AS \"s!\" FROM appointment_items WHERE appointment_id = $1",
        appt
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from)?;
    agenda_repo::create_public_token(
        &mut tx,
        &hex::encode(crate::auth::token_hash(&token)),
        "appointment",
        appt,
        start_at + Duration::days(1),
    )
    .await?;
    let domain = state.config.public_domain.clone();
    let link = format!("https://{domain}/horario/{token}");
    // Sinal.
    if due > 0 {
        create_deposit(&state, &mut tx, appt, client, i.pay, due, &b, &link).await?;
    }
    // Confirmação para a cliente e aviso para a equipe.
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let svc_names = catalog_names(&mut tx, &ids).await?;
    let when = format!(
        "{:02}/{:02} às {}",
        i.date.day(),
        u8::from(i.date.month()),
        hm(i.start_min)
    );
    let first = name.split_whitespace().next().unwrap_or("");
    let pay_line = if due > 0 {
        format!(
            " Pague {} em até {} minutos para garantir o horário.",
            brl(due),
            b.hold_min
        )
    } else {
        String::new()
    };
    let body = format!(
        "Oi, {first}! Recebemos sua reserva no {salon}: {svc_names} com {} em {when}.{pay_line} Para ver, pagar ou cancelar: {link}",
        pro.display_name
    );
    agenda_repo::enqueue_message(
        &mut tx,
        "whatsapp",
        &phone,
        Some(client),
        "booking",
        &body,
        Some(("appointment", appt)),
    )
    .await?;
    for u in reviews::managers(&mut tx).await? {
        notifications::push(
            &mut tx,
            u,
            "appointment.online",
            &format!("Nova reserva online: {name}"),
            &format!(
                "{svc_names} com {} em {when}{}",
                pro.display_name,
                if due > 0 {
                    format!(" · aguardando sinal de {}", brl(due))
                } else {
                    String::new()
                }
            ),
            Some(&format!("/agenda?id={appt}")),
        )
        .await?;
    }
    tx.commit().await?;
    state.login_limiter.fail(&key);
    Ok((StatusCode::CREATED, Json(BookResult { token })))
}

async fn catalog_names(tx: &mut TenantTx, ids: &[Uuid]) -> ApiResult<String> {
    let mut names = Vec::new();
    for id in ids {
        if let Some(s) = catalog::service(tx, *id).await? {
            names.push(s.name);
        }
    }
    Ok(names.join(" + "))
}

/// Cria uma cobrança Pix avulsa (sem comanda): (id, txid, vencimento).
pub(crate) async fn new_pix_charge(
    state: &AppState,
    tx: &mut TenantTx,
    amount_cents: i64,
    expires_in_secs: i64,
    prefix: &str,
) -> ApiResult<(Uuid, String, OffsetDateTime)> {
    let (method, key) = pix_method(tx)
        .await?
        .ok_or_else(|| ApiError::rule("Pix indisponível."))?;
    let (salon, city): (String, Option<String>) =
        sqlx::query_as("SELECT name, address->>'city' FROM tenants")
            .fetch_one(tx.conn())
            .await
            .map_err(DbError::from)?;
    let cid = Uuid::now_v7();
    let txid: String = format!("{prefix}{}", cid.simple())
        .chars()
        .take(25)
        .collect();
    let created = state
        .pix
        .create(&crate::integrations::pix::ChargeRequest {
            txid: &txid,
            amount_cents,
            key: &key,
            merchant: &salon,
            city: city.as_deref().unwrap_or("BRASIL"),
            expires_in_secs,
        })
        .await
        .map_err(|e| ApiError::rule(format!("O banco não gerou o Pix: {e}")))?;
    let expires = OffsetDateTime::now_utc() + Duration::seconds(created.expires_in_secs);
    pix::insert(
        tx,
        &pix::NewCharge {
            id: cid,
            txid: &txid,
            order_id: None,
            method_id: method,
            amount_cents,
            payload: &created.payload,
            provider: state.pix.name(),
            expires_at: expires,
            created_by: None,
        },
    )
    .await?;
    Ok((cid, txid, expires))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn create_deposit(
    state: &AppState,
    tx: &mut TenantTx,
    appt: Uuid,
    client: Uuid,
    pay: Pay,
    due: i64,
    b: &BookingSettings,
    link: &str,
) -> ApiResult<()> {
    let id = Uuid::now_v7();
    let hold = OffsetDateTime::now_utc() + Duration::minutes(i64::from(b.hold_min));
    match pay {
        Pay::Pix => {
            let (cid, txid, expires) =
                new_pix_charge(state, tx, due, i64::from(b.hold_min) * 60, "MR").await?;
            let expires = expires.min(hold);
            repo::insert_deposit(
                tx,
                &NewDeposit {
                    id,
                    appointment_id: appt,
                    client_id: client,
                    method: "pix",
                    amount_cents: due,
                    pix_charge_id: Some(cid),
                    provider: state.pix.name(),
                    provider_ref: Some(&txid),
                    checkout_url: None,
                    expires_at: expires,
                },
            )
            .await?;
        }
        Pay::Card => {
            let reference = id.to_string();
            let desc = "Sinal de reserva";
            let c = state
                .card
                .checkout(&crate::integrations::card::CheckoutRequest {
                    reference: &reference,
                    amount_cents: due,
                    description: desc,
                    return_url: link,
                })
                .await
                .map_err(|e| ApiError::rule(format!("Não foi possível abrir o pagamento: {e}")))?;
            repo::insert_deposit(
                tx,
                &NewDeposit {
                    id,
                    appointment_id: appt,
                    client_id: client,
                    method: "card",
                    amount_cents: due,
                    pix_charge_id: None,
                    provider: state.card.name(),
                    provider_ref: Some(&c.id),
                    checkout_url: c.url.as_deref(),
                    expires_at: hold,
                },
            )
            .await?;
        }
        Pay::Local => {}
    }
    Ok(())
}

// ---- Pagamento na página da reserva ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PaymentView {
    /// pix ou card.
    pub method: String,
    pub amount_cents: i64,
    /// pending, paid ou expired.
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    /// Pix copia e cola e QR (SVG).
    pub pix_payload: Option<String>,
    pub qr_svg: Option<String>,
    /// Página do gateway de cartão.
    pub checkout_url: Option<String>,
    /// Provedor simulado: a página mostra "Pagar (simulado)".
    pub simulated: bool,
}

pub(crate) async fn payment_view(
    state: &AppState,
    tx: &mut TenantTx,
    appointment: Uuid,
) -> ApiResult<Option<PaymentView>> {
    let Some(d) = repo::deposit_for(tx, appointment).await? else {
        return Ok(None);
    };
    let (payload, qr) = match d.pix_charge_id {
        Some(c) if d.status == "pending" => match pix::get(tx, c).await? {
            Some(ch) => {
                let v = crate::routes::finance::PixView::from(ch);
                (Some(v.charge.payload.clone()), Some(v.qr_svg))
            }
            None => (None, None),
        },
        _ => (None, None),
    };
    let simulated = match d.method.as_str() {
        "pix" => state.pix.simulated(),
        _ => state.card.simulated(),
    };
    Ok(Some(PaymentView {
        method: d.method,
        amount_cents: d.amount_cents,
        status: d.status,
        expires_at: d.expires_at,
        pix_payload: payload,
        qr_svg: qr,
        checkout_url: d.checkout_url,
        simulated,
    }))
}

/// "Pagar (simulado)" da página da reserva, só com provedor simulado.
pub(crate) async fn simulate_payment(
    state: &AppState,
    tx: &mut TenantTx,
    appointment: Uuid,
) -> ApiResult<()> {
    let d = repo::deposit_for(tx, appointment)
        .await?
        .filter(|d| d.status == "pending")
        .ok_or_else(|| ApiError::rule("Não há pagamento pendente nesta reserva."))?;
    match (d.method.as_str(), d.pix_charge_id) {
        ("pix", Some(cid)) if state.pix.simulated() => {
            let c = pix::get(tx, cid).await?.ok_or(ApiError::NotFound)?;
            pix::mark_paid(
                tx,
                &c.txid,
                c.amount_cents,
                &format!("E{}", Uuid::now_v7().simple()),
                Some("Pagamento simulado"),
                OffsetDateTime::now_utc(),
            )
            .await?;
            settle_pix(tx, cid).await?;
        }
        ("card", _) if state.card.simulated() => {
            settle(tx, &d).await?;
        }
        _ => return Err(ApiError::NotFound),
    }
    Ok(())
}

/// Pix pago (webhook do banco ou simulação): se for sinal de reserva, liquida.
pub(crate) async fn settle_pix(tx: &mut TenantTx, charge: Uuid) -> Result<bool, DbError> {
    let Some(d) = repo::deposit_by_charge(tx, charge).await? else {
        // Mensalidade de assinatura (PC-04).
        return crate::routes::memberships::settle_pix(tx, charge).await;
    };
    let ok = settle(tx, &d).await?;
    if ok {
        pix::mark_used(tx, charge).await.ok();
    }
    Ok(ok)
}

/// Sinal pago: entrada no financeiro, crédito da cliente (FN-12) e horário
/// confirmado. Idempotente.
async fn settle(tx: &mut TenantTx, d: &Deposit) -> Result<bool, DbError> {
    if d.status == "paid" {
        return Ok(false);
    }
    let tz = agenda_repo::timezone(tx).await?;
    let today = agenda_repo::local_now(tx, &tz).await?.0;
    let method = match d.method.as_str() {
        "pix" => match d.pix_charge_id {
            Some(c) => pix::get(tx, c).await?.map(|c| c.method_id),
            None => None,
        },
        _ => finance_repo::payment_methods(tx, true)
            .await?
            .into_iter()
            .find(|m| m.kind == "credit")
            .map(|m| m.id),
    };
    let m = match method {
        Some(id) => finance_repo::payment_method(tx, id).await?,
        None => None,
    };
    let (due_on, settled_on) = match &m {
        Some(m) if m.kind == "credit" => (
            today
                .checked_add(Duration::days(i64::from(m.settle_days)))
                .unwrap_or(today),
            None,
        ),
        _ => (today, Some(today)),
    };
    let category = deposit_category(tx).await?;
    let unit = agenda_repo::default_unit(tx).await?;
    let tid = Uuid::now_v7();
    finance_repo::insert_transaction(
        tx,
        &NewTransaction {
            id: tid,
            unit_id: unit,
            direction: "in",
            description: "Sinal de reserva online",
            category_id: Some(category),
            account_id: m.as_ref().and_then(|m| m.account_id),
            method_id: m.as_ref().map(|m| m.id),
            gross_cents: d.amount_cents,
            fee_cents: 0,
            due_on,
            competence_on: today,
            settled_on,
            order_id: None,
            payment_id: None,
            installment: 1,
            installments: 1,
            client_id: Some(d.client_id),
            professional_id: None,
            created_by: None,
            kind: "entry",
            counterparty: "",
            notes: "",
            document: "",
            recurrence_id: None,
            transfer_id: None,
            cash_session_id: None,
        },
    )
    .await?;
    let ledger = clients::ledger_add(
        tx,
        d.client_id,
        "credit",
        d.amount_cents,
        None,
        "Sinal da reserva online",
        Some(("online_deposit", d.id)),
        None,
    )
    .await?;
    if !repo::mark_deposit_paid(tx, d.id, ledger, tid).await? {
        return Ok(false);
    }
    if let Some(a) = agenda_repo::appointment(tx, d.appointment_id).await?
        && a.status == "unconfirmed"
    {
        agenda_repo::set_status(tx, d.appointment_id, "confirmed", None).await?;
    }
    audit::log(
        tx,
        None,
        "online_deposit.paid",
        "appointment",
        Some(d.appointment_id),
        NONE,
        Some(&serde_json::json!({"deposit": d.id, "method": d.method, "amount_cents": d.amount_cents})),
    )
    .await?;
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            "appointment.deposit_paid",
            &format!("Sinal de {} pago", brl(d.amount_cents)),
            "A reserva online foi confirmada e o valor virou crédito da cliente para usar na comanda.",
            Some(&format!("/agenda?id={}", d.appointment_id)),
        )
        .await?;
    }
    Ok(true)
}

async fn deposit_category(tx: &mut TenantTx) -> Result<Uuid, DbError> {
    if let Some(id) = finance_repo::category_by_key(tx, "deposits").await? {
        return Ok(id);
    }
    let id = Uuid::now_v7();
    let tenant = tx.tenant().into_uuid();
    sqlx::query(
        "INSERT INTO finance_categories (tenant_id, id, direction, name, system_key)
         VALUES ($1, $2, 'in', 'Sinais de reservas online', 'deposits')",
    )
    .bind(tenant)
    .bind(id)
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Libera os horários cujo sinal não foi pago no prazo (todos os salões).
pub async fn expire_all(pool: &PgPool, domain: &str) -> Result<u64, DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += expire(&mut tx, domain).await?;
        tx.commit().await?;
    }
    Ok(n)
}

pub async fn expire(tx: &mut TenantTx, domain: &str) -> Result<u64, DbError> {
    let mut n = 0;
    let tz = agenda_repo::timezone(tx).await?;
    for (appt, release) in repo::expire_due(tx).await? {
        if !release {
            crate::routes::noshow::notify_expired(tx, appt).await?;
            continue;
        }
        let Some(a) = agenda_repo::appointment(tx, appt).await? else {
            continue;
        };
        if a.status != "unconfirmed" {
            continue;
        }
        let reason = "Sinal não pago no prazo";
        agenda_repo::set_status(tx, appt, "cancelled", Some(reason)).await?;
        audit::log(
            tx,
            None,
            "appointment.status",
            "appointment",
            Some(appt),
            Some(&serde_json::json!({"status": a.status})),
            Some(&serde_json::json!({"status": "cancelled", "reason": reason})),
        )
        .await?;
        let items: Vec<(Uuid, Date)> = sqlx::query_as(
            "SELECT DISTINCT i.professional_id, (i.starts_at AT TIME ZONE $2)::date
             FROM appointment_items i WHERE i.appointment_id = $1",
        )
        .bind(appt)
        .bind(&tz)
        .fetch_all(tx.conn())
        .await?;
        for (pro, day) in items {
            if crate::routes::agenda::offer_freed_tx(tx, domain, None, &tz, pro, day)
                .await
                .is_err()
            {
                tracing::warn!("falha ao oferecer horário liberado à lista de espera");
            }
        }
        n += 1;
    }
    Ok(n)
}

// ---- Configuração (Marketing) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PageSettings {
    #[schema(value_type = Object)]
    pub page: PublicPage,
    #[schema(value_type = Object)]
    pub booking: BookingSettings,
    pub online_min_notice_min: i32,
    pub online_max_days: i32,
    pub online_cancel_hours: i32,
    /// Endereço da página.
    pub url: String,
    pub slug: String,
    pub photos: Vec<clients::FileRow>,
    pub amenity_suggestions: Vec<&'static str>,
    /// Pix pronto (chave e forma ativa) e cartão (forma de crédito ativa).
    pub pix_ready: bool,
    pub card_ready: bool,
    pub pix_simulated: bool,
    pub card_simulated: bool,
    /// Serviços e profissionais marcados para a agenda online.
    pub online_services: i64,
    pub online_professionals: i64,
}

async fn page_settings(ctx: &mut Ctx) -> ApiResult<PageSettings> {
    let mut page = repo::page(&mut ctx.tx).await?;
    let booking = repo::settings(&mut ctx.tx).await?;
    let agenda: AgendaSettings = agenda_repo::settings(&mut ctx.tx).await?;
    let salon = repo::salon(&mut ctx.tx).await?;
    let tenant = ctx.tenant().into_uuid();
    let photos = clients::files(&mut ctx.tx, "salon", tenant).await?;
    page.photos.retain(|p| photos.iter().any(|f| f.id == *p));
    let services = repo::services(&mut ctx.tx).await?;
    let pros = pro_services(&mut ctx.tx, &services).await?;
    Ok(PageSettings {
        url: format!(
            "https://{}/s/{}",
            ctx.state.config.public_domain, salon.slug
        ),
        slug: salon.slug,
        page,
        booking,
        online_min_notice_min: agenda.online_min_notice_min,
        online_max_days: agenda.online_max_days,
        online_cancel_hours: agenda.online_cancel_hours,
        photos,
        amenity_suggestions: dom::AMENITIES.to_vec(),
        pix_ready: pix_method(&mut ctx.tx).await?.is_some(),
        card_ready: card_method(&mut ctx.tx).await?.is_some(),
        pix_simulated: ctx.state.pix.simulated(),
        card_simulated: ctx.state.card.simulated(),
        online_services: i64::try_from(services.len()).unwrap_or(0),
        online_professionals: i64::try_from(pros.len()).unwrap_or(0),
    })
}

#[utoipa::path(get, path = "/api/public-page", tag = "marketing", responses((status = 200, body = PageSettings)))]
pub async fn get_settings(mut ctx: Ctx) -> ApiResult<Json<PageSettings>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let s = page_settings(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(s))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    #[schema(value_type = Object)]
    pub page: PublicPage,
    #[schema(value_type = Object)]
    pub booking: BookingSettings,
    pub online_min_notice_min: i32,
    pub online_max_days: i32,
    pub online_cancel_hours: i32,
}

#[utoipa::path(put, path = "/api/public-page", tag = "marketing", request_body = PageInput,
    responses((status = 200, body = PageSettings)))]
pub async fn put_settings(
    mut ctx: Ctx,
    Json(mut i): Json<PageInput>,
) -> ApiResult<Json<PageSettings>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    i.page.about = i.page.about.trim().to_owned();
    i.page.instagram = i.page.instagram.trim().trim_start_matches('@').to_owned();
    i.page.amenities = i
        .page
        .amenities
        .iter()
        .map(|a| a.trim().to_owned())
        .collect();
    i.page.whatsapp = if i.page.whatsapp.trim().is_empty() {
        String::new()
    } else {
        mayas_domain::br::normalize_phone(&i.page.whatsapp)
            .ok_or_else(|| ApiError::invalid("whatsapp", "WhatsApp com DDD."))?
    };
    dom::validate_page(&i.page).map_err(|(f, m)| ApiError::invalid(f, m))?;
    dom::validate_booking(&i.booking).map_err(|(f, m)| ApiError::invalid(f, m))?;
    if !(0..=10_080).contains(&i.online_min_notice_min) {
        return Err(ApiError::invalid(
            "online_min_notice_min",
            "Antecedência de 0 a 7 dias.",
        ));
    }
    if !(1..=365).contains(&i.online_max_days) {
        return Err(ApiError::invalid("online_max_days", "De 1 a 365 dias."));
    }
    if !(0..=168).contains(&i.online_cancel_hours) {
        return Err(ApiError::invalid(
            "online_cancel_hours",
            "Cancelamento até 0 a 168 horas antes.",
        ));
    }
    let tenant = ctx.tenant().into_uuid();
    let photos = clients::files(&mut ctx.tx, "salon", tenant).await?;
    i.page.photos.retain(|p| photos.iter().any(|f| f.id == *p));
    let before_page = repo::page(&mut ctx.tx).await?;
    let before_booking = repo::settings(&mut ctx.tx).await?;
    repo::set_page(&mut ctx.tx, &i.page).await?;
    repo::set_settings(&mut ctx.tx, &i.booking).await?;
    let mut agenda = agenda_repo::settings(&mut ctx.tx).await?;
    agenda.online_min_notice_min = i.online_min_notice_min;
    agenda.online_max_days = i.online_max_days;
    agenda.online_cancel_hours = i.online_cancel_hours;
    agenda_repo::save_settings(&mut ctx.tx, &agenda).await?;
    ctx.audit(
        "public_page.updated",
        "tenant",
        None,
        Some(&serde_json::json!({"page": before_page, "booking": before_booking})),
        Some(&serde_json::json!({"page": i.page, "booking": i.booking,
            "notice": i.online_min_notice_min, "max_days": i.online_max_days, "cancel_hours": i.online_cancel_hours})),
    )
    .await?;
    let s = page_settings(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(s))
}

/// Envia uma foto da página (multipart, campo `file`). Entra no fim da lista.
#[utoipa::path(post, path = "/api/public-page/photos", tag = "marketing",
    responses((status = 201, body = PageSettings)))]
pub async fn upload_photo(
    mut ctx: Ctx,
    mut mp: Multipart,
) -> ApiResult<(StatusCode, Json<PageSettings>)> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let mut page = repo::page(&mut ctx.tx).await?;
    if page.photos.len() >= dom::MAX_PHOTOS {
        return Err(ApiError::rule(format!(
            "A página aceita até {} fotos.",
            dom::MAX_PHOTOS
        )));
    }
    let tenant = ctx.tenant().into_uuid();
    let mut saved = None;
    while let Some(field) = mp
        .next_field()
        .await
        .map_err(|_| ApiError::bad("Envio inválido."))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let name: String = field
            .file_name()
            .unwrap_or("foto")
            .chars()
            .take(200)
            .collect();
        let ct = field.content_type().unwrap_or("").to_owned();
        if !matches!(ct.as_str(), "image/jpeg" | "image/png" | "image/webp") {
            return Err(ApiError::invalid(
                "file",
                "Envie uma foto JPG, PNG ou WebP.",
            ));
        }
        let bytes = field
            .bytes()
            .await
            .map_err(|_| ApiError::invalid("file", "Foto grande demais (até 15 MB)."))?;
        if bytes.len() > crate::storage::MAX_UPLOAD {
            return Err(ApiError::invalid("file", "Foto grande demais (até 15 MB)."));
        }
        let fid = Uuid::now_v7();
        let key = Storage::new_key(tenant, fid);
        ctx.state.storage.put(&key, &bytes).await?;
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let by = Some(ctx.user.id.into_uuid());
        clients::add_file(
            &mut ctx.tx,
            fid,
            "salon",
            tenant,
            "photo",
            &name,
            &ct,
            size,
            &key,
            by,
        )
        .await?;
        saved = Some(fid);
    }
    let Some(fid) = saved else {
        return Err(ApiError::invalid("file", "Escolha uma foto."));
    };
    page.photos.push(fid);
    repo::set_page(&mut ctx.tx, &page).await?;
    ctx.audit(
        "public_page.photo_added",
        "tenant",
        None,
        NONE,
        Some(&serde_json::json!({"file": fid})),
    )
    .await?;
    let s = page_settings(&mut ctx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(s)))
}
