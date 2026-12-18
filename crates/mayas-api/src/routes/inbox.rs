//! Caixa de entrada compartilhada do WhatsApp (MK-07).
//!
//! As mensagens chegam pelo webhook da Cloud API (mesmo endereço dos avisos
//! de status, ver `automations::whatsapp_status`) e, sem provedor real, pelo
//! botão "Simular mensagem" da tela. Quem tem Marketing vê as conversas
//! (sem "ver todos", só as suas e as sem dono); responder, atribuir e
//! encerrar exige também editar clientes.

use mayas_db::TenantTx;
use mayas_db::repo::inbox::{
    self as repo, Conversation, Inbound, ListFilter, QuickReply, ThreadMessage,
};
use mayas_db::repo::{tenants, users};
use mayas_domain::access::{Action, Module};
use mayas_domain::inbox as dom;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

fn restrict(ctx: &Ctx) -> Option<Uuid> {
    (!ctx.can(Module::Marketing, Action::ViewAll)).then(|| ctx.user.id.into_uuid())
}

pub(crate) fn require_reply(ctx: &Ctx) -> ApiResult<()> {
    ctx.require(Module::Marketing, Action::Access)?;
    ctx.require(Module::Clients, Action::Edit)
}

pub(crate) async fn load(ctx: &mut Ctx, id: Uuid) -> ApiResult<Conversation> {
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if let Some(me) = restrict(ctx)
        && c.assigned_to.is_some_and(|a| a != me)
    {
        return Err(ApiError::NotFound);
    }
    Ok(c)
}

/// Conversas não lidas para o menu (0 sem acesso ao Marketing).
pub(crate) async fn unread_for(ctx: &mut Ctx) -> ApiResult<i64> {
    if !ctx.can(Module::Marketing, Action::Access) {
        return Ok(0);
    }
    let r = restrict(ctx);
    Ok(repo::unread_total(&mut ctx.tx, r).await?)
}

// ---- Lista ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct InboxQuery {
    /// open (padrão) ou closed.
    pub status: Option<String>,
    /// mine, unassigned ou unread.
    pub only: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Agent {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InboxList {
    pub items: Vec<Conversation>,
    pub unread: i64,
    /// Sem provedor real: nada sai nem chega de verdade.
    pub simulated: bool,
    /// Id do número do WhatsApp Business configurado.
    pub phone_number_id: Option<String>,
    pub can_reply: bool,
    pub can_view_all: bool,
    pub can_manage: bool,
    /// Pessoas para quem dá para passar a conversa.
    pub agents: Vec<Agent>,
}

#[utoipa::path(get, path = "/api/inbox", tag = "marketing", params(InboxQuery),
    responses((status = 200, body = InboxList)))]
pub async fn list(mut ctx: Ctx, Query(q): Query<InboxQuery>) -> ApiResult<Json<InboxList>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let status = match q.status.as_deref() {
        None | Some("open") => "open",
        Some("closed") => "closed",
        _ => return Err(ApiError::invalid("status", "Use open ou closed.")),
    };
    let only = match q.only.as_deref() {
        None | Some("") => None,
        Some(o @ ("mine" | "unassigned" | "unread")) => Some(o),
        _ => return Err(ApiError::invalid("only", "Filtro inválido.")),
    };
    let me = ctx.user.id.into_uuid();
    let restrict_to = restrict(&ctx);
    let items = repo::list(
        &mut ctx.tx,
        &ListFilter {
            status,
            only,
            search: q.q.as_deref(),
            restrict_to,
            me,
        },
    )
    .await?;
    let unread = repo::unread_total(&mut ctx.tx, restrict_to).await?;
    let phone_number_id = repo::number(&mut ctx.tx).await?;
    let agents = users::list(&mut ctx.tx)
        .await?
        .into_iter()
        .filter(|u| u.active)
        .map(|u| Agent {
            id: u.id.into_uuid(),
            name: u.full_name,
        })
        .collect();
    let out = InboxList {
        items,
        unread,
        simulated: ctx.state.messenger.simulated(),
        phone_number_id,
        can_reply: ctx.can(Module::Clients, Action::Edit),
        can_view_all: restrict_to.is_none(),
        can_manage: ctx.can(Module::Marketing, Action::Edit),
        agents,
    };
    ctx.commit().await?;
    Ok(Json(out))
}

// ---- Conversa ----

#[derive(Debug, Serialize, ToSchema)]
pub struct QuickRendered {
    pub id: Uuid,
    pub shortcut: String,
    pub title: String,
    /// Texto com as variáveis desta conversa já preenchidas.
    pub text: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationDetail {
    pub conversation: Conversation,
    pub messages: Vec<ThreadMessage>,
    /// Segundos que restam para responder com texto livre (0 = fechado).
    pub window_left_secs: i64,
    pub quick_replies: Vec<QuickRendered>,
    /// Assistente do WhatsApp nesta conversa (vazio = desligado).
    pub assistant: Option<super::concierge::PauseState>,
}

async fn detail(ctx: &mut Ctx, c: Conversation) -> ApiResult<ConversationDetail> {
    let messages = repo::thread(&mut ctx.tx, c.id, &c.phone).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let window_left_secs = dom::window_left(c.last_inbound_at.map(|t| t.unix_timestamp()), now);
    let vars = vars(ctx, &c).await?;
    let quick_replies = ensure_quick(&mut ctx.tx)
        .await?
        .into_iter()
        .filter(|q| q.active)
        .map(|q| QuickRendered {
            id: q.id,
            text: dom::render(&q.body, &vars),
            shortcut: q.shortcut,
            title: q.title,
        })
        .collect();
    let assistant = super::concierge::conversation_state(&mut ctx.tx, &c).await?;
    Ok(ConversationDetail {
        conversation: c,
        messages,
        window_left_secs,
        quick_replies,
        assistant,
    })
}

async fn vars(ctx: &mut Ctx, c: &Conversation) -> ApiResult<dom::Vars> {
    let company = tenants::company(&mut ctx.tx).await?;
    let (_, _, address, _) = super::partners::salon(&mut ctx.tx).await?;
    let mut v = dom::Vars::new();
    let name = c
        .client_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| c.contact_name.clone());
    v.insert(
        "primeiro_nome",
        name.split_whitespace().next().unwrap_or("").to_owned(),
    );
    v.insert("cliente", name);
    v.insert(
        "link_agendar",
        format!(
            "https://{}/s/{}",
            ctx.state.config.public_domain, company.slug
        ),
    );
    v.insert("salao", company.settings.name);
    v.insert("endereco_salao", address);
    v.insert(
        "atendente",
        ctx.user
            .full_name
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned(),
    );
    Ok(v)
}

#[utoipa::path(get, path = "/api/inbox/{id}", tag = "marketing",
    responses((status = 200, body = ConversationDetail), (status = 404)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ConversationDetail>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let c = load(&mut ctx, id).await?;
    if c.unread > 0 {
        repo::mark_read(&mut ctx.tx, id).await?;
    }
    let mut d = detail(&mut ctx, c).await?;
    d.conversation.unread = 0;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReplyInput {
    pub body: String,
    /// Resposta rápida usada (só para a auditoria).
    pub quick_reply_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/inbox/{id}/reply", tag = "marketing", request_body = ReplyInput,
    responses((status = 200, body = ConversationDetail), (status = 400), (status = 409)))]
pub async fn reply(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ReplyInput>,
) -> ApiResult<Json<ConversationDetail>> {
    require_reply(&ctx)?;
    load(&mut ctx, id).await?;
    repo::lock(&mut ctx.tx, id).await?;
    let c = load(&mut ctx, id).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let body = dom::check_reply(&i.body, c.last_inbound_at.map(|t| t.unix_timestamp()), now)
        .map_err(|e| match e {
            dom::InboxError::Empty | dom::InboxError::TooLong => {
                ApiError::invalid("body", e.to_string())
            }
            _ => ApiError::rule(e.to_string()),
        })?;
    let me = ctx.user.id.into_uuid();
    let msg = repo::reply(&mut ctx.tx, &c, &body, &dom::preview(&body), me).await?;
    ctx.audit(
        "conversation.replied",
        "conversation",
        Some(id),
        NONE,
        Some(&serde_json::json!({
            "message_id": msg, "chars": body.chars().count(), "quick_reply_id": i.quick_reply_id
        })),
    )
    .await?;
    let c = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, c).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AssignInput {
    /// Pessoa da equipe; vazio tira o dono.
    pub user_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/inbox/{id}/assign", tag = "marketing", request_body = AssignInput,
    responses((status = 200, body = ConversationDetail)))]
pub async fn assign(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<AssignInput>,
) -> ApiResult<Json<ConversationDetail>> {
    require_reply(&ctx)?;
    let c = load(&mut ctx, id).await?;
    if let Some(u) = i.user_id {
        let ok = users::list(&mut ctx.tx)
            .await?
            .iter()
            .any(|x| x.id.into_uuid() == u && x.active);
        if !ok {
            return Err(ApiError::invalid("user_id", "Pessoa não encontrada."));
        }
        // Sem "ver todos", só dá para pegar a conversa para si.
        if restrict(&ctx).is_some_and(|me| me != u) {
            return Err(ApiError::Forbidden);
        }
    }
    repo::assign(&mut ctx.tx, id, i.user_id).await?;
    ctx.audit(
        "conversation.assigned",
        "conversation",
        Some(id),
        Some(&serde_json::json!({"user_id": c.assigned_to})),
        Some(&serde_json::json!({"user_id": i.user_id})),
    )
    .await?;
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let d = detail(&mut ctx, c).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

async fn set_status(mut ctx: Ctx, id: Uuid, status: &str) -> ApiResult<Json<ConversationDetail>> {
    require_reply(&ctx)?;
    let c = load(&mut ctx, id).await?;
    if c.status == status {
        return Err(ApiError::rule(if status == "closed" {
            "Esta conversa já está encerrada."
        } else {
            "Esta conversa já está aberta."
        }));
    }
    repo::set_status(&mut ctx.tx, id, status).await?;
    ctx.audit(
        if status == "closed" {
            "conversation.closed"
        } else {
            "conversation.reopened"
        },
        "conversation",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    let c = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, c).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/inbox/{id}/close", tag = "marketing",
    responses((status = 200, body = ConversationDetail)))]
pub async fn close(ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ConversationDetail>> {
    set_status(ctx, id, "closed").await
}

#[utoipa::path(post, path = "/api/inbox/{id}/reopen", tag = "marketing",
    responses((status = 200, body = ConversationDetail)))]
pub async fn reopen(ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ConversationDetail>> {
    set_status(ctx, id, "open").await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkInput {
    pub client_id: Option<Uuid>,
}

/// Liga a conversa a um cadastro (número desconhecido ou cliente errada).
#[utoipa::path(post, path = "/api/inbox/{id}/client", tag = "marketing", request_body = LinkInput,
    responses((status = 200, body = ConversationDetail)))]
pub async fn link_client(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<LinkInput>,
) -> ApiResult<Json<ConversationDetail>> {
    require_reply(&ctx)?;
    let c = load(&mut ctx, id).await?;
    if let Some(cid) = i.client_id {
        let found: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM clients WHERE id = $1 AND deleted_at IS NULL AND anonymized_at IS NULL",
        )
        .bind(cid)
        .fetch_optional(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
        if found.is_none() {
            return Err(ApiError::invalid("client_id", "Cliente não encontrada."));
        }
    }
    repo::link_client(&mut ctx.tx, id, i.client_id).await?;
    ctx.audit(
        "conversation.client_linked",
        "conversation",
        Some(id),
        Some(&serde_json::json!({"client_id": c.client_id})),
        Some(&serde_json::json!({"client_id": i.client_id})),
    )
    .await?;
    let c = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, c).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Recebimento ----

/// Uma mensagem tirada do webhook (ou simulada).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub phone_number_id: String,
    /// Telefone de quem mandou, em E.164.
    pub from: String,
    pub name: String,
    pub provider_id: String,
    pub kind: String,
    pub body: String,
    pub timestamp: Option<i64>,
}

/// Telefone do WhatsApp (só dígitos, com DDI) para E.164.
#[must_use]
pub fn wa_phone(digits: &str) -> String {
    mayas_domain::br::normalize_phone(digits).unwrap_or_else(|| {
        format!(
            "+{}",
            digits
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        )
    })
}

/// Lê `entry[].changes[].value.messages[]` (formato da Meta).
#[must_use]
pub fn parse_messages(body: &[u8]) -> Vec<Incoming> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let empty = Vec::new();
    let mut out = Vec::new();
    for e in v["entry"].as_array().unwrap_or(&empty) {
        for c in e["changes"].as_array().unwrap_or(&empty) {
            let value = &c["value"];
            let Some(number) = value["metadata"]["phone_number_id"].as_str() else {
                continue;
            };
            let contacts = value["contacts"].as_array().unwrap_or(&empty);
            for m in value["messages"].as_array().unwrap_or(&empty) {
                let (Some(from), Some(id)) = (m["from"].as_str(), m["id"].as_str()) else {
                    continue;
                };
                let kind = m["type"].as_str().unwrap_or("text").to_owned();
                let text = match kind.as_str() {
                    "text" => m["text"]["body"].as_str(),
                    "button" => m["button"]["text"].as_str(),
                    "interactive" => m["interactive"]["button_reply"]["title"]
                        .as_str()
                        .or_else(|| m["interactive"]["list_reply"]["title"].as_str()),
                    k => m[k]["caption"].as_str(),
                };
                let body = match text.map(str::trim).filter(|s| !s.is_empty()) {
                    Some(t) if matches!(kind.as_str(), "text" | "button" | "interactive") => {
                        t.to_owned()
                    }
                    Some(t) => format!("{}: {t}", dom::media_label(&kind)),
                    None => dom::media_label(&kind).to_owned(),
                };
                let name = contacts
                    .iter()
                    .find(|c| c["wa_id"].as_str() == Some(from))
                    .or_else(|| contacts.first())
                    .and_then(|c| c["profile"]["name"].as_str())
                    .unwrap_or("")
                    .to_owned();
                out.push(Incoming {
                    phone_number_id: number.to_owned(),
                    from: wa_phone(from),
                    name,
                    provider_id: id.to_owned(),
                    kind: if matches!(kind.as_str(), "button" | "interactive") {
                        "text".into()
                    } else {
                        kind
                    },
                    body,
                    timestamp: m["timestamp"].as_str().and_then(|t| t.parse().ok()),
                });
            }
        }
    }
    out
}

/// Grava a mensagem no salão. Devolve `false` se já tinha chegado.
pub async fn store(tx: &mut TenantTx, m: &Incoming) -> ApiResult<bool> {
    let now = OffsetDateTime::now_utc();
    let at = m
        .timestamp
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
        .filter(|t| *t <= now)
        .unwrap_or(now);
    let body: String = m.body.chars().take(4000).collect();
    let name: String = m.name.trim().chars().take(80).collect();
    Ok(repo::receive(
        tx,
        &Inbound {
            phone: &m.from,
            contact_name: &name,
            provider_id: &m.provider_id,
            kind: &m.kind,
            body: &body,
            preview: &dom::preview(&body),
            received_at: at,
        },
    )
    .await?
    .is_some())
}

/// Mensagens do webhook: acha o salão pelo número e grava. Devolve quantas entraram.
pub async fn ingest(state: &crate::AppState, msgs: &[Incoming]) -> ApiResult<usize> {
    let pool = &state.pool;
    let mut n = 0;
    for m in msgs {
        let Some(tenant) = repo::tenant_by_number(pool, &m.phone_number_id).await? else {
            continue;
        };
        let mut tx = TenantTx::begin(pool, tenant.into()).await?;
        if store(&mut tx, m).await? {
            n += 1;
            if m.kind == "text" {
                super::concierge::handle(state, &mut tx, &m.from, &m.body).await?;
            }
        }
        tx.commit().await?;
    }
    Ok(n)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SimulateInput {
    pub phone: String,
    #[serde(default)]
    pub name: String,
    pub body: String,
}

/// Sem provedor real: simula uma mensagem da cliente para testar a caixa.
#[utoipa::path(post, path = "/api/inbox/simulate", tag = "marketing", request_body = SimulateInput,
    responses((status = 200, body = Conversation), (status = 404)))]
pub async fn simulate(mut ctx: Ctx, Json(i): Json<SimulateInput>) -> ApiResult<Json<Conversation>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    if !ctx.state.messenger.simulated() {
        return Err(ApiError::NotFound);
    }
    let phone = mayas_domain::br::normalize_phone(&i.phone)
        .ok_or_else(|| ApiError::invalid("phone", "Celular inválido."))?;
    if i.body.trim().is_empty() {
        return Err(ApiError::invalid("body", "Escreva a mensagem."));
    }
    let m = Incoming {
        phone_number_id: String::new(),
        from: phone.clone(),
        name: i.name,
        provider_id: format!("sim.{}", Uuid::now_v7()),
        kind: "text".into(),
        body: i.body.trim().to_owned(),
        timestamp: None,
    };
    if store(&mut ctx.tx, &m).await? {
        let state = ctx.state.clone();
        super::concierge::handle(&state, &mut ctx.tx, &m.from, &m.body).await?;
    }
    let id: Uuid = sqlx::query_scalar("SELECT id FROM conversations WHERE phone = $1")
        .bind(&phone)
        .fetch_one(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    ctx.audit(
        "conversation.simulated",
        "conversation",
        Some(id),
        NONE,
        Some(&serde_json::json!({"phone": phone})),
    )
    .await?;
    let c = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(c))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InboxSettings {
    /// Id do número na Cloud API da Meta; vazio desliga o recebimento.
    pub phone_number_id: Option<String>,
}

#[utoipa::path(put, path = "/api/inbox/settings", tag = "marketing", request_body = InboxSettings,
    responses((status = 200), (status = 409)))]
pub async fn settings(
    mut ctx: Ctx,
    Json(i): Json<InboxSettings>,
) -> ApiResult<Json<serde_json::Value>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    ctx.require(Module::Settings, Action::Edit)?;
    let n = i
        .phone_number_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(n) = n
        && (n.len() > 30 || !n.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(ApiError::invalid(
            "phone_number_id",
            "O id do número tem só dígitos (veja no painel da Meta, em WhatsApp > Configuração da API).",
        ));
    }
    let before = repo::number(&mut ctx.tx).await?;
    if !repo::set_number(&mut ctx.tx, n).await? {
        return Err(ApiError::rule("Este número já está ligado a outro salão."));
    }
    ctx.audit(
        "inbox.settings",
        "tenant",
        None,
        Some(&serde_json::json!({"phone_number_id": before})),
        Some(&serde_json::json!({"phone_number_id": n})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(serde_json::json!({"phone_number_id": n})))
}

// ---- Respostas rápidas ----

/// Lista; na primeira leitura cria as respostas prontas.
async fn ensure_quick(tx: &mut TenantTx) -> ApiResult<Vec<QuickReply>> {
    if repo::claim_seed(tx).await? {
        for q in dom::starters() {
            if !repo::shortcut_taken(tx, &q.shortcut, None).await? {
                repo::insert_quick(tx, &q.shortcut, &q.title, &q.body).await?;
            }
        }
    }
    Ok(repo::quick_replies(tx).await?)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QuickList {
    pub items: Vec<QuickReply>,
    /// Variáveis aceitas: [nome, descrição].
    pub variables: Vec<(String, String)>,
}

#[utoipa::path(get, path = "/api/quick-replies", tag = "marketing",
    responses((status = 200, body = QuickList)))]
pub async fn quick_list(mut ctx: Ctx) -> ApiResult<Json<QuickList>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let items = ensure_quick(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(QuickList {
        items,
        variables: dom::VARIABLES
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct QuickInput {
    pub shortcut: String,
    pub title: String,
    pub body: String,
    #[serde(default = "yes")]
    pub active: bool,
    pub version: Option<i64>,
}

const fn yes() -> bool {
    true
}

fn quick_err(e: dom::QuickError) -> ApiError {
    ApiError::invalid(e.field, e.message)
}

#[utoipa::path(post, path = "/api/quick-replies", tag = "marketing", request_body = QuickInput,
    responses((status = 201, body = QuickReply), (status = 400)))]
pub async fn quick_create(
    mut ctx: Ctx,
    Json(i): Json<QuickInput>,
) -> ApiResult<(axum::http::StatusCode, Json<QuickReply>)> {
    ctx.require(Module::Marketing, Action::Edit)?;
    ensure_quick(&mut ctx.tx).await?;
    let q = dom::check_quick(&i.shortcut, &i.title, &i.body).map_err(quick_err)?;
    if repo::shortcut_taken(&mut ctx.tx, &q.shortcut, None).await? {
        return Err(ApiError::invalid(
            "shortcut",
            format!("Já existe uma resposta com o atalho /{}.", q.shortcut),
        ));
    }
    let id = repo::insert_quick(&mut ctx.tx, &q.shortcut, &q.title, &q.body).await?;
    ctx.audit(
        "quick_reply.created",
        "quick_reply",
        Some(id),
        NONE,
        Some(&serde_json::json!({"shortcut": q.shortcut, "title": q.title})),
    )
    .await?;
    let r = repo::quick_reply(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok((axum::http::StatusCode::CREATED, Json(r)))
}

#[utoipa::path(put, path = "/api/quick-replies/{id}", tag = "marketing", request_body = QuickInput,
    responses((status = 200, body = QuickReply), (status = 400), (status = 409)))]
pub async fn quick_update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<QuickInput>,
) -> ApiResult<Json<QuickReply>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let cur = repo::quick_reply(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if i.version.is_some_and(|v| v != cur.version) {
        return Err(ApiError::Conflict);
    }
    let q = dom::check_quick(&i.shortcut, &i.title, &i.body).map_err(quick_err)?;
    if i.active && repo::shortcut_taken(&mut ctx.tx, &q.shortcut, Some(id)).await? {
        return Err(ApiError::invalid(
            "shortcut",
            format!("Já existe uma resposta com o atalho /{}.", q.shortcut),
        ));
    }
    repo::update_quick(&mut ctx.tx, id, &q.shortcut, &q.title, &q.body, i.active).await?;
    let action = match (cur.active, i.active) {
        (true, false) => "quick_reply.archived",
        (false, true) => "quick_reply.restored",
        _ => "quick_reply.updated",
    };
    ctx.audit(
        action,
        "quick_reply",
        Some(id),
        Some(&serde_json::json!({"shortcut": cur.shortcut, "title": cur.title, "body": cur.body})),
        Some(&serde_json::json!({"shortcut": q.shortcut, "title": q.title, "body": q.body})),
    )
    .await?;
    let r = repo::quick_reply(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_mensagens_no_formato_da_meta() {
        let body = r#"{"object":"whatsapp_business_account","entry":[{"changes":[{"value":{
            "metadata":{"phone_number_id":"1098"},
            "contacts":[{"wa_id":"5511987654321","profile":{"name":"Bia"}}],
            "messages":[
              {"from":"5511987654321","id":"wamid.1","timestamp":"1700000000","type":"text","text":{"body":"Oi, tem horário?"}},
              {"from":"5511987654321","id":"wamid.2","type":"image","image":{"caption":"assim"}},
              {"from":"5511987654321","id":"wamid.3","type":"audio","audio":{}},
              {"from":"447700900123","id":"wamid.4","type":"interactive","interactive":{"button_reply":{"title":"Confirmar"}}},
              {"id":"sem-remetente"}
            ]}}]}]}"#;
        let m = parse_messages(body.as_bytes());
        assert_eq!(m.len(), 4);
        assert_eq!(m[0].from, "+5511987654321");
        assert_eq!(m[0].name, "Bia");
        assert_eq!(m[0].body, "Oi, tem horário?");
        assert_eq!(m[0].timestamp, Some(1_700_000_000));
        assert_eq!(m[1].body, "📷 Foto: assim");
        assert_eq!(m[1].kind, "image");
        assert_eq!(m[2].body, "🎤 Áudio");
        assert_eq!(m[3].from, "+447700900123");
        assert_eq!(m[3].body, "Confirmar");
        assert_eq!(m[3].kind, "text");
        assert!(parse_messages(b"{}").is_empty());
    }
}
