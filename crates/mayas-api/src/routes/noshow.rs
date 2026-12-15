//! Previsão de falta e sinal automático (AG-15).
//!
//! O risco é calculado na hora, a partir do histórico (nada é guardado sobre a
//! cliente além do que a agenda já tem). Quando passa do limite do salão:
//! - na reserva online, "pagar no salão" deixa de valer e o sinal é cobrado;
//! - na recepção, a agenda mostra o aviso e, se o salão quiser, já envia a
//!   cobrança do sinal pelo WhatsApp. Esse sinal não libera o horário sozinho
//!   se vencer: a equipe é avisada e decide.

use axum::extract::State;
use mayas_db::repo::agenda::{self as agenda_repo, AgendaItem};
use mayas_db::repo::booking::{self as booking_repo, Deposit};
use mayas_db::repo::noshow as repo;
use mayas_db::{DbError, TenantTx};
use mayas_domain::access::{Action, Module};
use mayas_domain::booking::{BookingSettings, Pay};
use mayas_domain::catalog::brl;
use mayas_domain::noshow::{self as dom, Band, History, Risk, Settings, Slot};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::Ctx;
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult, AppState};

// ---- Cálculo ----

/// Taxa de faltas do salão (base da previsão).
pub(crate) async fn salon_base(tx: &mut TenantTx) -> Result<i32, DbError> {
    let (n, total) = repo::salon_rate(tx).await?;
    Ok(dom::base_bp(n, total))
}

/// Histórico e risco de uma cliente para um horário.
pub(crate) async fn assess(
    tx: &mut TenantTx,
    client: Uuid,
    skip: Option<Uuid>,
    slot: &Slot,
) -> Result<(History, Risk), DbError> {
    let base = salon_base(tx).await?;
    let h = repo::histories(tx, &[client], skip)
        .await?
        .into_iter()
        .next()
        .map(|(_, h)| h)
        .unwrap_or_default();
    let r = dom::risk(&h, base, slot);
    Ok((h, r))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RiskMark {
    pub appointment_id: Uuid,
    pub bp: i32,
    /// medium ou high.
    pub band: String,
}

/// Marcas de risco (médio e alto) para os agendamentos em aberto da grade.
/// Só com a previsão ligada.
pub(crate) async fn marks(
    tx: &mut TenantTx,
    items: &[AgendaItem],
) -> Result<Vec<RiskMark>, DbError> {
    let s = repo::settings(tx).await?;
    if !s.enabled {
        return Ok(Vec::new());
    }
    let open: Vec<&AgendaItem> = items
        .iter()
        .filter(|i| matches!(i.status.as_str(), "unconfirmed" | "confirmed"))
        .filter(|i| i.client_id.is_some())
        .collect();
    let mut clients: Vec<Uuid> = open.iter().filter_map(|i| i.client_id).collect();
    clients.sort_unstable();
    clients.dedup();
    if clients.is_empty() {
        return Ok(Vec::new());
    }
    let base = salon_base(tx).await?;
    let hist: std::collections::HashMap<Uuid, History> = repo::histories(tx, &clients, None)
        .await?
        .into_iter()
        .collect();
    let mut out: Vec<RiskMark> = Vec::new();
    for i in open {
        if out.iter().any(|m| m.appointment_id == i.appointment_id) {
            continue;
        }
        let h = i
            .client_id
            .and_then(|c| hist.get(&c).copied())
            .unwrap_or_default();
        // Sem histórico, a grade não marca ninguém (é só a média do salão).
        if h.total() == 0 {
            continue;
        }
        let r = dom::risk(
            &h,
            base,
            &Slot {
                lead_hours: 0,
                online: i.origin == "online",
            },
        );
        let band = match r.band {
            Band::High => "high",
            Band::Medium => "medium",
            Band::Low => continue,
        };
        out.push(RiskMark {
            appointment_id: i.appointment_id,
            bp: r.bp,
            band: band.to_owned(),
        });
    }
    Ok(out)
}

// ---- Regras ----

#[derive(Debug, Serialize, ToSchema)]
pub struct NoShowView {
    #[schema(value_type = Object)]
    pub settings: Settings,
    /// Taxa de faltas do salão nos últimos 12 meses (bp).
    pub salon_bp: i32,
    /// Agendamentos que entraram na conta.
    pub salon_total: i64,
    /// Formas de cobrar o sinal disponíveis.
    pub pix_ready: bool,
    pub card_ready: bool,
}

async fn view(state: &AppState, tx: &mut TenantTx) -> ApiResult<NoShowView> {
    let settings = repo::settings(tx).await?;
    let (n, total) = repo::salon_rate(tx).await?;
    let _ = state;
    Ok(NoShowView {
        settings,
        salon_bp: if total > 0 {
            i32::try_from(n * 10_000 / total).unwrap_or(0)
        } else {
            0
        },
        salon_total: total,
        pix_ready: crate::routes::booking::pix_method(tx).await?.is_some(),
        card_ready: crate::routes::booking::card_method(tx).await?.is_some(),
    })
}

#[utoipa::path(get, path = "/api/agenda/noshow", tag = "agenda",
    responses((status = 200, body = NoShowView)))]
pub async fn get_settings(
    State(state): State<AppState>,
    mut ctx: Ctx,
) -> ApiResult<Json<NoShowView>> {
    ctx.require(Module::Agenda, Action::Access)?;
    Ok(Json(view(&state, &mut ctx.tx).await?))
}

#[utoipa::path(put, path = "/api/agenda/noshow", tag = "agenda", request_body = Object,
    responses((status = 200, body = NoShowView)))]
pub async fn put_settings(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(s): Json<Settings>,
) -> ApiResult<Json<NoShowView>> {
    ctx.require(Module::Settings, Action::Edit)?;
    dom::validate(&s).map_err(|(f, m)| ApiError::invalid(f, m))?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit(
        "agenda.noshow_updated",
        "tenant",
        None,
        Some(&before),
        Some(&s),
    )
    .await?;
    let v = view(&state, &mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

// ---- Risco do agendamento ----

#[derive(Debug, Serialize, ToSchema)]
pub struct HistoryView {
    pub attended: i64,
    pub no_show: i64,
    pub late_cancel: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AppointmentRisk {
    pub enabled: bool,
    pub bp: i32,
    /// low, medium ou high.
    pub band: String,
    pub reasons: Vec<String>,
    pub history: HistoryView,
    /// Pelas regras do salão, este horário pede sinal.
    pub requires_deposit: bool,
    /// Sinal sugerido (centavos), pelo total do agendamento.
    pub deposit_cents: i64,
    /// Último sinal do agendamento, se houver.
    pub deposit: Option<Deposit>,
    pub pix_ready: bool,
    pub card_ready: bool,
}

async fn start_and_total(
    tx: &mut TenantTx,
    appt: Uuid,
) -> Result<(Option<OffsetDateTime>, i64), DbError> {
    let r = sqlx::query!(
        r#"SELECT min(starts_at) AS starts, coalesce(sum(price_cents), 0)::bigint AS "total!"
           FROM appointment_items WHERE appointment_id = $1"#,
        appt
    )
    .fetch_one(tx.conn())
    .await?;
    Ok((r.starts, r.total))
}

fn band_str(b: Band) -> &'static str {
    match b {
        Band::Low => "low",
        Band::Medium => "medium",
        Band::High => "high",
    }
}

#[utoipa::path(get, path = "/api/agenda/appointments/{id}/risk", tag = "agenda",
    params(("id" = Uuid, Path)), responses((status = 200, body = AppointmentRisk), (status = 404)))]
pub async fn appointment_risk(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AppointmentRisk>> {
    ctx.require(Module::Agenda, Action::Access)?;
    let a = agenda_repo::appointment(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let client = a.client_id.ok_or(ApiError::NotFound)?;
    let s = repo::settings(&mut ctx.tx).await?;
    let (starts, total) = start_and_total(&mut ctx.tx, id).await?;
    let lead = starts.map_or(0, |st| (st - a.created_at).whole_hours());
    let (h, r) = assess(
        &mut ctx.tx,
        client,
        Some(id),
        &Slot {
            lead_hours: lead,
            online: a.origin == "online",
        },
    )
    .await?;
    let deposit = booking_repo::deposit_for(&mut ctx.tx, id).await?;
    Ok(Json(AppointmentRisk {
        enabled: s.enabled,
        bp: r.bp,
        band: band_str(r.band).to_owned(),
        requires_deposit: dom::requires_deposit(&s, &h, &r),
        deposit_cents: mayas_domain::booking::deposit_cents(total, s.deposit_bp),
        reasons: r.reasons,
        history: HistoryView {
            attended: h.attended,
            no_show: h.no_show,
            late_cancel: h.late_cancel,
        },
        deposit,
        pix_ready: crate::routes::booking::pix_method(&mut ctx.tx)
            .await?
            .is_some(),
        card_ready: crate::routes::booking::card_method(&mut ctx.tx)
            .await?
            .is_some(),
    }))
}

// ---- Pedir sinal ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct DepositInput {
    /// pix ou card.
    pub method: String,
}

/// Cria a cobrança do sinal de um agendamento já marcado e manda o link pelo
/// WhatsApp. Devolve o valor cobrado.
pub(crate) async fn request_deposit(
    state: &AppState,
    tx: &mut TenantTx,
    appt: Uuid,
    pay: Pay,
    reason: &str,
    by: Option<Uuid>,
) -> ApiResult<i64> {
    let a = agenda_repo::appointment(tx, appt)
        .await?
        .ok_or(ApiError::NotFound)?;
    let client = a
        .client_id
        .ok_or_else(|| ApiError::rule("Agendamento sem cliente: não há para quem cobrar."))?;
    if !matches!(a.status.as_str(), "unconfirmed" | "confirmed") {
        return Err(ApiError::rule(
            "Só dá para pedir sinal de agendamento ainda não atendido.",
        ));
    }
    if let Some(d) = booking_repo::deposit_for(tx, appt).await?
        && matches!(d.status.as_str(), "pending" | "paid")
    {
        return Err(ApiError::rule(if d.status == "paid" {
            "O sinal deste agendamento já foi pago."
        } else {
            "Já existe uma cobrança de sinal aberta para este agendamento."
        }));
    }
    let s = repo::settings(tx).await?;
    let (starts, total) = start_and_total(tx, appt).await?;
    let starts = starts.ok_or(ApiError::NotFound)?;
    let now = OffsetDateTime::now_utc();
    if starts <= now + Duration::hours(1) {
        return Err(ApiError::rule(
            "Falta menos de 1 hora para o horário: combine o sinal direto com a cliente.",
        ));
    }
    let due = mayas_domain::booking::deposit_cents(total, s.deposit_bp);
    if due <= 0 {
        return Err(ApiError::rule(
            "Agendamento sem valor: não há sinal a cobrar.",
        ));
    }
    // Prazo: 24 h ou até 2 h antes do horário, o que vier primeiro (mín. 30 min).
    let until = (now + Duration::hours(24)).min(starts - Duration::hours(2));
    let hold_min = i32::try_from((until - now).whole_minutes().max(30)).unwrap_or(30);
    let b = BookingSettings {
        hold_min,
        ..BookingSettings::default()
    };
    // Link da reserva (ver, pagar, cancelar).
    let token = crate::auth::new_token()?;
    agenda_repo::create_public_token(
        tx,
        &hex::encode(crate::auth::token_hash(&token)),
        "appointment",
        appt,
        starts + Duration::days(1),
    )
    .await?;
    let link = format!("https://{}/horario/{token}", state.config.public_domain);
    crate::routes::booking::create_deposit(state, tx, appt, client, pay, due, &b, &link).await?;
    let d = booking_repo::deposit_for(tx, appt)
        .await?
        .ok_or(ApiError::Internal)?;
    repo::mark_requested(tx, d.id, reason, by).await?;
    // Mensagem para a cliente.
    let (name, phone): (String, Option<String>) =
        sqlx::query_as("SELECT full_name, phone FROM clients WHERE id = $1")
            .bind(client)
            .fetch_one(tx.conn())
            .await
            .map_err(DbError::from)?;
    let tz = agenda_repo::timezone(tx).await?;
    let (day, min): (time::Date, i32) = sqlx::query_as(
        "SELECT ($1::timestamptz AT TIME ZONE $2)::date,
                (extract(epoch FROM ($1::timestamptz AT TIME ZONE $2)::time) / 60)::int",
    )
    .bind(starts)
    .bind(&tz)
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from)?;
    let salon = agenda_repo::salon_name(tx).await?;
    let first = name.split_whitespace().next().unwrap_or("");
    let when = format!(
        "{:02}/{:02} às {:02}:{:02}",
        day.day(),
        u8::from(day.month()),
        min / 60,
        min % 60
    );
    if let Some(phone) = phone.filter(|p| !p.is_empty()) {
        let body = format!(
            "Oi, {first}! Para garantir seu horário no {salon} em {when}, pedimos um sinal de {}, que é descontado no dia. Pague por aqui: {link}",
            brl(due)
        );
        agenda_repo::enqueue_message(
            tx,
            "whatsapp",
            &phone,
            Some(client),
            "deposit",
            &body,
            Some(("appointment", appt)),
        )
        .await?;
    }
    mayas_db::repo::audit::log(
        tx,
        by.map(Into::into),
        "appointment.deposit_requested",
        "appointment",
        Some(appt),
        crate::auth::NONE,
        Some(&serde_json::json!({"amount_cents": due, "method": d.method, "reason": reason})),
    )
    .await?;
    Ok(due)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DepositRequested {
    pub amount_cents: i64,
}

#[utoipa::path(post, path = "/api/agenda/appointments/{id}/deposit", tag = "agenda",
    params(("id" = Uuid, Path)), request_body = DepositInput,
    responses((status = 200, body = DepositRequested), (status = 409)))]
pub async fn post_deposit(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<DepositInput>,
) -> ApiResult<Json<DepositRequested>> {
    ctx.require(Module::Agenda, Action::Edit)?;
    let pay = match i.method.as_str() {
        "pix" => {
            if crate::routes::booking::pix_method(&mut ctx.tx)
                .await?
                .is_none()
            {
                return Err(ApiError::rule(
                    "Cadastre a chave Pix e ative a forma Pix no Financeiro para cobrar sinal.",
                ));
            }
            Pay::Pix
        }
        "card" => {
            if crate::routes::booking::card_method(&mut ctx.tx)
                .await?
                .is_none()
            {
                return Err(ApiError::rule(
                    "Ative uma forma de cartão de crédito no Financeiro para cobrar sinal.",
                ));
            }
            Pay::Card
        }
        _ => return Err(ApiError::invalid("method", "Escolha Pix ou cartão.")),
    };
    let by = Some(ctx.user.id.into_uuid());
    let amount_cents = request_deposit(&state, &mut ctx.tx, id, pay, "manual", by).await?;
    ctx.commit().await?;
    Ok(Json(DepositRequested { amount_cents }))
}

/// Ao marcar pela recepção: com o pedido automático ligado e risco acima do
/// limite, já cobra o sinal (Pix, ou cartão se não houver Pix). Falha aqui não
/// impede o agendamento.
pub(crate) async fn auto_request(
    state: &AppState,
    tx: &mut TenantTx,
    appt: Uuid,
    client: Uuid,
    by: Option<Uuid>,
) -> ApiResult<Option<i64>> {
    let s = repo::settings(tx).await?;
    if !s.enabled || !s.auto_request {
        return Ok(None);
    }
    let (starts, _) = start_and_total(tx, appt).await?;
    let lead = starts.map_or(0, |st| (st - OffsetDateTime::now_utc()).whole_hours());
    let (h, r) = assess(
        tx,
        client,
        Some(appt),
        &Slot {
            lead_hours: lead,
            online: false,
        },
    )
    .await?;
    if !dom::requires_deposit(&s, &h, &r) {
        return Ok(None);
    }
    let pay = if crate::routes::booking::pix_method(tx).await?.is_some() {
        Pay::Pix
    } else if crate::routes::booking::card_method(tx).await?.is_some() {
        Pay::Card
    } else {
        return Ok(None);
    };
    match request_deposit(state, tx, appt, pay, "risk", by).await {
        Ok(v) => Ok(Some(v)),
        Err(ApiError::Rule(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Na reserva online: sinal exigido pelo risco (bp), ou `None`.
pub(crate) async fn online_requirement(
    tx: &mut TenantTx,
    client: Uuid,
    lead_hours: i64,
) -> Result<Option<i32>, DbError> {
    let s = repo::settings(tx).await?;
    if !s.enabled {
        return Ok(None);
    }
    let (h, r) = assess(
        tx,
        client,
        None,
        &Slot {
            lead_hours,
            online: true,
        },
    )
    .await?;
    Ok(dom::requires_deposit(&s, &h, &r).then_some(s.deposit_bp))
}

/// Sinal pedido depois de marcar que venceu sem pagamento: avisa a equipe
/// (o horário continua na agenda).
pub(crate) async fn notify_expired(tx: &mut TenantTx, appt: Uuid) -> Result<(), DbError> {
    let name: Option<String> = sqlx::query_scalar(
        "SELECT c.full_name FROM appointments a JOIN clients c ON c.id = a.client_id WHERE a.id = $1",
    )
    .bind(appt)
    .fetch_optional(tx.conn())
    .await?;
    let name = name.unwrap_or_else(|| "cliente".to_owned());
    for u in mayas_db::repo::reviews::managers(tx).await? {
        mayas_db::repo::notifications::push(
            tx,
            u,
            "appointment.deposit_expired",
            &format!("Sinal não pago: {name}"),
            "O prazo do sinal venceu. O horário continua marcado: confirme com a cliente ou libere.",
            Some(&format!("/agenda?id={appt}")),
        )
        .await?;
    }
    mayas_db::repo::audit::log(
        tx,
        None,
        "appointment.deposit_expired",
        "appointment",
        Some(appt),
        crate::auth::NONE,
        None::<&serde_json::Value>,
    )
    .await?;
    Ok(())
}
