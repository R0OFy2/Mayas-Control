//! Agenda (AG-01 a AG-12): grade do dia/semana/mês, agendamentos com vários
//! serviços e profissionais, remarcação, encaixe, recorrência, bloqueios,
//! histórico, disponibilidade e lista de espera.

use std::collections::HashMap;

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda::{
    self as repo, AgendaItem, AgendaQuery, AgendaSettings, Appointment, Block, NewItem, WaitEntry,
};
use mayas_db::repo::{audit, catalog, professionals};
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::agenda::{self as dom, Clash, DayPeriod, Recurrence, Status};
use mayas_domain::catalog::{Effective, ProfessionalOverride};
use mayas_domain::schedule::Interval;
use mayas_domain::settings::NotificationEvent;
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

/// Profissional a que a pessoa está restrita ("somente os seus").
fn own_pro(ctx: &Ctx) -> Option<Uuid> {
    match ctx.scope(Module::Agenda) {
        Scope::All => None,
        Scope::Own => Some(
            ctx.professional_id
                .map_or_else(Uuid::nil, |p| p.into_uuid()),
        ),
    }
}

fn check_own(ctx: &Ctx, professional: Uuid) -> ApiResult<()> {
    match own_pro(ctx) {
        Some(p) if p != professional => Err(ApiError::Forbidden),
        _ => Ok(()),
    }
}

/// Encaixe exige a ação especial da Agenda.
fn check_special(ctx: &Ctx, fit_in: bool) -> ApiResult<()> {
    if fit_in && !ctx.can(Module::Agenda, Action::Special) {
        return Err(ApiError::rule(
            "Seu perfil não permite encaixe. Peça para a recepção ou gerência.",
        ));
    }
    Ok(())
}

/// Mexer em dia que já passou também exige a ação especial.
fn check_past(ctx: &Ctx, day: Date, today: Date) -> ApiResult<()> {
    if day < today && !ctx.can(Module::Agenda, Action::Special) {
        return Err(ApiError::rule(
            "Seu perfil não permite agendar ou alterar dias que já passaram.",
        ));
    }
    Ok(())
}

fn weekday(d: Date) -> usize {
    usize::from(d.weekday().number_days_from_sunday())
}

/// Expediente, bloqueios e ocupação de uma profissional num dia.
struct DayCtx {
    shifts: Vec<Interval>,
    blocks: Vec<Interval>,
    busy: Vec<Interval>,
}

async fn day_ctx(
    tx: &mut TenantTx,
    tz: &str,
    professional: Uuid,
    day: Date,
    except_appt: Option<Uuid>,
    except_item: Option<Uuid>,
) -> ApiResult<DayCtx> {
    let pro = professionals::get(tx, professional.into())
        .await?
        .filter(|p| p.active)
        .ok_or_else(|| ApiError::invalid("professional_id", "Profissional não encontrada."))?;
    let shifts = pro.schedule.shifts(weekday(day));
    let blocks = repo::blocks(tx, tz, day, day, Some(professional))
        .await?
        .into_iter()
        .map(|b| Interval::new(i64::from(b.start_min), i64::from(b.end_min)))
        .collect();
    let busy = repo::busy(tx, tz, professional, day, except_appt, except_item)
        .await?
        .into_iter()
        .flat_map(|(s, d, po, p)| dom::busy_parts(s, d, po, p))
        .collect();
    Ok(DayCtx {
        shifts,
        blocks,
        busy,
    })
}

// ---- Recursos físicos (AG-13) ----

/// Ocupação dos recursos num dia, para checar conflito de sala, maca etc.
struct ResDay {
    /// recurso -> (nome, quantidade); só os ativos.
    res: HashMap<Uuid, (String, i64)>,
    used: HashMap<Uuid, Vec<Interval>>,
}

impl ResDay {
    async fn load(
        tx: &mut TenantTx,
        tz: &str,
        day: Date,
        except_appt: Option<Uuid>,
        except_item: Option<Uuid>,
    ) -> ApiResult<Self> {
        let res = catalog::resources(tx)
            .await?
            .into_iter()
            .filter(|r| r.active)
            .map(|r| (r.id, (r.name, i64::from(r.quantity))))
            .collect();
        let mut used: HashMap<Uuid, Vec<Interval>> = HashMap::new();
        for (r, s, d) in repo::resource_usage(tx, tz, day, except_appt, except_item).await? {
            used.entry(r).or_default().push(Interval::new(s, s + d));
        }
        Ok(Self { res, used })
    }

    /// Nome do primeiro recurso já tomado nesse intervalo, se houver.
    fn full(&self, wanted: &[Uuid], iv: Interval) -> Option<&str> {
        wanted.iter().find_map(|r| {
            let (name, qty) = self.res.get(r)?;
            let used = self.used.get(r).map_or(&[][..], Vec::as_slice);
            dom::resource_full(*qty, used, iv).then_some(name.as_str())
        })
    }

    fn take(&mut self, wanted: &[Uuid], iv: Interval) {
        for r in wanted {
            self.used.entry(*r).or_default().push(iv);
        }
    }
}

fn resource_error(name: &str, day: Date, start: i32) -> ApiError {
    ApiError::Clash(
        format!(
            "{name} já está em uso nesse horário ({:02}/{:02} às {:02}:{:02}). Escolha outro horário ou marque como encaixe.",
            day.day(),
            day.month() as u8,
            start / 60,
            start % 60
        )
        .into(),
    )
}

#[utoipa::path(get, path = "/api/agenda/resources", tag = "agenda", params(AgendaQuery),
    responses((status = 200, body = [repo::ResourceBooking])))]
pub async fn resource_view(
    mut ctx: Ctx,
    Query(q): Query<AgendaQuery>,
) -> ApiResult<Json<Vec<repo::ResourceBooking>>> {
    ctx.require(Module::Agenda, Action::Access)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let from = match q.from {
        Some(d) => d,
        None => repo::local_now(&mut ctx.tx, &tz).await?.0,
    };
    let to = q.to.unwrap_or(from);
    if (to - from).whole_days() > 42 || to < from {
        return Err(ApiError::invalid("to", "Período de até 6 semanas."));
    }
    Ok(Json(
        repo::resource_bookings(&mut ctx.tx, &tz, from, to).await?,
    ))
}

fn clash_error(c: Clash, who: &str, day: Date, start: i32) -> ApiError {
    ApiError::Clash(
        format!(
            "{} ({who}, {:02}/{:02} às {:02}:{:02}). Marque como encaixe para agendar mesmo assim.",
            c.message().trim_end_matches('.'),
            day.day(),
            day.month() as u8,
            start / 60,
            start % 60
        )
        .into(),
    )
}

// ---- Configurações ----

#[utoipa::path(get, path = "/api/agenda/settings", tag = "agenda", responses((status = 200, body = AgendaSettings)))]
pub async fn get_settings(mut ctx: Ctx) -> ApiResult<Json<AgendaSettings>> {
    ctx.require(Module::Agenda, Action::Access)?;
    Ok(Json(repo::settings(&mut ctx.tx).await?))
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[utoipa::path(put, path = "/api/agenda/settings", tag = "agenda", request_body = AgendaSettings,
    responses((status = 200, body = AgendaSettings)))]
pub async fn put_settings(
    mut ctx: Ctx,
    Json(s): Json<AgendaSettings>,
) -> ApiResult<Json<AgendaSettings>> {
    ctx.require(Module::Settings, Action::Edit)?;
    if ![5, 10, 15, 20, 30, 60].contains(&s.slot_min) {
        return Err(ApiError::invalid(
            "slot_min",
            "Intervalo da grade: 5, 10, 15, 20, 30 ou 60 minutos.",
        ));
    }
    if !(0..1440).contains(&s.day_start_min)
        || s.day_end_min <= s.day_start_min
        || s.day_end_min > 1440
    {
        return Err(ApiError::invalid(
            "day_end_min",
            "Horário de abertura e fechamento inválido.",
        ));
    }
    for (k, v) in &s.status_colors {
        if Status::parse(k).is_none() || !v.as_str().is_some_and(is_hex) {
            return Err(ApiError::invalid(
                "status_colors",
                "Cor inválida (use #RRGGBB).",
            ));
        }
    }
    if !(0..=10_080).contains(&s.online_min_notice_min)
        || !(1..=365).contains(&s.online_max_days)
        || !(0..=168).contains(&s.online_cancel_hours)
    {
        return Err(ApiError::invalid(
            "online_min_notice_min",
            "Regras do agendamento online inválidas.",
        ));
    }
    let before = repo::settings(&mut ctx.tx).await?;
    repo::save_settings(&mut ctx.tx, &s).await?;
    ctx.audit(
        "agenda.settings_updated",
        "tenant",
        None,
        Some(&before),
        Some(&s),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

// ---- Grade ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ProDay {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub day: Date,
    #[schema(value_type = Vec<Object>)]
    pub shifts: Vec<Interval>,
    pub occupancy_bp: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AgendaPro {
    pub id: Uuid,
    pub display_name: String,
    pub color: String,
    pub agenda_group: Option<String>,
    pub days: Vec<ProDay>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AgendaView {
    pub items: Vec<AgendaItem>,
    pub blocks: Vec<Block>,
    pub professionals: Vec<AgendaPro>,
    pub settings: AgendaSettings,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
    pub now_min: i32,
    /// Previsão de falta (AG-15): agendamentos em aberto com risco médio ou alto.
    pub risk: Vec<crate::routes::noshow::RiskMark>,
}

/// Grade da agenda entre duas datas (dia, semana ou mês), já no fuso do salão.
#[utoipa::path(get, path = "/api/agenda", tag = "agenda", params(AgendaQuery),
    responses((status = 200, body = AgendaView)))]
pub async fn view(mut ctx: Ctx, Query(q): Query<AgendaQuery>) -> ApiResult<Json<AgendaView>> {
    ctx.require(Module::Agenda, Action::Access)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let (today, now_min) = repo::local_now(&mut ctx.tx, &tz).await?;
    let from = q.from.unwrap_or(today);
    let to = q.to.unwrap_or(from);
    if to < from || (to - from).whole_days() > 42 {
        return Err(ApiError::invalid("to", "Período de até 6 semanas."));
    }
    let only = own_pro(&ctx).or(q.professional_id);
    if let (Some(own), Some(asked)) = (own_pro(&ctx), q.professional_id)
        && own != asked
    {
        return Err(ApiError::Forbidden);
    }
    let items = repo::items(
        &mut ctx.tx,
        &tz,
        from,
        to,
        only,
        q.status.as_deref(),
        q.client_id,
        None,
    )
    .await?;
    let blocks = repo::blocks(&mut ctx.tx, &tz, from, to, only).await?;
    let scope = ctx.unit_scope().await?;
    let pros: Vec<_> = professionals::list(&mut ctx.tx)
        .await?
        .into_iter()
        .filter(|p| scope.is_none_or(|u| p.unit_id.into_uuid() == u))
        .collect();
    let (items, blocks) = if scope.is_some() {
        let ids: std::collections::HashSet<Uuid> = pros.iter().map(|p| p.id.into_uuid()).collect();
        (
            items
                .into_iter()
                .filter(|i| ids.contains(&i.professional_id))
                .collect(),
            blocks
                .into_iter()
                .filter(|b| b.professional_id.is_none_or(|x| ids.contains(&x)))
                .collect(),
        )
    } else {
        (items, blocks)
    };
    let mut out = Vec::new();
    for p in pros
        .into_iter()
        .filter(|p| p.active && p.takes_appointments)
    {
        let pid = p.id.into_uuid();
        if only.is_some_and(|o| o != pid) {
            continue;
        }
        let mut days = Vec::new();
        let mut d = from;
        while d <= to {
            let shifts = p.schedule.shifts(weekday(d));
            let busy: Vec<Interval> = items
                .iter()
                .filter(|i| {
                    i.professional_id == pid
                        && i.day == d
                        && Status::parse(&i.status).is_some_and(Status::occupies)
                })
                .map(|i| {
                    Interval::new(
                        i64::from(i.start_min),
                        i64::from(i.start_min + i.duration_min),
                    )
                })
                .collect();
            days.push(ProDay {
                day: d,
                occupancy_bp: dom::occupancy_bp(&shifts, &busy),
                shifts,
            });
            d = d.next_day().unwrap_or(d);
            if d == to && d == from {
                break;
            }
        }
        out.push(AgendaPro {
            id: pid,
            display_name: p.display_name,
            color: p.color,
            agenda_group: p.agenda_group,
            days,
        });
    }
    let settings = repo::settings(&mut ctx.tx).await?;
    let risk = crate::routes::noshow::marks(&mut ctx.tx, &items).await?;
    Ok(Json(AgendaView {
        risk,
        items,
        blocks,
        professionals: out,
        settings,
        today,
        now_min,
    }))
}

/// Avisa as profissionais do agendamento (web e celular), menos quem mexeu.
async fn notify_pros(ctx: &mut Ctx, tz: &str, id: Uuid, event: NotificationEvent) -> ApiResult<()> {
    let d = detail(ctx, tz, id).await?;
    let Some(first) = d.items.iter().min_by_key(|i| (i.day, i.start_min)) else {
        return Ok(());
    };
    let client = first
        .client_name
        .clone()
        .unwrap_or_else(|| "Cliente".into());
    crate::routes::mobile::notify_appointment(
        &mut ctx.tx,
        &crate::routes::mobile::ApptInfo {
            id,
            client: &client,
            service: &first.service_name,
            day: first.day,
            start_min: first.start_min,
        },
        ctx.user.id.into_uuid(),
        event,
    )
    .await
}

// ---- Agendamentos ----

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ItemInput {
    pub id: Option<Uuid>,
    pub service_id: Uuid,
    pub professional_id: Uuid,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub start_min: i32,
    /// Ausente = duração do serviço (ou da personalização da profissional).
    pub duration_min: Option<i32>,
    /// Ausente = preço do serviço (ou da profissional).
    pub price_cents: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AppointmentInput {
    pub id: Option<Uuid>,
    pub client_id: Option<Uuid>,
    #[serde(default)]
    pub notes: String,
    /// `unconfirmed` (padrão) ou `confirmed`.
    pub status: Option<String>,
    pub origin: Option<String>,
    pub items: Vec<ItemInput>,
    /// Encaixe: aceita horário ocupado, bloqueado ou fora do expediente.
    #[serde(default)]
    pub fit_in: bool,
    #[schema(value_type = Option<Object>)]
    pub recurrence: Option<Recurrence>,
    pub version: Option<i64>,
}

/// Monta os itens com os valores do catálogo e confere conflitos.
/// `except` = agendamento sendo editado (seus itens não contam como ocupação).
async fn build_items(
    ctx: &mut Ctx,
    tz: &str,
    items: &[ItemInput],
    day_shift: i64,
    fit_in: bool,
    except: Option<Uuid>,
) -> ApiResult<Result<Vec<NewItem>, ApiError>> {
    if items.is_empty() || items.len() > 12 {
        return Err(ApiError::invalid("items", "Escolha de 1 a 12 serviços."));
    }
    check_special(ctx, fit_in)?;
    let today = repo::local_now(&mut ctx.tx, tz).await?.0;
    let mut out: Vec<NewItem> = Vec::new();
    for it in items {
        check_own(ctx, it.professional_id)?;
        let svc = catalog::service(&mut ctx.tx, it.service_id)
            .await?
            .filter(|s| s.active)
            .ok_or_else(|| ApiError::invalid("service_id", "Serviço não encontrado ou inativo."))?;
        let pros = catalog::service_pros(&mut ctx.tx, it.service_id).await?;
        let custom = pros
            .iter()
            .find(|p| p.professional_id == it.professional_id);
        if custom.is_some_and(|p| !p.enabled) {
            return Err(ApiError::invalid(
                "professional_id",
                format!("Essa profissional não faz {}.", svc.name),
            ));
        }
        let eff = Effective {
            price_cents: svc.price_cents,
            duration_min: svc.duration_min,
            additional_cost_cents: svc.additional_cost_cents,
            bookable_online: svc.bookable_online,
        }
        .with(
            custom
                .map(|p| ProfessionalOverride {
                    price_cents: p.price_cents,
                    duration_min: p.duration_min,
                    additional_cost_cents: p.additional_cost_cents,
                    bookable_online: p.bookable_online,
                })
                .as_ref(),
        );
        let duration = it.duration_min.unwrap_or(eff.duration_min);
        if !(5..=720).contains(&duration) || duration % 5 != 0 {
            return Err(ApiError::invalid(
                "duration_min",
                "Duração em múltiplos de 5 minutos.",
            ));
        }
        if !(0..1440).contains(&it.start_min) || it.start_min + duration > 1440 {
            return Err(ApiError::invalid("start_min", "Horário inválido."));
        }
        let price = it.price_cents.unwrap_or(eff.price_cents);
        if price < 0 {
            return Err(ApiError::invalid("price_cents", "Preço inválido."));
        }
        let day = it
            .date
            .checked_add(Duration::days(day_shift))
            .ok_or_else(|| ApiError::invalid("date", "Data inválida."))?;
        check_past(ctx, day, today)?;
        // A pausa só vale se couber na duração escolhida.
        let (po, p) = if svc.processing_offset_min + svc.processing_min <= duration {
            (svc.processing_offset_min, svc.processing_min)
        } else {
            (0, 0)
        };
        out.push(NewItem {
            id: if day_shift == 0 {
                it.id.unwrap_or_else(Uuid::now_v7)
            } else {
                Uuid::now_v7()
            },
            service_id: it.service_id,
            professional_id: it.professional_id,
            day,
            start_min: it.start_min,
            duration_min: duration,
            processing_offset_min: po,
            processing_min: p,
            price_cents: price,
            fit_in,
        });
    }
    // Conflitos: cada item contra o dia da profissional e contra os itens
    // anteriores do mesmo atendimento.
    for (i, it) in out.iter().enumerate() {
        let mut dc = day_ctx(&mut ctx.tx, tz, it.professional_id, it.day, except, None).await?;
        for prev in out
            .iter()
            .take(i)
            .filter(|p| p.professional_id == it.professional_id && p.day == it.day)
        {
            dc.busy.extend(dom::busy_parts(
                i64::from(prev.start_min),
                i64::from(prev.duration_min),
                i64::from(prev.processing_offset_min),
                i64::from(prev.processing_min),
            ));
        }
        let parts = dom::busy_parts(
            i64::from(it.start_min),
            i64::from(it.duration_min),
            i64::from(it.processing_offset_min),
            i64::from(it.processing_min),
        );
        if let Some(c) = dom::clash(&parts, &dc.shifts, &dc.blocks, &dc.busy)
            && !fit_in
        {
            let name = professionals::get(&mut ctx.tx, it.professional_id.into())
                .await?
                .map_or_else(String::new, |p| p.display_name);
            return Ok(Err(clash_error(c, &name, it.day, it.start_min)));
        }
    }
    // Recursos físicos (AG-13): sala, maca, lavatório não podem estourar a quantidade.
    if !fit_in {
        let mut days: HashMap<Date, ResDay> = HashMap::new();
        for it in &out {
            let wanted = catalog::service_resources(&mut ctx.tx, it.service_id).await?;
            if wanted.is_empty() {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(e) = days.entry(it.day) {
                e.insert(ResDay::load(&mut ctx.tx, tz, it.day, except, None).await?);
            }
            let Some(rd) = days.get_mut(&it.day) else {
                continue;
            };
            let iv = Interval::new(
                i64::from(it.start_min),
                i64::from(it.start_min + it.duration_min),
            );
            if let Some(name) = rd.full(&wanted, iv) {
                return Ok(Err(resource_error(name, it.day, it.start_min)));
            }
            rd.take(&wanted, iv);
        }
    }
    Ok(Ok(out))
}

fn parse_status_for_create(s: Option<&str>) -> ApiResult<&'static str> {
    match s.unwrap_or("unconfirmed") {
        "unconfirmed" => Ok("unconfirmed"),
        "confirmed" => Ok("confirmed"),
        _ => Err(ApiError::invalid(
            "status",
            "Novo agendamento começa como não confirmado ou confirmado.",
        )),
    }
}

fn parse_origin(s: Option<&str>) -> ApiResult<&'static str> {
    match s.unwrap_or("reception") {
        "reception" => Ok("reception"),
        "whatsapp" => Ok("whatsapp"),
        "phone" => Ok("phone"),
        _ => Err(ApiError::invalid("origin", "Origem inválida.")),
    }
}

async fn check_client(ctx: &mut Ctx, client: Option<Uuid>) -> ApiResult<()> {
    if let Some(c) = client {
        let cl = mayas_db::repo::clients::get(&mut ctx.tx, c)
            .await?
            .ok_or_else(|| ApiError::invalid("client_id", "Cliente não encontrado."))?;
        if cl.anonymized_at.is_some() {
            return Err(ApiError::invalid("client_id", "Cliente anonimizado."));
        }
    }
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HistoryEntry {
    pub action: String,
    pub actor_name: Option<String>,
    #[schema(value_type = Object)]
    pub before: Option<serde_json::Value>,
    #[schema(value_type = Object)]
    pub after: Option<serde_json::Value>,
    pub at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AppointmentDetail {
    #[serde(flatten)]
    pub appointment: Appointment,
    pub items: Vec<AgendaItem>,
    pub total_cents: i64,
    pub history: Vec<HistoryEntry>,
    pub messages: Vec<repo::OutboundMessage>,
}

async fn detail(ctx: &mut Ctx, tz: &str, id: Uuid) -> ApiResult<AppointmentDetail> {
    let appointment = repo::appointment(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = repo::local_now(&mut ctx.tx, tz).await?.0;
    let items = repo::items(&mut ctx.tx, tz, today, today, None, None, None, Some(id)).await?;
    if let Some(own) = own_pro(ctx)
        && !items.iter().any(|i| i.professional_id == own)
    {
        return Err(ApiError::NotFound);
    }
    let entries = audit::search(
        &mut ctx.tx,
        &audit::AuditFilter {
            entity_type: Some("appointment".into()),
            entity_id: Some(id),
            ..audit::AuditFilter::default()
        },
    )
    .await?;
    let history = entries
        .into_iter()
        .rev()
        .map(|e| HistoryEntry {
            action: e.action,
            actor_name: e.actor_name,
            before: e.before,
            after: e.after,
            at: e
                .occurred_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
        })
        .collect();
    let messages = repo::messages_for(&mut ctx.tx, "appointment", id).await?;
    Ok(AppointmentDetail {
        total_cents: items.iter().map(|i| i.price_cents).sum(),
        appointment,
        items,
        history,
        messages,
    })
}

/// Resumo gravado na auditoria (AG-09): o que mudou de horário, profissional e serviço.
fn snapshot(items: &[AgendaItem], status: &str) -> serde_json::Value {
    serde_json::json!({
        "status": status,
        "items": items.iter().map(|i| serde_json::json!({
            "service": i.service_name, "professional_id": i.professional_id,
            "day": i.day.to_string(), "start_min": i.start_min, "duration_min": i.duration_min,
            "price_cents": i.price_cents
        })).collect::<Vec<_>>()
    })
}

async fn snapshot_of(ctx: &mut Ctx, tz: &str, id: Uuid) -> ApiResult<serde_json::Value> {
    let a = repo::appointment(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = repo::local_now(&mut ctx.tx, tz).await?.0;
    let items = repo::items(&mut ctx.tx, tz, today, today, None, None, None, Some(id)).await?;
    Ok(snapshot(&items, &a.status))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Created {
    /// Agendamentos criados (mais de um com recorrência).
    pub ids: Vec<Uuid>,
    pub appointment: AppointmentDetail,
    /// Sinal cobrado automaticamente pelo risco de falta (centavos).
    pub deposit_requested_cents: Option<i64>,
}

#[utoipa::path(post, path = "/api/agenda/appointments", tag = "agenda", request_body = AppointmentInput,
    responses((status = 201, body = Created), (status = 409, description = "Horário ocupado (error = clash)")))]
pub async fn create(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    mut ctx: Ctx,
    Json(i): Json<AppointmentInput>,
) -> ApiResult<(StatusCode, Json<Created>)> {
    ctx.require(Module::Agenda, Action::Create)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let status = parse_status_for_create(i.status.as_deref())?;
    let origin = parse_origin(i.origin.as_deref())?;
    check_client(&mut ctx, i.client_id).await?;
    let first = i
        .items
        .iter()
        .map(|x| x.date)
        .min()
        .ok_or_else(|| ApiError::invalid("items", "Escolha um serviço."))?;
    let dates = match &i.recurrence {
        Some(r) => {
            r.validate()
                .map_err(|e| ApiError::invalid("recurrence", e.to_string()))?;
            r.dates(first)
        }
        None => vec![first],
    };
    let recurrence_id = i.recurrence.map(|_| Uuid::now_v7());
    let unit = match i.items.first() {
        Some(it) => mayas_db::repo::units::of_professional(&mut ctx.tx, it.professional_id).await?,
        None => ctx.unit().await?,
    };
    let by = Some(ctx.user.id.into_uuid());
    let mut ids = Vec::new();
    for (n, d) in dates.iter().enumerate() {
        let shift = (*d - first).whole_days();
        let items = match build_items(&mut ctx, &tz, &i.items, shift, i.fit_in, None).await? {
            Ok(x) => x,
            Err(e) => return Err(e),
        };
        let id = if n == 0 {
            i.id.unwrap_or_else(Uuid::now_v7)
        } else {
            Uuid::now_v7()
        };
        repo::create_appointment(
            &mut ctx.tx,
            id,
            unit,
            i.client_id,
            status,
            origin,
            i.notes.trim(),
            recurrence_id,
            by,
        )
        .await?;
        for (k, it) in items.iter().enumerate() {
            repo::insert_item(&mut ctx.tx, &tz, id, it, i32::try_from(k).unwrap_or(0)).await?;
        }
        let snap = snapshot_of(&mut ctx, &tz, id).await?;
        ctx.audit(
            "appointment.created",
            "appointment",
            Some(id),
            NONE,
            Some(&snap),
        )
        .await?;
        ids.push(id);
        notify_pros(&mut ctx, &tz, id, NotificationEvent::AppointmentCreated).await?;
    }
    mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "first_appointment").await?;
    // Previsão de falta: cobra o sinal sozinho se o salão pediu (AG-15).
    let deposit_requested_cents = match i.client_id {
        Some(c) if recurrence_id.is_none() => {
            crate::routes::noshow::auto_request(&state, &mut ctx.tx, ids[0], c, by).await?
        }
        _ => None,
    };
    let appointment = detail(&mut ctx, &tz, ids[0]).await?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Created {
            ids,
            appointment,
            deposit_requested_cents,
        }),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewInput {
    pub items: Vec<ItemInput>,
    #[schema(value_type = Object)]
    pub recurrence: Recurrence,
    /// Agendamento sendo editado (os itens dele não contam como ocupação).
    pub except: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Occurrence {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    /// Problema no horário (vazio = livre).
    pub clash: Option<String>,
}

/// Prévia das ocorrências de uma recorrência, com os conflitos (AG-05).
#[utoipa::path(post, path = "/api/agenda/recurrence/preview", tag = "agenda", request_body = PreviewInput,
    responses((status = 200, body = [Occurrence])))]
pub async fn preview(
    mut ctx: Ctx,
    Json(i): Json<PreviewInput>,
) -> ApiResult<Json<Vec<Occurrence>>> {
    ctx.require(Module::Agenda, Action::Access)?;
    i.recurrence
        .validate()
        .map_err(|e| ApiError::invalid("recurrence", e.to_string()))?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let first = i
        .items
        .iter()
        .map(|x| x.date)
        .min()
        .ok_or_else(|| ApiError::invalid("items", "Escolha um serviço."))?;
    let mut out = Vec::new();
    for d in i.recurrence.dates(first) {
        let shift = (d - first).whole_days();
        let clash = match build_items(&mut ctx, &tz, &i.items, shift, false, i.except).await? {
            Ok(_) => None,
            Err(ApiError::Clash(m)) => Some(m.into_owned()),
            Err(e) => return Err(e),
        };
        out.push(Occurrence { date: d, clash });
    }
    Ok(Json(out))
}

#[utoipa::path(get, path = "/api/agenda/appointments/{id}", tag = "agenda",
    responses((status = 200, body = AppointmentDetail), (status = 404)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<AppointmentDetail>> {
    ctx.require(Module::Agenda, Action::Access)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    Ok(Json(detail(&mut ctx, &tz, id).await?))
}

/// Edita cliente, observações e serviços (substitui os itens).
#[utoipa::path(put, path = "/api/agenda/appointments/{id}", tag = "agenda", request_body = AppointmentInput,
    responses((status = 200, body = AppointmentDetail), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<AppointmentInput>,
) -> ApiResult<Json<AppointmentDetail>> {
    ctx.require(Module::Agenda, Action::Edit)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let before = detail(&mut ctx, &tz, id).await?;
    let st = Status::parse(&before.appointment.status).unwrap_or(Status::Billed);
    if !st.editable() {
        return Err(ApiError::rule(
            "Agendamento faturado, cancelado ou com falta não pode ser alterado.",
        ));
    }
    check_client(&mut ctx, i.client_id).await?;
    let items = match build_items(&mut ctx, &tz, &i.items, 0, i.fit_in, Some(id)).await? {
        Ok(x) => x,
        Err(e) => return Err(e),
    };
    repo::update_appointment(
        &mut ctx.tx,
        id,
        i.client_id,
        i.notes.trim(),
        i.version.unwrap_or(before.appointment.version),
    )
    .await?;
    repo::delete_items(&mut ctx.tx, id).await?;
    for (k, it) in items.iter().enumerate() {
        repo::insert_item(&mut ctx.tx, &tz, id, it, i32::try_from(k).unwrap_or(0)).await?;
    }
    let after_snap = snapshot_of(&mut ctx, &tz, id).await?;
    let before_snap = snapshot(&before.items, &before.appointment.status);
    ctx.audit(
        "appointment.updated",
        "appointment",
        Some(id),
        Some(&before_snap),
        Some(&after_snap),
    )
    .await?;
    // Horário liberado pode servir para a lista de espera.
    for it in &before.items {
        offer_freed(&mut ctx, &tz, it.professional_id, it.day).await?;
    }
    let d = detail(&mut ctx, &tz, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveInput {
    pub professional_id: Uuid,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub start_min: i32,
    /// Para redimensionar; ausente mantém a duração.
    pub duration_min: Option<i32>,
    #[serde(default)]
    pub fit_in: bool,
}

/// Remarca um serviço arrastando na grade (AG-04). O front guarda a posição
/// anterior para desfazer com outra chamada.
#[utoipa::path(post, path = "/api/agenda/items/{id}/move", tag = "agenda", request_body = MoveInput,
    responses((status = 200, body = AgendaItem), (status = 409)))]
pub async fn move_item(
    mut ctx: Ctx,
    Path(item): Path<Uuid>,
    Json(i): Json<MoveInput>,
) -> ApiResult<Json<AgendaItem>> {
    ctx.require(Module::Agenda, Action::Edit)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let appt = repo::item_appointment(&mut ctx.tx, item)
        .await?
        .ok_or(ApiError::NotFound)?;
    let before = detail(&mut ctx, &tz, appt).await?;
    let cur = before
        .items
        .iter()
        .find(|x| x.id == item)
        .ok_or(ApiError::NotFound)?
        .clone();
    check_own(&ctx, cur.professional_id)?;
    check_own(&ctx, i.professional_id)?;
    if !Status::parse(&before.appointment.status).is_some_and(Status::editable) {
        return Err(ApiError::rule(
            "Agendamento faturado, cancelado ou com falta não pode ser remarcado.",
        ));
    }
    check_special(&ctx, i.fit_in)?;
    let today = repo::local_now(&mut ctx.tx, &tz).await?.0;
    check_past(&ctx, cur.day, today)?;
    check_past(&ctx, i.date, today)?;
    let duration = i.duration_min.unwrap_or(cur.duration_min);
    if !(5..=720).contains(&duration)
        || duration % 5 != 0
        || !(0..1440).contains(&i.start_min)
        || i.start_min + duration > 1440
    {
        return Err(ApiError::invalid("start_min", "Horário inválido."));
    }
    if i.professional_id != cur.professional_id {
        let pros = catalog::service_pros(&mut ctx.tx, cur.service_id).await?;
        if pros
            .iter()
            .any(|p| p.professional_id == i.professional_id && !p.enabled)
        {
            return Err(ApiError::invalid(
                "professional_id",
                format!("Essa profissional não faz {}.", cur.service_name),
            ));
        }
    }
    let dc = day_ctx(
        &mut ctx.tx,
        &tz,
        i.professional_id,
        i.date,
        None,
        Some(item),
    )
    .await?;
    let (po, p) = if cur.processing_offset_min + cur.processing_min <= duration {
        (cur.processing_offset_min, cur.processing_min)
    } else {
        (0, 0)
    };
    let parts = dom::busy_parts(
        i64::from(i.start_min),
        i64::from(duration),
        i64::from(po),
        i64::from(p),
    );
    if let Some(c) = dom::clash(&parts, &dc.shifts, &dc.blocks, &dc.busy)
        && !i.fit_in
    {
        let name = professionals::get(&mut ctx.tx, i.professional_id.into())
            .await?
            .map_or_else(String::new, |p| p.display_name);
        return Err(clash_error(c, &name, i.date, i.start_min));
    }
    if !i.fit_in {
        let wanted = catalog::service_resources(&mut ctx.tx, cur.service_id).await?;
        if !wanted.is_empty() {
            let rd = ResDay::load(&mut ctx.tx, &tz, i.date, None, Some(item)).await?;
            let iv = Interval::new(i64::from(i.start_min), i64::from(i.start_min + duration));
            if let Some(name) = rd.full(&wanted, iv) {
                return Err(resource_error(name, i.date, i.start_min));
            }
        }
    }
    repo::move_item(
        &mut ctx.tx,
        &tz,
        item,
        i.professional_id,
        i.date,
        i.start_min,
        duration,
        i.fit_in,
    )
    .await?;
    repo::touch(&mut ctx.tx, appt).await?;
    let after = snapshot_of(&mut ctx, &tz, appt).await?;
    ctx.audit(
        "appointment.moved",
        "appointment",
        Some(appt),
        Some(&snapshot(&before.items, &before.appointment.status)),
        Some(&after),
    )
    .await?;
    offer_freed(&mut ctx, &tz, cur.professional_id, cur.day).await?;
    let moved = repo::items(&mut ctx.tx, &tz, today, today, None, None, None, Some(appt))
        .await?
        .into_iter()
        .find(|x| x.id == item)
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(moved))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StatusInput {
    pub status: String,
    pub reason: Option<String>,
    /// Aplica a todas as ocorrências seguintes da recorrência.
    #[serde(default)]
    pub series: bool,
}

#[utoipa::path(post, path = "/api/agenda/appointments/{id}/status", tag = "agenda", request_body = StatusInput,
    responses((status = 200, body = AppointmentDetail), (status = 409)))]
pub async fn set_status(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<StatusInput>,
) -> ApiResult<Json<AppointmentDetail>> {
    ctx.require(Module::Agenda, Action::Edit)?;
    let to =
        Status::parse(&i.status).ok_or_else(|| ApiError::invalid("status", "Status inválido."))?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let first = detail(&mut ctx, &tz, id).await?;
    let mut targets = vec![id];
    if i.series
        && let Some(r) = first.appointment.recurrence_id
    {
        let day = first.items.iter().map(|x| x.day).min().unwrap_or(Date::MIN);
        targets = repo::recurrence_from(&mut ctx.tx, &tz, r, day).await?;
    }
    for t in targets {
        let d = detail(&mut ctx, &tz, t).await?;
        let from = Status::parse(&d.appointment.status).unwrap_or(Status::Billed);
        if !from.can_change_to(to) {
            if t == id {
                return Err(ApiError::rule(format!(
                    "Não é possível mudar de {} para {}.",
                    from.label().to_lowercase(),
                    to.label().to_lowercase()
                )));
            }
            continue;
        }
        // Voltar de cancelado só se o horário ainda estiver livre.
        if !from.occupies() && to.occupies() {
            for it in &d.items {
                let dc =
                    day_ctx(&mut ctx.tx, &tz, it.professional_id, it.day, Some(t), None).await?;
                let parts = dom::busy_parts(
                    i64::from(it.start_min),
                    i64::from(it.duration_min),
                    i64::from(it.processing_offset_min),
                    i64::from(it.processing_min),
                );
                if dc.busy.iter().any(|b| parts.iter().any(|p| p.overlaps(*b))) && !it.fit_in {
                    return Err(ApiError::Clash(
                        "O horário já foi ocupado por outro atendimento.".into(),
                    ));
                }
            }
        }
        let reason = i.reason.as_deref().map(str::trim).filter(|s| !s.is_empty());
        repo::set_status(&mut ctx.tx, t, to.as_str(), reason).await?;
        ctx.audit(
            "appointment.status",
            "appointment",
            Some(t),
            Some(&serde_json::json!({"status": from.as_str()})),
            Some(&serde_json::json!({"status": to.as_str(), "reason": reason})),
        )
        .await?;
        if to == Status::Cancelled && from.occupies() {
            notify_pros(&mut ctx, &tz, t, NotificationEvent::AppointmentCancelled).await?;
        }
        if from.occupies() && !to.occupies() {
            for it in &d.items {
                offer_freed(&mut ctx, &tz, it.professional_id, it.day).await?;
            }
        }
        // Chegou pela recepção: avisa a profissional (AG-14).
        if to == Status::Waiting && dom::can_check_in(from) {
            let x = detail(&mut ctx, &tz, t).await?;
            if let Some(first) = x.items.iter().min_by_key(|i| (i.day, i.start_min)) {
                let client = first
                    .client_name
                    .clone()
                    .unwrap_or_else(|| "Cliente".into());
                super::reception::notify_arrival(
                    &mut ctx.tx,
                    t,
                    &client,
                    &first.service_name,
                    first.start_min,
                )
                .await?;
            }
        }
    }
    let d = detail(&mut ctx, &tz, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeriesQuery {
    /// Exclui também as ocorrências seguintes da recorrência.
    pub series: Option<bool>,
}

#[utoipa::path(delete, path = "/api/agenda/appointments/{id}", tag = "agenda", params(SeriesQuery),
    responses((status = 204), (status = 409)))]
pub async fn delete(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Query(q): Query<SeriesQuery>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Agenda, Action::Delete)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let d = detail(&mut ctx, &tz, id).await?;
    let mut targets = vec![id];
    if q.series.unwrap_or(false)
        && let Some(r) = d.appointment.recurrence_id
    {
        let day = d.items.iter().map(|x| x.day).min().unwrap_or(Date::MIN);
        targets = repo::recurrence_from(&mut ctx.tx, &tz, r, day).await?;
    }
    for t in targets {
        let x = detail(&mut ctx, &tz, t).await?;
        if x.appointment.status == "billed" || x.appointment.order_id.is_some() {
            if t == id {
                return Err(ApiError::rule(
                    "Agendamento com comanda não pode ser excluído. Cancele a comanda primeiro.",
                ));
            }
            continue;
        }
        repo::soft_delete(&mut ctx.tx, t).await?;
        ctx.audit(
            "appointment.deleted",
            "appointment",
            Some(t),
            Some(&snapshot(&x.items, &x.appointment.status)),
            NONE,
        )
        .await?;
        for it in &x.items {
            offer_freed(&mut ctx, &tz, it.professional_id, it.day).await?;
        }
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Bloqueios ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct BlockInput {
    /// Ausente = salão inteiro (feriado, reforma).
    pub professional_id: Option<Uuid>,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    #[serde(default)]
    pub start_min: i32,
    #[serde(default = "full_day")]
    pub end_min: i32,
    pub reason: String,
    #[schema(value_type = Option<Object>)]
    pub recurrence: Option<Recurrence>,
}
const fn full_day() -> i32 {
    1440
}

#[utoipa::path(post, path = "/api/agenda/blocks", tag = "agenda", request_body = BlockInput,
    responses((status = 201, body = [Block])))]
pub async fn create_block(
    mut ctx: Ctx,
    Json(i): Json<BlockInput>,
) -> ApiResult<(StatusCode, Json<Vec<Block>>)> {
    ctx.require(Module::Agenda, Action::Create)?;
    match i.professional_id {
        Some(p) => check_own(&ctx, p)?,
        None if own_pro(&ctx).is_some() => return Err(ApiError::Forbidden),
        None => {}
    }
    let reason = i.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::invalid("reason", "Informe o motivo do bloqueio."));
    }
    if !(0..1440).contains(&i.start_min) || i.end_min <= i.start_min || i.end_min > 1440 {
        return Err(ApiError::invalid("end_min", "Horário inválido."));
    }
    let tz = repo::timezone(&mut ctx.tx).await?;
    let dates = match &i.recurrence {
        Some(r) => {
            r.validate()
                .map_err(|e| ApiError::invalid("recurrence", e.to_string()))?;
            r.dates(i.date)
        }
        None => vec![i.date],
    };
    let rec = i.recurrence.map(|_| Uuid::now_v7());
    let by = Some(ctx.user.id.into_uuid());
    for d in &dates {
        let id = Uuid::now_v7();
        repo::create_block(
            &mut ctx.tx,
            &tz,
            id,
            i.professional_id,
            *d,
            i.start_min,
            i.end_min,
            reason,
            rec,
            by,
        )
        .await?;
        ctx.audit("agenda.block_created", "agenda_block", Some(id), NONE, Some(&serde_json::json!({
            "professional_id": i.professional_id, "day": d.to_string(), "start_min": i.start_min, "end_min": i.end_min, "reason": reason
        })))
        .await?;
    }
    let last = *dates.last().unwrap_or(&i.date);
    let list = repo::blocks(&mut ctx.tx, &tz, i.date, last, i.professional_id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(delete, path = "/api/agenda/blocks/{id}", tag = "agenda", params(SeriesQuery), responses((status = 204)))]
pub async fn delete_block(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Query(q): Query<SeriesQuery>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Agenda, Action::Edit)?;
    if own_pro(&ctx).is_some() {
        let owner: Option<Option<Uuid>> = sqlx::query_scalar(
            "SELECT professional_id FROM agenda_blocks WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
        match owner {
            Some(Some(p)) => check_own(&ctx, p)?,
            Some(None) => return Err(ApiError::Forbidden),
            None => return Err(ApiError::NotFound),
        }
    }
    let n = repo::delete_block(&mut ctx.tx, id, q.series.unwrap_or(false)).await?;
    ctx.audit(
        "agenda.block_deleted",
        "agenda_block",
        Some(id),
        NONE,
        Some(&serde_json::json!({"removed": n})),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Disponibilidade (AG-06) ----

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AvailabilityQuery {
    #[serde(with = "mayas_db::fmt::date")]
    #[param(value_type = String)]
    pub date: Date,
    pub service_id: Uuid,
    pub professional_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProSlots {
    pub professional_id: Uuid,
    pub display_name: String,
    pub duration_min: i32,
    pub price_cents: i64,
    /// Inícios livres (minutos do dia).
    pub starts: Vec<i64>,
}

/// Horários livres para um serviço numa data, por profissional.
pub(crate) async fn slots(
    ctx: &mut Ctx,
    tz: &str,
    date: Date,
    service_id: Uuid,
    professional: Option<Uuid>,
    online_only: bool,
) -> ApiResult<Vec<ProSlots>> {
    let svc = catalog::service(&mut ctx.tx, service_id)
        .await?
        .filter(|s| s.active)
        .ok_or_else(|| ApiError::invalid("service_id", "Serviço não encontrado."))?;
    let settings = repo::settings(&mut ctx.tx).await?;
    let (today, now) = repo::local_now(&mut ctx.tx, tz).await?;
    let custom: HashMap<Uuid, catalog::ServicePro> = catalog::service_pros(&mut ctx.tx, service_id)
        .await?
        .into_iter()
        .map(|p| (p.professional_id, p))
        .collect();
    let wanted = catalog::service_resources(&mut ctx.tx, service_id).await?;
    let mut rd: Option<ResDay> = None;
    let mut out = Vec::new();
    let scope = if online_only {
        None
    } else {
        ctx.unit_scope().await?
    };
    for p in professionals::list(&mut ctx.tx).await? {
        let pid = p.id.into_uuid();
        if !p.active || !p.takes_appointments || professional.is_some_and(|x| x != pid) {
            continue;
        }
        if scope.is_some_and(|u| u != p.unit_id.into_uuid()) {
            continue;
        }
        if online_only && !p.bookable_online {
            continue;
        }
        let c = custom.get(&pid);
        if c.is_some_and(|c| !c.enabled) {
            continue;
        }
        let eff = Effective {
            price_cents: svc.price_cents,
            duration_min: svc.duration_min,
            additional_cost_cents: svc.additional_cost_cents,
            bookable_online: svc.bookable_online,
        }
        .with(
            c.map(|c| ProfessionalOverride {
                price_cents: c.price_cents,
                duration_min: c.duration_min,
                additional_cost_cents: c.additional_cost_cents,
                bookable_online: c.bookable_online,
            })
            .as_ref(),
        );
        if online_only && !eff.bookable_online {
            continue;
        }
        let dc = day_ctx(&mut ctx.tx, tz, pid, date, None, None).await?;
        let free = dom::availability(&dc.shifts, &dc.blocks, &dc.busy);
        let not_before = if date == today {
            i64::from(now)
                + if online_only {
                    i64::from(settings.online_min_notice_min)
                } else {
                    0
                }
        } else if date < today {
            i64::MAX
        } else {
            0
        };
        let mut starts = dom::free_starts(
            &free,
            i64::from(eff.duration_min),
            i64::from(settings.slot_min),
            not_before,
        );
        // Sala/equipamento já tomado também tira o horário (AG-13).
        if !wanted.is_empty() {
            if rd.is_none() {
                rd = Some(ResDay::load(&mut ctx.tx, tz, date, None, None).await?);
            }
            if let Some(rd) = &rd {
                let d = i64::from(eff.duration_min);
                starts.retain(|&st| rd.full(&wanted, Interval::new(st, st + d)).is_none());
            }
        }
        out.push(ProSlots {
            professional_id: pid,
            display_name: p.display_name,
            duration_min: eff.duration_min,
            price_cents: eff.price_cents,
            starts,
        });
    }
    Ok(out)
}

/// Um serviço de uma reserva online já com os valores da profissional.
#[derive(Debug, Clone)]
pub(crate) struct OnlinePart {
    pub service_id: Uuid,
    pub duration_min: i32,
    pub price_cents: i64,
    pub processing_offset_min: i32,
    pub processing_min: i32,
}

/// Profissional apta a uma reserva online de vários serviços em sequência:
/// partes com duração e preço dela, horários livres no dia.
pub(crate) struct OnlinePro {
    pub professional_id: Uuid,
    pub display_name: String,
    pub parts: Vec<OnlinePart>,
    pub starts: Vec<i64>,
}

/// Horários livres para a reserva online (MK-02): só profissionais e
/// serviços marcados para a agenda online, antecedência mínima e limite
/// de dias das configurações; os serviços saem em sequência.
pub(crate) async fn online_slots(
    tx: &mut TenantTx,
    tz: &str,
    date: Date,
    services: &[Uuid],
    professional: Option<Uuid>,
) -> ApiResult<Vec<OnlinePro>> {
    let settings = repo::settings(tx).await?;
    let (today, now) = repo::local_now(tx, tz).await?;
    let ahead = (date - today).whole_days();
    if ahead < 0 || ahead > i64::from(settings.online_max_days) {
        return Ok(Vec::new());
    }
    let not_before =
        (i64::from(now) + i64::from(settings.online_min_notice_min) - ahead * 1440).max(0);
    let mut svcs = Vec::new();
    for id in services {
        let svc = catalog::service(tx, *id)
            .await?
            .filter(|s| s.active && s.bookable_online)
            .ok_or_else(|| {
                ApiError::invalid("services", "Serviço indisponível para agendar online.")
            })?;
        let custom: HashMap<Uuid, catalog::ServicePro> = catalog::service_pros(tx, *id)
            .await?
            .into_iter()
            .map(|p| (p.professional_id, p))
            .collect();
        svcs.push((svc, custom));
    }
    let mut svc_res = Vec::new();
    for (svc, _) in &svcs {
        svc_res.push(catalog::service_resources(tx, svc.id).await?);
    }
    let mut rd: Option<ResDay> = None;
    let mut out = Vec::new();
    'pros: for p in professionals::list(tx).await? {
        let pid = p.id.into_uuid();
        if !p.active
            || !p.takes_appointments
            || !p.bookable_online
            || professional.is_some_and(|x| x != pid)
        {
            continue;
        }
        let mut parts = Vec::new();
        for (svc, custom) in &svcs {
            let c = custom.get(&pid);
            if c.is_some_and(|c| !c.enabled) {
                continue 'pros;
            }
            let eff = Effective {
                price_cents: svc.price_cents,
                duration_min: svc.duration_min,
                additional_cost_cents: svc.additional_cost_cents,
                bookable_online: svc.bookable_online,
            }
            .with(
                c.map(|c| ProfessionalOverride {
                    price_cents: c.price_cents,
                    duration_min: c.duration_min,
                    additional_cost_cents: c.additional_cost_cents,
                    bookable_online: c.bookable_online,
                })
                .as_ref(),
            );
            if !eff.bookable_online {
                continue 'pros;
            }
            let (po, pm) = if svc.processing_offset_min + svc.processing_min <= eff.duration_min {
                (svc.processing_offset_min, svc.processing_min)
            } else {
                (0, 0)
            };
            parts.push(OnlinePart {
                service_id: svc.id,
                duration_min: eff.duration_min,
                price_cents: eff.price_cents,
                processing_offset_min: po,
                processing_min: pm,
            });
        }
        let total: i64 = parts.iter().map(|x| i64::from(x.duration_min)).sum();
        let dc = day_ctx(tx, tz, pid, date, None, None).await?;
        let free = dom::availability(&dc.shifts, &dc.blocks, &dc.busy);
        let mut starts = dom::free_starts(&free, total, i64::from(settings.slot_min), not_before);
        if svc_res.iter().any(|w| !w.is_empty()) {
            if rd.is_none() {
                rd = Some(ResDay::load(tx, tz, date, None, None).await?);
            }
            if let Some(rd) = &rd {
                starts.retain(|&st| {
                    let mut at = st;
                    parts.iter().zip(&svc_res).all(|(p, w)| {
                        let iv = Interval::new(at, at + i64::from(p.duration_min));
                        at = iv.end;
                        rd.full(w, iv).is_none()
                    })
                });
            }
        }
        out.push(OnlinePro {
            professional_id: pid,
            display_name: p.display_name,
            parts,
            starts,
        });
    }
    Ok(out)
}

#[utoipa::path(get, path = "/api/agenda/availability", tag = "agenda", params(AvailabilityQuery),
    responses((status = 200, body = [ProSlots])))]
pub async fn availability(
    mut ctx: Ctx,
    Query(q): Query<AvailabilityQuery>,
) -> ApiResult<Json<Vec<ProSlots>>> {
    ctx.require(Module::Agenda, Action::Access)?;
    let tz = repo::timezone(&mut ctx.tx).await?;
    let only = own_pro(&ctx).or(q.professional_id);
    Ok(Json(
        slots(&mut ctx, &tz, q.date, q.service_id, only, false).await?,
    ))
}

// ---- Lista de espera (AG-12) ----

#[utoipa::path(get, path = "/api/agenda/waitlist", tag = "agenda", responses((status = 200, body = [WaitEntry])))]
pub async fn list_waitlist(mut ctx: Ctx) -> ApiResult<Json<Vec<WaitEntry>>> {
    ctx.require(Module::Agenda, Action::Access)?;
    Ok(Json(repo::waitlist(&mut ctx.tx, true, None).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WaitInput {
    pub id: Option<Uuid>,
    pub client_id: Uuid,
    pub service_id: Uuid,
    pub professional_id: Option<Uuid>,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub from_date: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub to_date: Date,
    #[serde(default = "any_period")]
    pub period: String,
    #[serde(default)]
    pub notes: String,
}
fn any_period() -> String {
    "any".into()
}

#[utoipa::path(post, path = "/api/agenda/waitlist", tag = "agenda", request_body = WaitInput,
    responses((status = 201, body = [WaitEntry])))]
pub async fn add_waitlist(
    mut ctx: Ctx,
    Json(i): Json<WaitInput>,
) -> ApiResult<(StatusCode, Json<Vec<WaitEntry>>)> {
    ctx.require(Module::Agenda, Action::Create)?;
    DayPeriod::parse(&i.period).ok_or_else(|| ApiError::invalid("period", "Período inválido."))?;
    if i.to_date < i.from_date || (i.to_date - i.from_date).whole_days() > 90 {
        return Err(ApiError::invalid("to_date", "Período de até 90 dias."));
    }
    check_client(&mut ctx, Some(i.client_id)).await?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    let by = Some(ctx.user.id.into_uuid());
    repo::add_wait(
        &mut ctx.tx,
        id,
        i.client_id,
        i.service_id,
        i.professional_id,
        i.from_date,
        i.to_date,
        &i.period,
        i.notes.trim(),
        by,
    )
    .await?;
    ctx.audit("waitlist.added", "waitlist", Some(id), NONE, Some(&serde_json::json!({
        "client_id": i.client_id, "service_id": i.service_id, "from": i.from_date.to_string(), "to": i.to_date.to_string()
    })))
    .await?;
    let list = repo::waitlist(&mut ctx.tx, true, None).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WaitStatusInput {
    /// `cancelled` ou `waiting` (devolve para a fila).
    pub status: String,
}

#[utoipa::path(post, path = "/api/agenda/waitlist/{id}/status", tag = "agenda", request_body = WaitStatusInput,
    responses((status = 200, body = [WaitEntry])))]
pub async fn waitlist_status(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<WaitStatusInput>,
) -> ApiResult<Json<Vec<WaitEntry>>> {
    ctx.require(Module::Agenda, Action::Edit)?;
    if !["cancelled", "waiting"].contains(&i.status.as_str()) {
        return Err(ApiError::invalid("status", "Status inválido."));
    }
    repo::set_wait_status(&mut ctx.tx, id, &i.status, None).await?;
    ctx.audit(
        "waitlist.status",
        "waitlist",
        Some(id),
        NONE,
        Some(&serde_json::json!({"status": i.status})),
    )
    .await?;
    let list = repo::waitlist(&mut ctx.tx, true, None).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

/// Quando um horário libera, oferece para quem está na lista de espera e
/// cabe nele. O primeiro que aceitar pelo link leva.
pub(crate) async fn offer_freed(
    ctx: &mut Ctx,
    tz: &str,
    professional: Uuid,
    day: Date,
) -> ApiResult<()> {
    let domain = ctx.state.config.public_domain.clone();
    let actor = Some(ctx.user.id);
    offer_freed_tx(&mut ctx.tx, &domain, actor, tz, professional, day).await
}

/// Igual a [`offer_freed`], para quem não tem sessão (link público, rotinas).
pub(crate) async fn offer_freed_tx(
    tx: &mut mayas_db::TenantTx,
    domain: &str,
    actor: Option<mayas_domain::UserId>,
    tz: &str,
    professional: Uuid,
    day: Date,
) -> ApiResult<()> {
    let (today, now) = repo::local_now(tx, tz).await?;
    if day < today {
        return Ok(());
    }
    let open: Vec<WaitEntry> = repo::waitlist(tx, true, None)
        .await?
        .into_iter()
        .filter(|w| w.status == "waiting")
        .collect();
    if open.is_empty() {
        return Ok(());
    }
    let dc = day_ctx(tx, tz, professional, day, None, None).await?;
    let free = dom::availability(&dc.shifts, &dc.blocks, &dc.busy);
    let settings = repo::settings(tx).await?;
    let not_before = if day == today { i64::from(now) + 60 } else { 0 };
    let day_n = i64::from(day.to_julian_day());
    let salon = repo::salon_name(tx).await?;
    let slug: String = sqlx::query_scalar("SELECT slug FROM tenants")
        .fetch_one(tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut offered = 0;
    for w in open {
        if offered >= 5 {
            break;
        }
        let req = dom::WaitRequest {
            professional: w.professional_id.map(|p| p.as_u128()),
            from_day: i64::from(w.from_date.to_julian_day()),
            to_day: i64::from(w.to_date.to_julian_day()),
            period: DayPeriod::parse(&w.period).unwrap_or(DayPeriod::Any),
            duration: i64::from(w.duration_min),
        };
        let start = free.iter().find_map(|f| {
            dom::free_starts(
                &[*f],
                req.duration,
                i64::from(settings.slot_min),
                not_before,
            )
            .into_iter()
            .find(|s| {
                dom::waitlist_matches(
                    &req,
                    professional.as_u128(),
                    day_n,
                    Interval::new(*s, *s + req.duration),
                )
            })
        });
        let (Some(start), Some(phone)) = (start, w.client_phone.as_deref()) else {
            continue;
        };
        let start = i32::try_from(start).unwrap_or(0);
        repo::offer_wait(tx, tz, w.id, professional, day, start).await?;
        let token = crate::auth::new_token()?;
        let expires = time::OffsetDateTime::now_utc() + Duration::hours(24);
        repo::create_public_token(
            tx,
            &hex::encode(crate::auth::token_hash(&token)),
            "waitlist",
            w.id,
            expires,
        )
        .await?;
        let first = w.client_name.split_whitespace().next().unwrap_or("");
        let body = format!(
            "Oi, {first}! Abriu um horário no {salon} para {} em {:02}/{:02} às {:02}:{:02}. \
             Quer? Confirme aqui (vale para quem confirmar primeiro): https://{}/espera/{token}?s={slug}",
            w.service_name,
            day.day(),
            day.month() as u8,
            start / 60,
            start % 60,
            domain,
        );
        repo::enqueue_message(
            tx,
            "whatsapp",
            phone,
            Some(w.client_id),
            "waitlist_offer",
            &body,
            Some(("waitlist", w.id)),
        )
        .await?;
        mayas_db::repo::audit::log(
            tx,
            actor,
            "waitlist.offered",
            "waitlist",
            Some(w.id),
            NONE,
            Some(&serde_json::json!({
                "professional_id": professional, "day": day.to_string(), "start_min": start
            })),
        )
        .await?;
        offered += 1;
    }
    Ok(())
}

// ---- Link público da lista de espera ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicOffer {
    pub salon: String,
    pub client_first_name: String,
    pub service: String,
    pub professional: String,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub start_min: i32,
    pub duration_min: i32,
    /// `open` (pode confirmar), `taken` (outra pessoa levou), `booked` (já confirmado).
    pub state: String,
}

async fn public_tx(state: &crate::AppState, token: &str) -> ApiResult<(TenantTx, Uuid, String)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, wait) = repo::resolve_public_token(&state.pool, &hash, "waitlist")
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, wait, hash))
}

async fn public_offer(tx: &mut TenantTx, wait: Uuid) -> ApiResult<PublicOffer> {
    let tz = repo::timezone(tx).await?;
    let w = repo::waitlist(tx, false, Some(wait))
        .await?
        .into_iter()
        .next()
        .ok_or(ApiError::NotFound)?;
    let salon = repo::salon_name(tx).await?;
    let first = w
        .client_name
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned();
    if w.status == "booked"
        && let Some(appt) = w.appointment_id
    {
        let today = repo::local_now(tx, &tz).await?.0;
        if let Some(i) = repo::items(tx, &tz, today, today, None, None, None, Some(appt))
            .await?
            .into_iter()
            .next()
        {
            let name = professionals::get(tx, i.professional_id.into())
                .await?
                .map_or_else(String::new, |p| p.display_name);
            return Ok(PublicOffer {
                salon,
                client_first_name: first,
                service: i.service_name,
                professional: name,
                date: i.day,
                start_min: i.start_min,
                duration_min: i.duration_min,
                state: "booked".into(),
            });
        }
    }
    let Some((pro, date, start)) = repo::offer_slot(tx, &tz, wait).await? else {
        let state = if w.status == "booked" {
            "booked"
        } else {
            "taken"
        };
        return Ok(PublicOffer {
            salon,
            client_first_name: first,
            service: w.service_name,
            professional: String::new(),
            date: w.from_date,
            start_min: 0,
            duration_min: w.duration_min,
            state: state.into(),
        });
    };
    let name = professionals::get(tx, pro.into())
        .await?
        .map_or_else(String::new, |p| p.display_name);
    Ok(PublicOffer {
        salon,
        client_first_name: first,
        service: w.service_name,
        professional: name,
        date,
        start_min: start,
        duration_min: w.duration_min,
        state: "open".into(),
    })
}

/// Oferta vista pela cliente no link recebido por WhatsApp (sem login).
#[utoipa::path(get, path = "/api/public/waitlist/{token}", tag = "public",
    responses((status = 200, body = PublicOffer), (status = 404)))]
pub async fn public_get(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicOffer>> {
    let (mut tx, wait, _) = public_tx(&state, &token).await?;
    let o = public_offer(&mut tx, wait).await?;
    Ok(Json(o))
}

/// Cliente aceita o horário: o primeiro que confirmar leva (AG-12).
#[utoipa::path(post, path = "/api/public/waitlist/{token}", tag = "public",
    responses((status = 200, body = PublicOffer), (status = 404), (status = 409)))]
pub async fn public_accept(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicOffer>> {
    let (mut tx, wait, hash) = public_tx(&state, &token).await?;
    let tz = repo::timezone(&mut tx).await?;
    let w = repo::waitlist(&mut tx, false, Some(wait))
        .await?
        .into_iter()
        .next()
        .ok_or(ApiError::NotFound)?;
    // Trava o pedido para duas confirmações simultâneas não passarem.
    sqlx::query("SELECT 1 FROM waitlist WHERE id = $1 FOR UPDATE")
        .bind(wait)
        .execute(tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    let Some((pro, date, start)) = repo::offer_slot(&mut tx, &tz, wait).await? else {
        return Err(ApiError::Clash(
            "Esse horário não está mais disponível.".into(),
        ));
    };
    let dc = day_ctx(&mut tx, &tz, pro, date, None, None).await?;
    let parts = dom::busy_parts(i64::from(start), i64::from(w.duration_min), 0, 0);
    if dom::clash(&parts, &dc.shifts, &dc.blocks, &dc.busy).is_some() {
        repo::set_wait_status(&mut tx, wait, "waiting", None).await?;
        repo::use_public_token(&mut tx, &hash).await?;
        tx.commit().await?;
        return Err(ApiError::Clash(
            "Que pena, outra pessoa confirmou antes. Você continua na lista de espera.".into(),
        ));
    }
    let svc = catalog::service(&mut tx, w.service_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let custom = catalog::service_pros(&mut tx, w.service_id)
        .await?
        .into_iter()
        .find(|p| p.professional_id == pro);
    let price = custom
        .as_ref()
        .and_then(|c| c.price_cents)
        .unwrap_or(svc.price_cents);
    let (po, p) = if svc.processing_offset_min + svc.processing_min <= w.duration_min {
        (svc.processing_offset_min, svc.processing_min)
    } else {
        (0, 0)
    };
    let unit = mayas_db::repo::units::of_professional(&mut tx, pro).await?;
    let id = Uuid::now_v7();
    repo::create_appointment(
        &mut tx,
        id,
        unit,
        Some(w.client_id),
        "confirmed",
        "waitlist",
        w.notes.trim(),
        None,
        None,
    )
    .await?;
    let item = NewItem {
        id: Uuid::now_v7(),
        service_id: w.service_id,
        professional_id: pro,
        day: date,
        start_min: start,
        duration_min: w.duration_min,
        processing_offset_min: po,
        processing_min: p,
        price_cents: price,
        fit_in: false,
    };
    repo::insert_item(&mut tx, &tz, id, &item, 0).await?;
    let others = repo::same_offer(&mut tx, wait).await?;
    repo::set_wait_status(&mut tx, wait, "booked", Some(id)).await?;
    for o in others {
        repo::set_wait_status(&mut tx, o, "waiting", None).await?;
    }
    repo::use_public_token(&mut tx, &hash).await?;
    audit::log(&mut tx, None, "appointment.created", "appointment", Some(id), NONE, Some(&serde_json::json!({
        "origin": "waitlist", "waitlist_id": wait, "professional_id": pro, "day": date.to_string(), "start_min": start
    })))
    .await?;
    let o = public_offer(&mut tx, wait).await?;
    tx.commit().await?;
    Ok(Json(o))
}
