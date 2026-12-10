//! Suporte com IA (PL-06): a pessoa conversa com o assistente, que lê a tela
//! aberta e um resumo da conta (sem dados de clientes), e passa para uma
//! pessoa da equipe Mayas em um clique. A equipe responde pelo backoffice.

use axum::http::StatusCode;
use mayas_db::repo::notifications;
use mayas_db::repo::support::{self as repo, Conversation, Message, NewMessage};
use mayas_domain::support::{self as dom, Context};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Query};
use crate::integrations::assistant::Turn;
use crate::{ApiError, ApiResult};

/// Horário de atendimento da equipe (mostrado ao passar para uma pessoa).
pub const HOURS: &str = "segunda a sábado, das 8h às 22h";

const STEPS: &[(&str, &str)] = &[
    ("company", "Dados da empresa"),
    ("team", "Cadastrar a equipe"),
    ("catalog", "Serviços e preços"),
    ("clients", "Trazer seus clientes"),
    ("first_appointment", "Primeiro agendamento"),
    ("public_page", "Página do salão"),
];

fn clean_page(p: &str) -> String {
    // Só o caminho, sem consulta (pode ter nome de cliente na busca).
    let path = p.split(['?', '#']).next().unwrap_or("");
    if path.starts_with('/') {
        path.chars().take(200).collect()
    } else {
        String::new()
    }
}

/// O que o assistente vê: a tela e os números da conta.
pub(crate) async fn context(ctx: &mut Ctx, page: &str) -> ApiResult<Context> {
    let f = repo::facts(&mut ctx.tx).await?;
    let now = OffsetDateTime::now_utc();
    let done = f.onboarding.0.as_object().cloned().unwrap_or_default();
    Ok(Context {
        page: page.to_owned(),
        page_name: dom::page_name(page).to_owned(),
        user_name: ctx.user.full_name.clone(),
        is_owner: ctx.grants.is_owner(),
        salon: f.salon,
        plan: f.plan.unwrap_or_default(),
        status: f.status,
        trial_days_left: f
            .trial_ends_at
            .map(|t| ((t - now).whole_hours() + 23).div_euclid(24).max(0)),
        professionals: f.professionals,
        services: f.services,
        clients: f.clients,
        appointments_today: f.appointments_today,
        open_invoices: f.open_invoices,
        messages_failed_24h: f.messages_failed_24h,
        whatsapp_connected: f.whatsapp_number && !ctx.state.messenger.simulated(),
        online_booking: f.online_booking,
        onboarding_pending: STEPS
            .iter()
            .filter(|(k, _)| {
                !done
                    .get(*k)
                    .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false))
            })
            .map(|(_, l)| (*l).to_owned())
            .collect(),
    })
}

fn allowed(ctx: &Ctx) -> ApiResult<()> {
    // Chave de API não conversa; a equipe em sessão de suporte usa o backoffice.
    if ctx.api_key_id.is_some() || ctx.support_staff.is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupportView {
    #[schema(value_type = Option<Object>)]
    pub conversation: Option<Conversation>,
    #[schema(value_type = Vec<Object>)]
    pub messages: Vec<Message>,
    /// Saudação do assistente para a tela aberta.
    pub greeting: String,
    /// Assistente sem IA de verdade (base de ajuda).
    pub simulated: bool,
    pub hours: &'static str,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    #[serde(default)]
    pub page: String,
}

async fn view(ctx: &mut Ctx, page: &str) -> ApiResult<SupportView> {
    let me = ctx.user.id.into_uuid();
    let conversation = repo::current(&mut ctx.tx, me).await?;
    let messages = match &conversation {
        Some(c) => repo::messages(&mut ctx.tx, c.id).await?,
        None => Vec::new(),
    };
    let c = context(ctx, page).await?;
    Ok(SupportView {
        conversation,
        messages,
        greeting: dom::greeting(&c),
        simulated: ctx.state.assistant.simulated(),
        hours: HOURS,
    })
}

#[utoipa::path(get, path = "/api/support", tag = "support", params(PageQuery),
    responses((status = 200, body = SupportView)))]
pub async fn get(mut ctx: Ctx, Query(q): Query<PageQuery>) -> ApiResult<Json<SupportView>> {
    allowed(&ctx)?;
    let page = clean_page(&q.page);
    let v = view(&mut ctx, &page).await?;
    // Abrir a ajuda marca a resposta da equipe como vista.
    if let Some(c) = v.conversation.as_ref().filter(|c| c.unread_user) {
        repo::mark_read(&mut ctx.tx, c.id).await?;
    }
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MessageInput {
    pub body: String,
    #[serde(default)]
    pub page: String,
}

#[utoipa::path(post, path = "/api/support/messages", tag = "support", request_body = MessageInput,
    responses((status = 200, body = SupportView), (status = 400)))]
pub async fn send(mut ctx: Ctx, Json(i): Json<MessageInput>) -> ApiResult<Json<SupportView>> {
    allowed(&ctx)?;
    let body = dom::check_message(&i.body).map_err(|(f, m)| ApiError::invalid(f, m))?;
    let page = clean_page(&i.page);
    let me = ctx.user.id.into_uuid();
    let c = context(&mut ctx, &page).await?;
    let ctx_json = serde_json::to_value(&c).unwrap_or_default();
    let conv = match repo::current(&mut ctx.tx, me).await? {
        Some(x) => x,
        None => {
            let id = repo::create(&mut ctx.tx, me, &page, &ctx_json).await?;
            repo::get(&mut ctx.tx, id)
                .await?
                .ok_or(ApiError::NotFound)?
        }
    };
    let empty = serde_json::json!([]);
    repo::add_message(
        &mut ctx.tx,
        conv.id,
        &NewMessage {
            author: "user",
            staff: None,
            body: &body,
            links: &empty,
        },
    )
    .await?;
    // Com o assistente: ele responde. Com a equipe: a mensagem vai para a fila.
    if conv.status == "bot" {
        let history = repo::messages(&mut ctx.tx, conv.id).await?;
        let turns: Vec<Turn> = history
            .iter()
            .rev()
            .take(20)
            .rev()
            .map(|m| Turn {
                author: &m.author,
                body: &m.body,
            })
            .collect();
        let reply = ctx.state.assistant.reply(&c, &turns).await;
        let (text, links) = match reply {
            Ok(r) => {
                let mut links =
                    serde_json::to_value(&r.links).unwrap_or_else(|_| serde_json::json!([]));
                if r.suggest_handoff
                    && let Some(a) = links.as_array_mut()
                {
                    a.push(
                        serde_json::json!({"label": "Falar com uma pessoa", "href": "#handoff"}),
                    );
                }
                (r.text, links)
            }
            Err(e) => {
                tracing::warn!(error = %e, "assistente de suporte indisponível");
                (
                    "Não consegui responder agora. Toque em \"Falar com uma pessoa\" e a equipe Mayas continua daqui.".to_owned(),
                    serde_json::json!([{"label": "Falar com uma pessoa", "href": "#handoff"}]),
                )
            }
        };
        repo::add_message(
            &mut ctx.tx,
            conv.id,
            &NewMessage {
                author: "assistant",
                staff: None,
                body: &text,
                links: &links,
            },
        )
        .await?;
    }
    let v = view(&mut ctx, &page).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    #[serde(default)]
    pub page: String,
}

#[utoipa::path(post, path = "/api/support/handoff", tag = "support", request_body = PageInput,
    responses((status = 200, body = SupportView)))]
/// Passa para uma pessoa da equipe Mayas (1 clique).
pub async fn handoff(mut ctx: Ctx, Json(i): Json<PageInput>) -> ApiResult<Json<SupportView>> {
    allowed(&ctx)?;
    let page = clean_page(&i.page);
    let me = ctx.user.id.into_uuid();
    let c = context(&mut ctx, &page).await?;
    let ctx_json = serde_json::to_value(&c).unwrap_or_default();
    let conv = match repo::current(&mut ctx.tx, me).await? {
        Some(x) => x,
        None => {
            let id = repo::create(&mut ctx.tx, me, &page, &ctx_json).await?;
            repo::get(&mut ctx.tx, id)
                .await?
                .ok_or(ApiError::NotFound)?
        }
    };
    if conv.status == "bot" {
        repo::hand_off(&mut ctx.tx, conv.id, &page, &ctx_json).await?;
        let text = format!(
            "Pronto, chamei a equipe Mayas. Atendimento de {HOURS}. A resposta chega aqui e no sino de notificações; pode continuar escrevendo."
        );
        let empty = serde_json::json!([]);
        repo::add_message(
            &mut ctx.tx,
            conv.id,
            &NewMessage {
                author: "system",
                staff: None,
                body: &text,
                links: &empty,
            },
        )
        .await?;
        ctx.audit(
            "support.handoff",
            "support_conversation",
            Some(conv.id),
            NONE,
            Some(&serde_json::json!({"page": page})),
        )
        .await?;
    }
    let v = view(&mut ctx, &page).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(post, path = "/api/support/close", tag = "support",
    responses((status = 204)))]
/// Encerra a conversa (a próxima pergunta começa uma nova).
pub async fn close(mut ctx: Ctx) -> ApiResult<StatusCode> {
    allowed(&ctx)?;
    let me = ctx.user.id.into_uuid();
    if let Some(c) = repo::current(&mut ctx.tx, me).await? {
        repo::close(&mut ctx.tx, c.id).await?;
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Resposta da equipe Mayas (chamado pelo backoffice, na transação do salão).
pub async fn staff_reply(
    tx: &mut mayas_db::TenantTx,
    conv: &Conversation,
    staff: (uuid::Uuid, &str),
    body: &str,
) -> ApiResult<()> {
    let empty = serde_json::json!([]);
    repo::add_message(
        tx,
        conv.id,
        &NewMessage {
            author: "staff",
            staff: Some(staff),
            body,
            links: &empty,
        },
    )
    .await?;
    repo::staff_took(tx, conv.id, staff.0).await?;
    let first = staff.1.split(' ').next().unwrap_or(staff.1);
    let preview: String = body.chars().take(140).collect();
    notifications::push(
        tx,
        conv.user_id,
        "support.reply",
        &format!("{first}, do suporte Mayas, respondeu"),
        &preview,
        Some("/agenda?ajuda=1"),
    )
    .await?;
    Ok(())
}

/// Para o selo no botão de ajuda.
pub(crate) async fn unread_for(ctx: &mut Ctx) -> ApiResult<bool> {
    let me = ctx.user.id.into_uuid();
    Ok(repo::unread_for(&mut ctx.tx, me).await?)
}
