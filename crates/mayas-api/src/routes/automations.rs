//! Lembretes com confirmação em 1 toque (MK-04), automações (MK-05) e
//! central de saúde das mensagens com reenvio por SMS (MK-06).
//!
//! As automações rodam de hora em hora no servidor ([`run_all`]); cada envio
//! é reservado em `automation_sends` antes de entrar na fila, então a mesma
//! mensagem nunca sai duas vezes.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::automations::{self as repo, Automation, Message, MessageFilter, Target};
use mayas_db::repo::{audit, notifications, reviews};
use mayas_db::{DbError, PgPool, TenantTx};
use mayas_domain::access::{Action, Module};
use mayas_domain::automation::{self as dom, Health, Kind, OffsetUnit};
use mayas_domain::catalog::brl;
use serde::{Deserialize, Serialize};
use time::Duration;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

fn defaults() -> Vec<repo::Default<'static>> {
    Kind::ALL
        .into_iter()
        .map(|k| repo::Default {
            kind: k.as_str(),
            enabled: k.default_enabled(),
            template: k.default_template(),
            offset: k.default_offset(),
        })
        .collect()
}

/// Valores de exemplo para a prévia.
fn sample(kind: Kind, salon: &str) -> Vec<(&'static str, String)> {
    let mut v = vec![
        ("nome", "Beatriz".to_owned()),
        ("salao", salon.to_owned()),
        ("servico", "Corte feminino".to_owned()),
        ("profissional", "Ana".to_owned()),
        ("data", "12/12".to_owned()),
        ("hora", "14:30".to_owned()),
        ("pacote", "Escova 10 sessões".to_owned()),
        ("sessoes", "3 sessões".to_owned()),
        ("valor", brl(8500)),
        (
            "cuidados",
            "Evite lavar o cabelo nas próximas 48 horas.".to_owned(),
        ),
    ];
    let link = match kind {
        Kind::Reminder => "https://mayascontrol.com.br/horario/…",
        Kind::Review => "https://mayascontrol.com.br/avaliar/…",
        _ => "https://mayascontrol.com.br/s/seu-salao",
    };
    v.push(("link", link.to_owned()));
    v
}

fn render(template: &str, vars: &[(&'static str, String)]) -> String {
    let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    dom::render(template, &refs)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AutomationView {
    #[serde(flatten)]
    pub automation: Automation,
    pub label: &'static str,
    pub help: &'static str,
    pub promotional: bool,
    #[schema(value_type = String)]
    pub unit: OffsetUnit,
    pub offset_min: i32,
    pub offset_max: i32,
    pub uses_send_hour: bool,
    pub fields: Vec<&'static str>,
    pub default_template: &'static str,
    /// Texto com valores de exemplo.
    pub preview: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AutomationList {
    pub automations: Vec<AutomationView>,
    /// Sem provedor de WhatsApp configurado: as mensagens ficam como simuladas.
    pub simulated: bool,
}

fn view(a: Automation, salon: &str) -> Option<AutomationView> {
    let k = Kind::parse(&a.kind)?;
    let (offset_min, offset_max) = k.offset_range();
    let preview = render(&a.template, &sample(k, salon));
    Some(AutomationView {
        automation: a,
        label: k.label(),
        help: k.help(),
        promotional: k.promotional(),
        unit: k.unit(),
        offset_min,
        offset_max,
        uses_send_hour: k.uses_send_hour(),
        fields: k.fields().to_vec(),
        default_template: k.default_template(),
        preview,
    })
}

async fn views(ctx: &mut Ctx) -> ApiResult<Vec<AutomationView>> {
    repo::ensure(&mut ctx.tx, &defaults()).await?;
    let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
    let mut list: Vec<AutomationView> = repo::list(&mut ctx.tx)
        .await?
        .into_iter()
        .filter_map(|a| view(a, &salon))
        .collect();
    let order = |k: &str| Kind::ALL.iter().position(|x| x.as_str() == k);
    list.sort_by_key(|v| order(&v.automation.kind));
    Ok(list)
}

#[utoipa::path(get, path = "/api/automations", tag = "marketing", responses((status = 200, body = AutomationList)))]
pub async fn list(mut ctx: Ctx) -> ApiResult<Json<AutomationList>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let automations = views(&mut ctx).await?;
    let simulated = ctx.state.messenger.simulated();
    ctx.commit().await?;
    Ok(Json(AutomationList {
        automations,
        simulated,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AutomationInput {
    pub enabled: bool,
    pub template: String,
    #[serde(default)]
    pub offset_value: i32,
    #[serde(default = "ten")]
    pub send_hour: i32,
    pub version: i64,
}

fn ten() -> i32 {
    10
}

#[utoipa::path(put, path = "/api/automations/{kind}", tag = "marketing", request_body = AutomationInput,
    responses((status = 200, body = AutomationView), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(kind): Path<String>,
    Json(i): Json<AutomationInput>,
) -> ApiResult<Json<AutomationView>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let k = Kind::parse(&kind).ok_or(ApiError::NotFound)?;
    let template = i.template.trim();
    dom::check_template(k, template).map_err(|e| ApiError::invalid("template", e))?;
    let offset = if k.unit() == OffsetUnit::None {
        0
    } else {
        i.offset_value
    };
    dom::check_timing(k, offset, i.send_hour).map_err(|e| {
        if (dom::FIRST_HOUR..=dom::LAST_HOUR).contains(&i.send_hour) {
            ApiError::invalid("offset_value", e)
        } else {
            ApiError::invalid("send_hour", e)
        }
    })?;
    repo::ensure(&mut ctx.tx, &defaults()).await?;
    let before = repo::get(&mut ctx.tx, k.as_str())
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::update(
        &mut ctx.tx,
        k.as_str(),
        i.enabled,
        template,
        offset,
        i.send_hour,
        i.version,
    )
    .await?;
    ctx.audit(
        "automation.updated",
        "automation",
        Some(before.id),
        Some(&serde_json::json!({
            "kind": k.as_str(), "enabled": before.enabled, "template": before.template,
            "offset": before.offset_value, "send_hour": before.send_hour
        })),
        Some(&serde_json::json!({
            "kind": k.as_str(), "enabled": i.enabled, "template": template,
            "offset": offset, "send_hour": i.send_hour
        })),
    )
    .await?;
    let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
    let a = repo::get(&mut ctx.tx, k.as_str())
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(view(a, &salon).ok_or(ApiError::NotFound)?))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RunResult {
    pub queued: u64,
    /// Fora do horário de envio (as mensagens automáticas saem das 8h às 20h).
    pub outside_hours: bool,
}

/// Roda as automações agora (as mesmas regras da rotina de hora em hora).
#[utoipa::path(post, path = "/api/automations/run", tag = "marketing", responses((status = 200, body = RunResult)))]
pub async fn run_now(mut ctx: Ctx) -> ApiResult<Json<RunResult>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let domain = ctx.state.config.public_domain.clone();
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let hour = agenda_repo::local_now(&mut ctx.tx, &tz).await?.1 / 60;
    let outside_hours = !(dom::FIRST_HOUR..=dom::LAST_HOUR).contains(&hour);
    let queued = run(&mut ctx.tx, &domain, None).await?;
    ctx.audit(
        "automation.run",
        "automation",
        None,
        NONE,
        Some(&serde_json::json!({ "queued": queued })),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(RunResult {
        queued,
        outside_hours,
    }))
}

// ---- Rotina ----

/// Roda as automações de todos os salões.
pub async fn run_all(pool: &PgPool, domain: &str) -> Result<u64, DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += run(&mut tx, domain, None).await?;
        tx.commit().await?;
    }
    Ok(n)
}

async fn new_link(
    tx: &mut TenantTx,
    kind: &str,
    reference: Uuid,
    expires: time::OffsetDateTime,
) -> Result<String, DbError> {
    let token = crate::auth::new_token().map_err(|_| DbError::NotFound)?;
    agenda_repo::create_public_token(
        tx,
        &hex::encode(crate::auth::token_hash(&token)),
        kind,
        reference,
        expires,
    )
    .await?;
    Ok(token)
}

/// Roda as automações ligadas de um salão. Devolve quantas mensagens
/// entraram na fila.
///
/// `hour` força a hora local (testes); `None` usa o relógio do salão.
pub async fn run(tx: &mut TenantTx, domain: &str, hour: Option<i32>) -> Result<u64, DbError> {
    repo::ensure(tx, &defaults()).await?;
    let tz = agenda_repo::timezone(tx).await?;
    let (today, now_min) = agenda_repo::local_now(tx, &tz).await?;
    let hour = hour.unwrap_or(now_min / 60);
    let salon = agenda_repo::salon_name(tx).await?;
    let booking = format!("https://{domain}/s/{}", repo::slug(tx).await?);
    let back = |days: i32| {
        today
            .checked_sub(Duration::days(i64::from(days)))
            .unwrap_or(today)
    };
    let mut queued = 0;
    for a in repo::list(tx).await? {
        let Some(kind) = Kind::parse(&a.kind) else {
            continue;
        };
        // Pacote vencendo tem rotina própria (Pacotes), que lê esta configuração.
        if !a.enabled || kind == Kind::PackageExpiring || !dom::in_window(kind, a.send_hour, hour) {
            continue;
        }
        let targets: Vec<Target> = match kind {
            Kind::Reminder => repo::reminders(tx, &tz, a.offset_value).await?,
            Kind::Birthday => repo::birthdays(tx, today).await?,
            Kind::Winback => repo::winback(tx, &tz, back(a.offset_value)).await?,
            Kind::Care => repo::care(tx, &tz, back(a.offset_value)).await?,
            Kind::Return => repo::returns(tx, &tz, today).await?,
            Kind::Welcome => repo::welcome(tx).await?,
            Kind::OnlineInvite => repo::online_invite(tx, &tz, back(a.offset_value)).await?,
            Kind::Billing => repo::debtors(tx).await?,
            Kind::Review => repo::review_due(tx, a.offset_value).await?,
            Kind::PackageExpiring => Vec::new(),
        };
        for t in targets {
            let key = if kind == Kind::Billing {
                let period = today.to_julian_day() / a.offset_value.max(1);
                format!("{}:{period}", t.key)
            } else {
                t.key.clone()
            };
            if !repo::claim(tx, kind.as_str(), &key, Some(t.client_id)).await? {
                continue;
            }
            let mut vars: Vec<(&'static str, String)> = vec![
                ("nome", dom::first_name(&t.name).to_owned()),
                ("salao", salon.clone()),
                ("link", booking.clone()),
            ];
            let mut template = a.template.clone();
            let mut reference: Option<(&str, Uuid)> = None;
            match kind {
                Kind::Reminder => {
                    let id: Uuid = t.key.parse().unwrap_or_default();
                    let expires =
                        t.at.unwrap_or_else(time::OffsetDateTime::now_utc) + Duration::days(1);
                    let token = new_link(tx, "appointment", id, expires).await?;
                    vars.retain(|(k, _)| *k != "link");
                    vars.push(("link", format!("https://{domain}/horario/{token}")));
                    vars.push(("servico", t.a.clone()));
                    vars.push(("profissional", t.b.clone()));
                    if let Some(l) = t.local {
                        vars.push(("data", format!("{:02}/{:02}", l.day(), u8::from(l.month()))));
                        vars.push(("hora", format!("{:02}:{:02}", l.hour(), l.minute())));
                    }
                    reference = Some(("appointment", id));
                }
                Kind::Review => {
                    let id: Uuid = t.key.parse().unwrap_or_default();
                    let expires = time::OffsetDateTime::now_utc() + Duration::days(30);
                    let token = new_link(tx, "review", id, expires).await?;
                    vars.retain(|(k, _)| *k != "link");
                    vars.push(("link", format!("https://{domain}/avaliar/{token}")));
                    reference = Some(("order", id));
                }
                Kind::Care => {
                    vars.push(("servico", t.a.clone()));
                    vars.push(("cuidados", t.b.chars().take(500).collect()));
                    reference = t.key.parse().ok().map(|id| ("order", id));
                }
                Kind::Return => {
                    vars.push(("servico", t.a.clone()));
                    // Texto de retorno próprio do serviço, se houver.
                    if !t.b.trim().is_empty() {
                        template = t.b.clone();
                    }
                }
                Kind::Billing => {
                    vars.push(("valor", brl(t.a.parse().unwrap_or(0))));
                }
                _ => {}
            }
            let body = render(&template, &vars);
            let id = agenda_repo::enqueue_message(
                tx,
                "whatsapp",
                &t.phone,
                Some(t.client_id),
                kind.as_str(),
                &body,
                reference,
            )
            .await?;
            repo::set_claim_message(tx, kind.as_str(), &key, id).await?;
            queued += 1;
        }
    }
    Ok(queued)
}

// ---- Link do lembrete: confirmar, remarcar, cancelar ----

async fn resolve_appointment(state: &AppState, token: &str) -> ApiResult<(Uuid, Uuid)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    agenda_repo::resolve_public_token(&state.pool, &hash, "appointment")
        .await?
        .ok_or(ApiError::NotFound)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicAppointment {
    pub salon: String,
    pub client_first_name: String,
    /// unconfirmed, confirmed, cancelled...
    pub status: String,
    pub items: Vec<repo::PublicItem>,
    pub can_confirm: bool,
    pub can_cancel: bool,
    /// Prazo para cancelar pelo link (horas antes).
    pub cancel_hours: i32,
    pub reschedule_requested: bool,
    /// Sinal da reserva online (Pix ou cartão), se houver.
    pub payment: Option<crate::routes::booking::PaymentView>,
}

async fn public_view(
    state: &AppState,
    tx: &mut TenantTx,
    appointment: Uuid,
) -> ApiResult<PublicAppointment> {
    let a = agenda_repo::appointment(tx, appointment)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tz = agenda_repo::timezone(tx).await?;
    let items = repo::public_items(tx, &tz, appointment).await?;
    let first = items.first().map(|i| i.starts_at);
    let settings = agenda_repo::settings(tx).await?;
    let now = time::OffsetDateTime::now_utc();
    let open = matches!(a.status.as_str(), "unconfirmed" | "confirmed");
    let can_cancel = open
        && first
            .is_some_and(|f| now + Duration::hours(i64::from(settings.online_cancel_hours)) <= f);
    let name = match a.client_id {
        Some(c) => repo::client_name(tx, c).await?,
        None => String::new(),
    };
    let payment = crate::routes::booking::payment_view(state, tx, appointment).await?;
    // Com sinal pendente, quem confirma é o pagamento.
    let pending = payment.as_ref().is_some_and(|p| p.status == "pending");
    Ok(PublicAppointment {
        salon: agenda_repo::salon_name(tx).await?,
        client_first_name: dom::first_name(&name).to_owned(),
        can_confirm: a.status == "unconfirmed" && !pending && first.is_some_and(|f| now < f),
        can_cancel,
        cancel_hours: settings.online_cancel_hours,
        reschedule_requested: repo::reschedule_requested(tx, appointment).await?.is_some(),
        status: a.status,
        items,
        payment,
    })
}

#[utoipa::path(get, path = "/api/public/appointment/{token}", tag = "public",
    responses((status = 200, body = PublicAppointment), (status = 404)))]
pub async fn public_appointment(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicAppointment>> {
    let (tenant, appointment) = resolve_appointment(&state, &token).await?;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let v = public_view(&state, &mut tx, appointment).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublicAppointmentAction {
    /// confirm, cancel, reschedule ou simulate_payment (provedor simulado).
    pub action: String,
}

#[utoipa::path(post, path = "/api/public/appointment/{token}", tag = "public", request_body = PublicAppointmentAction,
    responses((status = 200, body = PublicAppointment), (status = 409)))]
pub async fn public_appointment_action(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(i): Json<PublicAppointmentAction>,
) -> ApiResult<Json<PublicAppointment>> {
    let (tenant, appointment) = resolve_appointment(&state, &token).await?;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let v = public_view(&state, &mut tx, appointment).await?;
    let when = v
        .items
        .first()
        .map(|f| format!("{} às {}", f.local_date, f.local_time))
        .unwrap_or_default();
    let who = if v.client_first_name.is_empty() {
        "A cliente".to_owned()
    } else {
        v.client_first_name.clone()
    };
    let link = format!("/agenda?id={appointment}");
    match i.action.as_str() {
        "confirm" => {
            if v.status == "confirmed" {
                return Ok(Json(v));
            }
            if !v.can_confirm {
                return Err(ApiError::rule(
                    "Este horário não pode mais ser confirmado pelo link.",
                ));
            }
            agenda_repo::set_status(&mut tx, appointment, "confirmed", None).await?;
            audit::log(
                &mut tx,
                None,
                "appointment.status",
                "appointment",
                Some(appointment),
                Some(&serde_json::json!({"status": v.status})),
                Some(&serde_json::json!({"status": "confirmed", "via": "link"})),
            )
            .await?;
        }
        "cancel" => {
            if !v.can_cancel {
                return Err(ApiError::rule(format!(
                    "Pelo link dá para cancelar até {} horas antes. Fale com o salão.",
                    v.cancel_hours
                )));
            }
            let reason = "Cancelado pela cliente pelo link do lembrete";
            agenda_repo::set_status(&mut tx, appointment, "cancelled", Some(reason)).await?;
            audit::log(
                &mut tx,
                None,
                "appointment.status",
                "appointment",
                Some(appointment),
                Some(&serde_json::json!({"status": v.status})),
                Some(&serde_json::json!({"status": "cancelled", "reason": reason, "via": "link"})),
            )
            .await?;
            for u in reviews::managers(&mut tx).await? {
                notifications::push(
                    &mut tx,
                    u,
                    "appointment.cancelled_by_client",
                    &format!("{who} cancelou o horário de {when}"),
                    "Cancelado pelo link do lembrete. O horário foi oferecido à lista de espera.",
                    Some(&link),
                )
                .await?;
            }
            // O horário liberado vai para a lista de espera.
            let tz = agenda_repo::timezone(&mut tx).await?;
            let mut seen = Vec::new();
            for it in &v.items {
                if seen.contains(&(it.professional_id, it.day)) {
                    continue;
                }
                seen.push((it.professional_id, it.day));
                crate::routes::agenda::offer_freed_tx(
                    &mut tx,
                    &state.config.public_domain,
                    None,
                    &tz,
                    it.professional_id,
                    it.day,
                )
                .await?;
            }
        }
        "reschedule" => {
            if !matches!(v.status.as_str(), "unconfirmed" | "confirmed") {
                return Err(ApiError::rule("Este horário não está mais marcado."));
            }
            if !v.reschedule_requested {
                repo::request_reschedule(&mut tx, appointment).await?;
                audit::log(
                    &mut tx,
                    None,
                    "appointment.reschedule_requested",
                    "appointment",
                    Some(appointment),
                    NONE,
                    Some(&serde_json::json!({"via": "link"})),
                )
                .await?;
                for u in reviews::managers(&mut tx).await? {
                    notifications::push(
                        &mut tx,
                        u,
                        "appointment.reschedule_requested",
                        &format!("{who} quer remarcar o horário de {when}"),
                        "Pedido pelo link do lembrete. Chame a cliente para combinar o novo horário.",
                        Some(&link),
                    )
                    .await?;
                }
            }
        }
        "simulate_payment" => {
            crate::routes::booking::simulate_payment(&state, &mut tx, appointment).await?;
        }
        _ => return Err(ApiError::invalid("action", "Ação inválida.")),
    }
    let v = public_view(&state, &mut tx, appointment).await?;
    tx.commit().await?;
    Ok(Json(v))
}

// ---- Central de mensagens (MK-06) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct KindCount {
    pub kind: String,
    pub n: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageCenter {
    #[schema(value_type = Object)]
    pub health: Health,
    /// Falhas ainda não reenviadas, por tipo.
    pub failures_by_kind: Vec<KindCount>,
    pub items: Vec<Message>,
    pub sms_fallback: bool,
    pub simulated: bool,
}

#[utoipa::path(get, path = "/api/messages", tag = "marketing", params(MessageFilter),
    responses((status = 200, body = MessageCenter)))]
pub async fn messages(
    mut ctx: Ctx,
    Query(f): Query<MessageFilter>,
) -> ApiResult<Json<MessageCenter>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let days = f.days.unwrap_or(7).clamp(1, 90);
    let health = dom::health(&repo::status_counts(&mut ctx.tx, days).await?);
    let failures_by_kind = repo::failures_by_kind(&mut ctx.tx, days)
        .await?
        .into_iter()
        .map(|(kind, n)| KindCount { kind, n })
        .collect();
    let items = repo::messages(&mut ctx.tx, &f).await?;
    let sms_fallback = repo::sms_fallback(&mut ctx.tx).await?;
    let simulated = ctx.state.messenger.simulated();
    ctx.commit().await?;
    Ok(Json(MessageCenter {
        health,
        failures_by_kind,
        items,
        sms_fallback,
        simulated,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResendInput {
    /// whatsapp ou sms.
    pub channel: String,
}

#[utoipa::path(post, path = "/api/messages/{id}/resend", tag = "marketing", request_body = ResendInput,
    responses((status = 200, body = Message), (status = 409)))]
pub async fn resend(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ResendInput>,
) -> ApiResult<Json<Message>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    if !matches!(i.channel.as_str(), "whatsapp" | "sms") {
        return Err(ApiError::invalid("channel", "Escolha WhatsApp ou SMS."));
    }
    let m = repo::message(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if m.status == "queued" {
        return Err(ApiError::rule("Esta mensagem ainda está na fila."));
    }
    if m.resent_at.is_some() {
        return Err(ApiError::rule("Esta mensagem já foi reenviada."));
    }
    let new_id = repo::resend(&mut ctx.tx, id, &i.channel).await?;
    ctx.audit(
        "message.resent",
        "outbound_message",
        Some(id),
        Some(&serde_json::json!({"status": m.status, "channel": m.channel})),
        Some(&serde_json::json!({"new_id": new_id, "channel": i.channel})),
    )
    .await?;
    let n = repo::message(&mut ctx.tx, new_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(n))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MessageSettings {
    pub sms_fallback: bool,
}

#[utoipa::path(put, path = "/api/messages/settings", tag = "marketing", request_body = MessageSettings,
    responses((status = 200)))]
pub async fn settings(
    mut ctx: Ctx,
    Json(i): Json<MessageSettings>,
) -> ApiResult<Json<serde_json::Value>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let before = repo::sms_fallback(&mut ctx.tx).await?;
    repo::set_sms_fallback(&mut ctx.tx, i.sms_fallback).await?;
    ctx.audit(
        "message.settings",
        "tenant",
        None,
        Some(&serde_json::json!({"sms_fallback": before})),
        Some(&serde_json::json!({"sms_fallback": i.sms_fallback})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(serde_json::json!({"sms_fallback": i.sms_fallback})))
}

// ---- Webhook de status do WhatsApp Cloud API ----

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct VerifyQuery {
    #[serde(rename = "hub.mode")]
    pub mode: Option<String>,
    #[serde(rename = "hub.verify_token")]
    pub verify_token: Option<String>,
    #[serde(rename = "hub.challenge")]
    pub challenge: Option<String>,
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Validação da URL pela Meta (devolve o `hub.challenge`).
#[utoipa::path(get, path = "/api/public/messages/whatsapp", tag = "public", params(VerifyQuery),
    responses((status = 200, body = String), (status = 403)))]
pub async fn whatsapp_verify(
    State(state): State<AppState>,
    Query(q): Query<VerifyQuery>,
) -> ApiResult<String> {
    let Some(expected) = state.config.whatsapp_verify_token.as_deref() else {
        return Err(ApiError::NotFound);
    };
    let ok = q.mode.as_deref() == Some("subscribe")
        && same(
            q.verify_token.as_deref().unwrap_or("").as_bytes(),
            expected.as_bytes(),
        );
    if !ok {
        return Err(ApiError::Forbidden);
    }
    Ok(q.challenge.unwrap_or_default())
}

/// Um aviso de status tirado do corpo do webhook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusUpdate {
    pub provider_id: String,
    pub status: String,
    pub error: Option<String>,
}

/// Lê `entry[].changes[].value.statuses[]` (formato da Meta).
#[must_use]
pub fn parse_statuses(body: &[u8]) -> Vec<StatusUpdate> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let empty = Vec::new();
    for e in v["entry"].as_array().unwrap_or(&empty) {
        for c in e["changes"].as_array().unwrap_or(&empty) {
            for s in c["value"]["statuses"].as_array().unwrap_or(&empty) {
                let (Some(id), Some(st)) = (s["id"].as_str(), s["status"].as_str()) else {
                    continue;
                };
                let error = s["errors"][0]["error_data"]["details"]
                    .as_str()
                    .or_else(|| s["errors"][0]["title"].as_str())
                    .or_else(|| s["errors"][0]["message"].as_str())
                    .map(str::to_owned);
                out.push(StatusUpdate {
                    provider_id: id.to_owned(),
                    status: st.to_owned(),
                    error,
                });
            }
        }
    }
    out
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StatusResult {
    /// Avisos de status recebidos.
    pub received: usize,
    pub applied: usize,
}

/// Avisos de entregue, lida e falha. Exige a assinatura `x-hub-signature-256`
/// (HMAC-SHA256 do corpo com o segredo do app).
#[utoipa::path(post, path = "/api/public/messages/whatsapp", tag = "public",
    responses((status = 200, body = StatusResult), (status = 401)))]
pub async fn whatsapp_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<StatusResult>> {
    let Some(secret) = state.config.whatsapp_app_secret.as_deref() else {
        return Err(ApiError::NotFound);
    };
    let got = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("sha256="))
        .and_then(|v| hex::decode(v).ok())
        .unwrap_or_default();
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| ApiError::Unauthorized)?;
    mac.update(&body);
    if mac.verify_slice(&got).is_err() {
        return Err(ApiError::Unauthorized);
    }
    // Mensagens recebidas vão para a caixa de entrada (MK-07).
    let incoming = super::inbox::parse_messages(&body);
    if !incoming.is_empty() {
        super::inbox::ingest(&state.pool, &incoming).await?;
    }
    let updates = parse_statuses(&body);
    let mut applied = 0;
    for u in &updates {
        let Some((tenant, id)) = repo::by_provider_id(&state.pool, &u.provider_id).await? else {
            continue;
        };
        let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
        let Some(cur) = repo::status_of(&mut tx, id).await? else {
            continue;
        };
        if !dom::status_advances(&cur, &u.status) {
            continue;
        }
        repo::apply_status(&mut tx, id, &u.status, u.error.as_deref()).await?;
        if u.status == "failed" {
            let m = repo::message(&mut tx, id).await?;
            if m.is_some_and(|m| m.channel == "whatsapp" && m.resent_at.is_none())
                && repo::sms_fallback(&mut tx).await?
            {
                repo::resend(&mut tx, id, "sms").await?;
            }
            crate::integrations::messaging::alert_failures(&mut tx, 1).await?;
        }
        tx.commit().await?;
        applied += 1;
    }
    Ok(Json(StatusResult {
        received: updates.len(),
        applied,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_status_no_formato_da_meta() {
        let body = br#"{"object":"whatsapp_business_account","entry":[{"changes":[{"value":{
            "statuses":[{"id":"wamid.A","status":"delivered"},
                        {"id":"wamid.B","status":"failed","errors":[{"code":131026,"title":"Message undeliverable"}]},
                        {"status":"read"}]}}]}]}"#;
        let s = parse_statuses(body);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].status, "delivered");
        assert_eq!(s[1].error.as_deref(), Some("Message undeliverable"));
        assert!(parse_statuses(b"x").is_empty());
    }

    #[test]
    fn previa_usa_exemplo() {
        let p = render(
            Kind::Reminder.default_template(),
            &sample(Kind::Reminder, "Salão Ipê"),
        );
        assert!(p.contains("Beatriz") && p.contains("Salão Ipê") && p.contains("/horario/"));
    }
}
