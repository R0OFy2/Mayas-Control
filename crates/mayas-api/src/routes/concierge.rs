//! Assistente de agendamento no WhatsApp (MK-12).
//!
//! Responde às mensagens que chegam na caixa de entrada: preços, marcar,
//! remarcar, cancelar e ver os próximos horários, sempre pela agenda real
//! (mesmas regras da reserva online: serviços e profissionais da agenda
//! online, antecedência, limite de dias e prazo de cancelamento). Quando não
//! entende duas vezes, quando a cliente pede uma pessoa ou quando o provedor
//! de IA falha, avisa a equipe e fica quieto até devolverem a conversa.
//! Conversa com alguém da equipe como dona também cala o assistente.

use mayas_db::TenantTx;
use mayas_db::repo::agenda::{self as agenda_repo};
use mayas_db::repo::concierge::{self as repo, OnlineService, Stats, Upcoming};
use mayas_db::repo::{
    audit, automations, booking as booking_repo, clients, inbox as inbox_repo, notifications,
    reviews,
};
use mayas_domain::access::{Action, Module};
use mayas_domain::catalog::brl;
use mayas_domain::concierge::{self as dom, Kind, Settings, Slot, Step, Understanding};
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::routes::agenda::online_slots;
use crate::{ApiError, ApiResult, AppState};

pub const REPLY_KIND: &str = "assistant_reply";

// ---- Configuração (Marketing > Assistente) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantView {
    #[schema(value_type = Object)]
    pub settings: Settings,
    pub stats: Stats,
    pub provider: String,
    /// Recebimento do WhatsApp configurado (sem ele, só o simulador).
    pub whatsapp_connected: bool,
    pub simulated_messenger: bool,
    pub booking_enabled: bool,
    pub can_edit: bool,
}

async fn view(ctx: &mut Ctx) -> ApiResult<AssistantView> {
    Ok(AssistantView {
        settings: repo::settings(&mut ctx.tx).await?,
        stats: repo::stats(&mut ctx.tx).await?,
        provider: ctx.state.concierge.name().to_owned(),
        whatsapp_connected: inbox_repo::number(&mut ctx.tx).await?.is_some(),
        simulated_messenger: ctx.state.messenger.simulated(),
        booking_enabled: booking_repo::settings(&mut ctx.tx).await?.enabled,
        can_edit: ctx.can(Module::Marketing, Action::Edit),
    })
}

#[utoipa::path(get, path = "/api/assistant", tag = "marketing", responses((status = 200, body = AssistantView)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<AssistantView>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(put, path = "/api/assistant", tag = "marketing", request_body = Object,
    responses((status = 200, body = AssistantView), (status = 400)))]
pub async fn put(mut ctx: Ctx, Json(mut s): Json<Settings>) -> ApiResult<Json<AssistantView>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    s.name = s.name.trim().to_owned();
    s.validate().map_err(|(f, m)| ApiError::invalid(f, m))?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit(
        "assistant.settings",
        "tenant",
        None,
        Some(&before),
        Some(&s),
    )
    .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PauseInput {
    /// `true` = a equipe assume; `false` = devolve ao assistente.
    pub paused: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PauseState {
    pub paused: bool,
    pub reason: Option<String>,
}

#[utoipa::path(post, path = "/api/inbox/{id}/assistant", tag = "marketing", request_body = PauseInput,
    responses((status = 200, body = PauseState)))]
pub async fn pause(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<PauseInput>,
) -> ApiResult<Json<PauseState>> {
    ctx.require(Module::Marketing, Action::Access)?;
    ctx.require(Module::Clients, Action::Edit)?;
    inbox_repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let reason = i
        .paused
        .then(|| format!("Assumida por {}", ctx.user.full_name));
    repo::set_paused(&mut ctx.tx, id, i.paused, reason.as_deref()).await?;
    ctx.audit(
        if i.paused {
            "assistant.paused"
        } else {
            "assistant.resumed"
        },
        "conversation",
        Some(id),
        NONE,
        Some(&serde_json::json!({"paused": i.paused})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(PauseState {
        paused: i.paused,
        reason,
    }))
}

/// Situação do assistente na conversa (para a caixa de entrada). Conversa
/// com dona na equipe também deixa o assistente quieto.
pub(crate) async fn conversation_state(
    tx: &mut TenantTx,
    c: &inbox_repo::Conversation,
) -> ApiResult<Option<PauseState>> {
    if !repo::settings(tx).await?.enabled {
        return Ok(None);
    }
    let (paused, reason) = repo::paused(tx, c.id).await?.unwrap_or((false, None));
    if !paused && c.assigned_to.is_some() {
        let who = c.assigned_name.clone().unwrap_or_else(|| "a equipe".into());
        return Ok(Some(PauseState {
            paused: true,
            reason: Some(format!("Com {who}")),
        }));
    }
    Ok(Some(PauseState { paused, reason }))
}

// ---- Motor da conversa ----

struct Conv {
    id: Uuid,
    phone: String,
    contact_name: String,
    client_id: Option<Uuid>,
    assigned: bool,
}

struct Turn<'a> {
    cfg: &'a Settings,
    tz: String,
    today: Date,
    services: Vec<OnlineService>,
    pros: Vec<(Uuid, String)>,
    salon: String,
    conv: &'a Conv,
}

fn first(name: &str) -> String {
    name.split_whitespace().next().unwrap_or("").to_owned()
}

fn price(s: &OnlineService) -> String {
    let d = if s.duration_min >= 60 {
        if s.duration_min % 60 == 0 {
            format!("{}h", s.duration_min / 60)
        } else {
            format!("{}h{:02}", s.duration_min / 60, s.duration_min % 60)
        }
    } else {
        format!("{} min", s.duration_min)
    };
    match s.price_type.as_str() {
        "on_request" => format!("{}: sob consulta ({d})", s.name),
        "from" => format!("{}: a partir de {} ({d})", s.name, brl(s.price_cents)),
        _ => format!("{}: {} ({d})", s.name, brl(s.price_cents)),
    }
}

impl Turn<'_> {
    fn names(&self, ids: &[Uuid]) -> String {
        ids.iter()
            .filter_map(|id| self.services.iter().find(|s| s.id == *id))
            .map(|s| s.name.clone())
            .collect::<Vec<_>>()
            .join(" + ")
    }

    fn menu(&self, hello: bool) -> String {
        let mut what = vec!["ver preços"];
        if self.cfg.can_book {
            what.push("marcar");
        }
        if self.cfg.can_reschedule {
            what.push("remarcar");
        }
        if self.cfg.can_cancel {
            what.push("cancelar horário");
        }
        let list = match what.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} ou {last}", rest.join(", ")),
            _ => what.join(""),
        };
        let name = first(&self.conv.contact_name);
        let hi = if hello {
            format!(
                "Oi{}! Eu sou {}, assistente virtual do {}. ",
                if name.is_empty() {
                    String::new()
                } else {
                    format!(", {name}")
                },
                self.cfg.name,
                self.salon
            )
        } else {
            String::new()
        };
        format!("{hi}Posso te ajudar a {list}. Para falar com alguém da equipe, escreva ATENDENTE.")
    }

    fn service_list(&self, ids: &[Uuid]) -> (String, Vec<Uuid>) {
        let list: Vec<&OnlineService> = if ids.is_empty() {
            self.services.iter().take(9).collect()
        } else {
            ids.iter()
                .filter_map(|id| self.services.iter().find(|s| s.id == *id))
                .take(9)
                .collect()
        };
        let lines: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{}) {}", i + 1, price(s)))
            .collect();
        (lines.join("\n"), list.iter().map(|s| s.id).collect())
    }
}

/// Lê a mensagem e responde. Devolve o texto enviado (ou `None` se o
/// assistente está desligado ou a conversa é da equipe).
pub(crate) async fn handle(
    state: &AppState,
    tx: &mut TenantTx,
    phone: &str,
    body: &str,
) -> ApiResult<Option<String>> {
    let cfg = repo::settings(tx).await?;
    if !cfg.enabled {
        return Ok(None);
    }
    let Some(r) = sqlx::query!(
        "SELECT id, contact_name, client_id, assigned_to, status FROM conversations WHERE phone = $1",
        phone
    )
    .fetch_optional(tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?
    else {
        return Ok(None);
    };
    let conv = Conv {
        id: r.id,
        phone: phone.to_owned(),
        contact_name: r.contact_name,
        client_id: r.client_id,
        assigned: r.assigned_to.is_some(),
    };
    if conv.assigned {
        return Ok(None);
    }
    let session = repo::session(tx, conv.id).await?;
    if session.paused {
        return Ok(None);
    }
    let tz = agenda_repo::timezone(tx).await?;
    let (today, _) = agenda_repo::local_now(tx, &tz).await?;
    let t = Turn {
        cfg: &cfg,
        tz,
        today,
        services: repo::services(tx).await?,
        pros: repo::professionals(tx).await?,
        salon: agenda_repo::salon_name(tx).await?,
        conv: &conv,
    };
    let pairs: Vec<(Uuid, String)> = t.services.iter().map(|s| (s.id, s.name.clone())).collect();
    let step: Step = serde_json::from_value(session.state).unwrap_or_default();
    let (reply, next, misses) = match state
        .concierge
        .understand(body, today, &pairs, &t.pros)
        .await
    {
        Ok(u) => run(tx, state, &t, step, &u, session.misses).await?,
        Err(e) => {
            tracing::warn!(error = %e, "assistente: provedor de IA indisponível");
            handoff(tx, &t, "O assistente ficou indisponível").await?;
            (
                "Estou com uma instabilidade agora. Já avisei a equipe e alguém vai te responder por aqui.".to_owned(),
                Step::Idle,
                0,
            )
        }
    };
    send(tx, &conv, &reply).await?;
    let state_json =
        serde_json::to_value(&next).unwrap_or_else(|_| serde_json::json!({"step":"idle"}));
    repo::save(tx, conv.id, &state_json, misses).await?;
    Ok(Some(reply))
}

async fn send(tx: &mut TenantTx, conv: &Conv, body: &str) -> ApiResult<()> {
    let id = agenda_repo::enqueue_message(
        tx,
        "whatsapp",
        &conv.phone,
        conv.client_id,
        REPLY_KIND,
        body,
        Some(("conversation", conv.id)),
    )
    .await?;
    // A recebida usa a hora do relógio; a resposta vem logo depois dela.
    sqlx::query!(
        "UPDATE outbound_messages SET created_at = clock_timestamp() WHERE id = $1",
        id
    )
    .execute(tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    let preview: String = body.chars().take(120).collect();
    sqlx::query!(
        "UPDATE conversations SET last_message_at = clock_timestamp(), last_preview = $2 WHERE id = $1",
        conv.id,
        preview
    )
    .execute(tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    Ok(())
}

async fn handoff(tx: &mut TenantTx, t: &Turn<'_>, why: &str) -> ApiResult<()> {
    repo::set_paused(tx, t.conv.id, true, Some(why)).await?;
    let who = if t.conv.contact_name.is_empty() {
        t.conv.phone.clone()
    } else {
        t.conv.contact_name.clone()
    };
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            "assistant.handoff",
            &format!("{who} quer falar com a equipe"),
            &format!("{why}. O assistente parou de responder nesta conversa."),
            Some(&format!("/conversas?id={}", t.conv.id)),
        )
        .await?;
    }
    audit::log(
        tx,
        None,
        "assistant.handoff",
        "conversation",
        Some(t.conv.id),
        NONE,
        Some(&serde_json::json!({"reason": why})),
    )
    .await?;
    Ok(())
}

type Outcome = (String, Step, i32);

#[allow(clippy::too_many_lines)]
async fn run(
    tx: &mut TenantTx,
    state: &AppState,
    t: &Turn<'_>,
    step: Step,
    u: &Understanding,
    misses: i32,
) -> ApiResult<Outcome> {
    let cfg = t.cfg;
    let client = match t.conv.client_id {
        Some(c) => Some(c),
        None => inbox_repo::client_by_phone(tx, &t.conv.phone).await?,
    };
    // Cliente bloqueada para reserva online: a equipe atende.
    if matches!(
        u.kind,
        Kind::Book | Kind::Reschedule | Kind::Cancel | Kind::Yes
    ) && let Some((_, true)) = booking_repo::client_by_phone(tx, &t.conv.phone).await?
    {
        handoff(tx, t, "Cliente com reserva online bloqueada").await?;
        return Ok((
            "Vou passar para a equipe, que cuida disso por aqui. Já avisei!".into(),
            Step::Idle,
            0,
        ));
    }
    let has_when = u.date.is_some() || u.period.is_some() || u.time_min.is_some();
    match u.kind {
        Kind::Human => {
            handoff(tx, t, "A cliente pediu para falar com alguém").await?;
            return Ok((
                "Certo! Já avisei a equipe e alguém vai te responder por aqui assim que possível."
                    .into(),
                Step::Idle,
                0,
            ));
        }
        Kind::Thanks => {
            return Ok((
                "Por nada! Qualquer coisa, é só chamar.".into(),
                Step::Idle,
                0,
            ));
        }
        Kind::Greeting if matches!(step, Step::Idle) => return Ok((t.menu(true), Step::Idle, 0)),
        Kind::Prices => {
            let (lines, ids) = t.service_list(&u.services);
            if lines.is_empty() {
                return Ok(("No momento não há serviços com preço para agendar por aqui. Escreva ATENDENTE para falar com a equipe.".into(), Step::Idle, 0));
            }
            let tail = if cfg.can_book {
                if ids.len() == 1 {
                    "\n\nQuer marcar? Me diga o dia e o período (ex.: sexta à tarde)."
                } else {
                    "\n\nQuer marcar? Me diga o serviço e o dia."
                }
            } else {
                ""
            };
            let next = if cfg.can_book && ids.len() == 1 {
                Step::AskWhen {
                    services: ids,
                    professional: u.professional,
                    replace: None,
                }
            } else {
                Step::Idle
            };
            return Ok((format!("Nossos valores:\n{lines}{tail}"), next, 0));
        }
        Kind::Mine => {
            let Some(c) = client else {
                return Ok((
                    "Não encontrei horário marcado para este número.".into(),
                    Step::Idle,
                    0,
                ));
            };
            let list = repo::upcoming(tx, &t.tz, c).await?;
            if list.is_empty() {
                return Ok((
                    "Você não tem horário marcado. Quer marcar? Me diga o serviço e o dia.".into(),
                    Step::Idle,
                    0,
                ));
            }
            let lines: Vec<String> = list
                .iter()
                .map(|a| {
                    format!(
                        "• {} {} com {}",
                        a.service_names,
                        dom::when(a.day, i64::from(a.start_min), t.today),
                        a.professional_name
                    )
                })
                .collect();
            return Ok((
                format!("Seus próximos horários:\n{}", lines.join("\n")),
                Step::Idle,
                0,
            ));
        }
        Kind::Cancel | Kind::Reschedule => {
            let cancel = u.kind == Kind::Cancel;
            if (cancel && !cfg.can_cancel) || (!cancel && !cfg.can_reschedule) {
                handoff(
                    tx,
                    t,
                    if cancel {
                        "A cliente quer cancelar um horário"
                    } else {
                        "A cliente quer remarcar um horário"
                    },
                )
                .await?;
                return Ok((
                    "Vou passar para a equipe, que cuida disso por aqui. Já avisei!".into(),
                    Step::Idle,
                    0,
                ));
            }
            let list = match client {
                Some(c) => repo::upcoming(tx, &t.tz, c).await?,
                None => Vec::new(),
            };
            return Ok(match list.as_slice() {
                [] => ("Não encontrei horário marcado para este número. Se marcou com outro celular, escreva ATENDENTE.".into(), Step::Idle, 0),
                [a] => pick_appointment(tx, t, a, cancel, u).await?,
                many => {
                    let lines: Vec<String> = many.iter().enumerate().map(|(i, a)| format!("{}) {} {} com {}", i + 1, a.service_names, dom::when(a.day, i64::from(a.start_min), t.today), a.professional_name)).collect();
                    (
                        format!("Qual horário você quer {}?\n{}", if cancel { "cancelar" } else { "remarcar" }, lines.join("\n")),
                        Step::PickAppointment { action: if cancel { "cancel" } else { "reschedule" }.into(), options: many.iter().map(|a| a.id).collect() },
                        0,
                    )
                }
            });
        }
        _ => {}
    }

    // Passos que dependem do estado.
    match (step.clone(), u.kind) {
        (Step::PickService { options, replace }, Kind::Choice(n)) => {
            if let Some(id) = options.get(usize::from(n).wrapping_sub(1)) {
                return Ok((
                    format!(
                        "{}: para quando? Ex.: amanhã à tarde, sexta às 15h.",
                        t.names(&[*id])
                    ),
                    Step::AskWhen {
                        services: vec![*id],
                        professional: None,
                        replace,
                    },
                    0,
                ));
            }
        }
        (
            Step::PickSlot {
                services,
                options,
                replace,
            },
            Kind::Choice(n),
        ) => {
            if let Some(s) = options.get(usize::from(n).wrapping_sub(1)) {
                return Ok((
                    confirm_text(t, &services, s, replace.is_some()),
                    Step::Confirm {
                        services,
                        slot: s.clone(),
                        replace,
                    },
                    0,
                ));
            }
        }
        (Step::PickAppointment { action, options }, Kind::Choice(n)) => {
            if let Some(id) = options.get(usize::from(n).wrapping_sub(1))
                && let Some(c) = client
                && let Some(a) = repo::upcoming(tx, &t.tz, c)
                    .await?
                    .into_iter()
                    .find(|a| a.id == *id)
            {
                return pick_appointment(tx, t, &a, action == "cancel", u).await;
            }
        }
        (
            Step::Confirm {
                services,
                slot,
                replace,
            },
            k,
        ) if k == Kind::Yes || (k == Kind::Book && u.services.is_empty() && !has_when) => {
            return book(tx, state, t, client, &services, &slot, replace).await;
        }
        (Step::ConfirmCancel { appointment }, Kind::Yes) => {
            return cancel(tx, t, client, appointment).await;
        }
        (
            Step::Confirm {
                services, replace, ..
            }
            | Step::PickSlot {
                services, replace, ..
            },
            Kind::No,
        ) => {
            return Ok((
                "Sem problema. Que outro dia ou horário fica bom?".into(),
                Step::AskWhen {
                    services,
                    professional: None,
                    replace,
                },
                0,
            ));
        }
        (Step::ConfirmCancel { .. }, Kind::No) => {
            return Ok(("Tudo bem, mantive o seu horário.".into(), Step::Idle, 0));
        }
        _ => {}
    }

    // Marcar (ou só o "quando" num passo que já tem o serviço).
    if u.kind == Kind::Book
        || (has_when
            && matches!(
                step,
                Step::AskWhen { .. } | Step::PickSlot { .. } | Step::Confirm { .. }
            ))
    {
        if !cfg.can_book {
            return Ok((
                format!(
                    "Para marcar, use a nossa página: {}",
                    page_link(state, tx).await?
                ),
                Step::Idle,
                0,
            ));
        }
        let (prev_services, prev_pro, replace) = match &step {
            Step::AskWhen {
                services,
                professional,
                replace,
            } => (services.clone(), *professional, *replace),
            Step::PickSlot {
                services, replace, ..
            }
            | Step::Confirm {
                services, replace, ..
            } => (services.clone(), None, *replace),
            Step::PickService { replace, .. } => (Vec::new(), None, *replace),
            _ => (Vec::new(), None, None),
        };
        let services = if u.services.len() == 1 {
            u.services.clone()
        } else if u.services.is_empty() {
            prev_services
        } else {
            Vec::new()
        };
        if services.is_empty() {
            let (lines, ids) = t.service_list(&u.services);
            return Ok((
                format!("Qual serviço você quer? Responda com o número:\n{lines}"),
                Step::PickService {
                    options: ids,
                    replace,
                },
                0,
            ));
        }
        let professional = u.professional.or(prev_pro);
        if !has_when {
            return Ok((
                format!(
                    "{}: para quando? Ex.: amanhã à tarde, sexta às 15h.",
                    t.names(&services)
                ),
                Step::AskWhen {
                    services,
                    professional,
                    replace,
                },
                0,
            ));
        }
        return offer(tx, t, services, professional, u, replace).await;
    }

    if matches!(u.kind, Kind::Greeting) {
        return Ok((t.menu(true), step, 0));
    }
    // Não entendeu.
    let misses = misses + 1;
    if misses >= 2 {
        handoff(tx, t, "O assistente não entendeu a mensagem duas vezes").await?;
        return Ok((
            "Desculpe, não consegui entender. Já chamei alguém da equipe para te ajudar por aqui."
                .into(),
            Step::Idle,
            0,
        ));
    }
    Ok((
        format!("Desculpe, não entendi. {}", t.menu(false)),
        step,
        misses,
    ))
}

async fn pick_appointment(
    tx: &mut TenantTx,
    t: &Turn<'_>,
    a: &Upcoming,
    cancel: bool,
    u: &Understanding,
) -> ApiResult<Outcome> {
    let label = format!(
        "{} {} com {}",
        a.service_names,
        dom::when(a.day, i64::from(a.start_min), t.today),
        a.professional_name
    );
    if cancel {
        return Ok((
            format!("Cancelar {label}? Responda SIM para confirmar."),
            Step::ConfirmCancel { appointment: a.id },
            0,
        ));
    }
    if u.date.is_some() || u.period.is_some() || u.time_min.is_some() {
        return offer(
            tx,
            t,
            a.services.clone(),
            Some(a.professional_id),
            u,
            Some(a.id),
        )
        .await;
    }
    Ok((
        format!("Vamos remarcar {label}. Para quando? Ex.: amanhã à tarde, sexta às 15h."),
        Step::AskWhen {
            services: a.services.clone(),
            professional: Some(a.professional_id),
            replace: Some(a.id),
        },
        0,
    ))
}

fn confirm_text(t: &Turn<'_>, services: &[Uuid], s: &Slot, replace: bool) -> String {
    format!(
        "{} {} {} com {}? Responda SIM para confirmar.",
        if replace {
            "Posso remarcar para"
        } else {
            "Posso marcar"
        },
        t.names(services),
        dom::when(s.date, s.start_min, t.today),
        s.professional_name
    )
}

async fn offer(
    tx: &mut TenantTx,
    t: &Turn<'_>,
    services: Vec<Uuid>,
    professional: Option<Uuid>,
    u: &Understanding,
    replace: Option<Uuid>,
) -> ApiResult<Outcome> {
    let days: Vec<Date> = match u.date {
        Some(d) => vec![d],
        None => (0..14).map(|i| t.today + Duration::days(i)).collect(),
    };
    let mut all = Vec::new();
    for d in days {
        let list = match online_slots(tx, &t.tz, d, &services, professional).await {
            Ok(l) => l,
            Err(ApiError::Invalid { .. }) => {
                return Ok(("Esse serviço não está disponível para agendar por aqui. Escreva ATENDENTE para falar com a equipe.".into(), Step::Idle, 0));
            }
            Err(e) => return Err(e),
        };
        for p in list {
            for s in p.starts {
                all.push(Slot {
                    date: d,
                    start_min: s,
                    professional_id: p.professional_id,
                    professional_name: p.display_name.clone(),
                });
            }
        }
        if u.date.is_none() && dom::pick_slots(&all, u.period, u.time_min, 5).len() >= 5 {
            break;
        }
    }
    let picked = dom::pick_slots(&all, u.period, u.time_min, 5);
    let names = t.names(&services);
    if picked.is_empty() {
        let when = u.date.map_or_else(
            || "nos próximos dias".to_owned(),
            |d| dom::when(d, 0, t.today).replace(" às 00:00", ""),
        );
        return Ok((
            format!(
                "Não encontrei horário livre {when} para {names}. Quer tentar outro dia ou período?"
            ),
            Step::AskWhen {
                services,
                professional,
                replace,
            },
            0,
        ));
    }
    // Horário exato pedido e livre: vai direto para confirmar.
    if let Some(s) = u
        .time_min
        .and_then(|tm| picked.iter().find(|s| s.start_min == tm))
        .cloned()
    {
        return Ok((
            confirm_text(t, &services, &s, replace.is_some()),
            Step::Confirm {
                services,
                slot: s,
                replace,
            },
            0,
        ));
    }
    let lines: Vec<String> = picked
        .iter()
        .enumerate()
        .map(|(i, s)| {
            format!(
                "{}) {} com {}",
                i + 1,
                dom::when(s.date, s.start_min, t.today),
                s.professional_name
            )
        })
        .collect();
    let lead = if u.time_min.is_some() {
        "Nesse horário exato não tenho, mas tenho perto"
    } else {
        "Tenho estes horários"
    };
    Ok((
        format!(
            "{lead} para {names}:\n{}\n\nResponda com o número do horário.",
            lines.join("\n")
        ),
        Step::PickSlot {
            services,
            options: picked,
            replace,
        },
        0,
    ))
}

async fn page_link(state: &AppState, tx: &mut TenantTx) -> ApiResult<String> {
    let slug = automations::slug(tx).await?;
    Ok(format!("https://{}/s/{slug}", state.config.public_domain))
}

#[allow(clippy::too_many_lines)]
async fn book(
    tx: &mut TenantTx,
    state: &AppState,
    t: &Turn<'_>,
    client: Option<Uuid>,
    services: &[Uuid],
    s: &Slot,
    replace: Option<Uuid>,
) -> ApiResult<Outcome> {
    // Sinal obrigatório: o assistente não cobra; manda a página.
    let b = booking_repo::settings(tx).await?;
    let lead = (s.date - t.today).whole_hours() + s.start_min / 60;
    let risky = match client {
        Some(c) if replace.is_none() => crate::routes::noshow::online_requirement(tx, c, lead)
            .await?
            .is_some(),
        _ => false,
    };
    if replace.is_none() && (!b.pay_local || (risky && (b.pay_pix || b.pay_card))) {
        return Ok((
            format!(
                "Para esse horário o salão pede um sinal, que você paga na nossa página: {}",
                page_link(state, tx).await?
            ),
            Step::Idle,
            0,
        ));
    }
    // Confere de novo: alguém pode ter pegado o horário.
    let list = online_slots(tx, &t.tz, s.date, services, Some(s.professional_id)).await?;
    let Some(pro) = list.into_iter().find(|p| p.starts.contains(&s.start_min)) else {
        return Ok((
            "Esse horário acabou de ser ocupado. Quer que eu procure outro? Me diga o dia ou período.".into(),
            Step::AskWhen { services: services.to_vec(), professional: Some(s.professional_id), replace },
            0,
        ));
    };
    let client = match client {
        Some(c) => c,
        None => {
            let name = if t.conv.contact_name.trim().is_empty() {
                "Cliente do WhatsApp".to_owned()
            } else {
                t.conv.contact_name.clone()
            };
            let f = crate::routes::clients::clean(clients::ClientFields {
                full_name: name,
                phone: Some(t.conv.phone.clone()),
                origin: Some("whatsapp".into()),
                address: serde_json::json!({}),
                ..clients::ClientFields::default()
            })?;
            let id = Uuid::now_v7();
            clients::create(tx, id, &f, None).await?;
            inbox_repo::link_client(tx, t.conv.id, Some(id)).await?;
            id
        }
    };
    let unit = mayas_db::repo::units::of_professional(tx, pro.professional_id).await?;
    let appt = Uuid::now_v7();
    agenda_repo::create_appointment(
        tx,
        appt,
        unit,
        Some(client),
        "unconfirmed",
        "whatsapp",
        "Marcado pelo assistente do WhatsApp",
        None,
        None,
    )
    .await?;
    let durations: Vec<i64> = pro
        .parts
        .iter()
        .map(|x| i64::from(x.duration_min))
        .collect();
    let starts = mayas_domain::booking::sequence(s.start_min, &durations);
    for (k, (part, start)) in pro.parts.iter().zip(&starts).enumerate() {
        agenda_repo::insert_item(
            tx,
            &t.tz,
            appt,
            &agenda_repo::NewItem {
                id: Uuid::now_v7(),
                service_id: part.service_id,
                professional_id: pro.professional_id,
                day: s.date,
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
    let when = dom::when(s.date, s.start_min, t.today);
    let names = t.names(services);
    if let Some(old) = replace {
        agenda_repo::set_status(
            tx,
            old,
            "cancelled",
            Some("Remarcado pela cliente no WhatsApp"),
        )
        .await?;
    }
    audit::log(
        tx,
        None,
        if replace.is_some() { "assistant.rescheduled" } else { "assistant.booked" },
        "appointment",
        Some(appt),
        NONE,
        Some(&serde_json::json!({
            "conversation_id": t.conv.id, "professional_id": pro.professional_id, "day": s.date.to_string(),
            "start_min": s.start_min, "services": services, "replaces": replace
        })),
    )
    .await?;
    // Link do horário (ver, confirmar, cancelar).
    let token = crate::auth::new_token()?;
    let start_at = sqlx::query_scalar!(
        "SELECT min(starts_at) AS \"s!\" FROM appointment_items WHERE appointment_id = $1",
        appt
    )
    .fetch_one(tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    agenda_repo::create_public_token(
        tx,
        &hex::encode(crate::auth::token_hash(&token)),
        "appointment",
        appt,
        start_at + Duration::days(1),
    )
    .await?;
    let link = format!("https://{}/horario/{token}", state.config.public_domain);
    let who = if t.conv.contact_name.is_empty() {
        t.conv.phone.clone()
    } else {
        t.conv.contact_name.clone()
    };
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            "appointment.online",
            &format!(
                "{} pelo WhatsApp: {who}",
                if replace.is_some() {
                    "Remarcado"
                } else {
                    "Novo horário"
                }
            ),
            &format!("{names} com {} {when}", pro.display_name),
            Some(&format!("/agenda?id={appt}")),
        )
        .await?;
    }
    Ok((
        format!(
            "Pronto! {} {names} {when} com {}. Para ver ou cancelar: {link}",
            if replace.is_some() {
                "Remarquei"
            } else {
                "Marquei"
            },
            pro.display_name
        ),
        Step::Idle,
        0,
    ))
}

async fn cancel(
    tx: &mut TenantTx,
    t: &Turn<'_>,
    client: Option<Uuid>,
    appt: Uuid,
) -> ApiResult<Outcome> {
    let Some(c) = client else {
        return Ok(("Não encontrei esse horário.".into(), Step::Idle, 0));
    };
    let Some(a) = repo::upcoming(tx, &t.tz, c)
        .await?
        .into_iter()
        .find(|a| a.id == appt)
    else {
        return Ok(("Esse horário não está mais marcado.".into(), Step::Idle, 0));
    };
    let hours = agenda_repo::settings(tx).await?.online_cancel_hours;
    if a.minutes_until < i64::from(hours) * 60 {
        handoff(tx, t, "A cliente quer cancelar fora do prazo").await?;
        return Ok((
            format!(
                "Por aqui dá para cancelar até {hours} horas antes. Já avisei a equipe, que vai falar com você."
            ),
            Step::Idle,
            0,
        ));
    }
    let reason = "Cancelado pela cliente no WhatsApp";
    agenda_repo::set_status(tx, appt, "cancelled", Some(reason)).await?;
    audit::log(
        tx,
        None,
        "assistant.cancelled",
        "appointment",
        Some(appt),
        NONE,
        Some(&serde_json::json!({"conversation_id": t.conv.id})),
    )
    .await?;
    let who = if t.conv.contact_name.is_empty() {
        t.conv.phone.clone()
    } else {
        t.conv.contact_name.clone()
    };
    let when = dom::when(a.day, i64::from(a.start_min), t.today);
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            "appointment.cancelled_by_client",
            &format!("{who} cancelou pelo WhatsApp"),
            &format!("{} {when} com {}", a.service_names, a.professional_name),
            Some(&format!("/agenda?id={appt}")),
        )
        .await?;
    }
    Ok((
        format!(
            "Cancelado: {} {when}. Se quiser marcar outro dia, é só me dizer.",
            a.service_names
        ),
        Step::Idle,
        0,
    ))
}
