//! Backoffice da equipe Mayas (seção 4.5): salões, planos, faturas, uso,
//! saúde das mensagens, feature flags, incidentes da página de status e
//! acesso de suporte (só com autorização do dono, registrado nos dois logs).
//!
//! A equipe entra com conta própria (`staff_users`), cookie `mayas_staff`
//! separado do app. Leitura de dados dos salões passa por [`StaffRead`]
//! (somente leitura); nada aqui escreve em tabela de salão, exceto o
//! registro de auditoria da sessão de suporte.

use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mayas_db::repo::ops::{self as repo, Staff};
use mayas_db::repo::{audit, sessions};
use mayas_db::{StaffRead, TenantTx};
use mayas_domain::ops::{self as dom, IMPACTS, INCIDENT_STATUS, SUPPORT_SESSION_HOURS};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{self, new_token, token_hash};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

pub const COOKIE: &str = "mayas_staff";
const SESSION_HOURS: i64 = 12;

/// Membro da equipe autenticado.
pub struct StaffCtx {
    pub staff: Staff,
    pub state: AppState,
}

impl StaffCtx {
    fn admin(&self) -> ApiResult<()> {
        if self.staff.role == "admin" {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    async fn log(
        &self,
        action: &str,
        tenant: Option<Uuid>,
        detail: serde_json::Value,
    ) -> ApiResult<()> {
        repo::staff_log(&self.state.pool, self.staff.id, action, tenant, &detail).await?;
        Ok(())
    }
}

fn staff_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
        .filter(|v| !v.is_empty())
}

impl FromRequestParts<AppState> for StaffCtx {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = staff_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let staff = repo::resolve_staff_session(&state.pool, &token_hash(&token))
            .await?
            .ok_or(ApiError::Unauthorized)?;
        Ok(Self {
            staff,
            state: state.clone(),
        })
    }
}

fn cookie(token: &str, secure: bool, max_age: i64) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

// ---------------------------------------------------------------- login

#[derive(Debug, Deserialize)]
pub struct LoginInput {
    pub email: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(i): Json<LoginInput>,
) -> ApiResult<Response> {
    let email = i.email.trim().to_lowercase();
    let ip = auth::client_ip(&headers).unwrap_or_default();
    let keys = [format!("staff-e:{email}"), format!("staff-i:{ip}")];
    if keys.iter().any(|k| state.login_limiter.is_blocked(k)) {
        return Err(ApiError::TooManyRequests);
    }
    let found = repo::staff_by_email(&state.pool, &email).await?;
    let ok = match &found {
        Some(s) => s.active && auth::verify_password(&i.password, &s.password_hash),
        None => {
            auth::dummy_verify(&i.password);
            false
        }
    };
    let Some(s) = found.filter(|_| ok) else {
        for k in &keys {
            state.login_limiter.fail(k);
        }
        return Err(ApiError::invalid("password", "E-mail ou senha incorretos."));
    };
    for k in &keys {
        state.login_limiter.reset(k);
    }
    let token = new_token()?;
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    repo::create_staff_session(
        &state.pool,
        s.id,
        &token_hash(&token),
        Some(&ip),
        ua,
        SESSION_HOURS,
    )
    .await?;
    repo::staff_log(
        &state.pool,
        s.id,
        "staff.login",
        None,
        &serde_json::json!({"ip": ip}),
    )
    .await?;
    let me = repo::staff(&state.pool, s.id)
        .await?
        .ok_or(ApiError::Internal)?;
    let mut resp = (StatusCode::OK, axum::Json(me)).into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        cookie(&token, state.config.cookie_secure, SESSION_HOURS * 3600),
    );
    Ok(resp)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(t) = staff_token(&headers) {
        repo::revoke_staff_session(&state.pool, &token_hash(&t)).await?;
    }
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        cookie("", state.config.cookie_secure, 0),
    );
    Ok(resp)
}

pub async fn me(s: StaffCtx) -> Json<Staff> {
    Json(s.staff)
}

// ---------------------------------------------------------------- painel

#[derive(Debug, Serialize)]
pub struct OverviewView {
    pub overview: repo::Overview,
    pub messages_24h: Vec<repo::MessageHealth>,
    pub failing: Vec<repo::FailingTenant>,
    pub open_incidents: usize,
}

pub async fn overview(s: StaffCtx) -> ApiResult<Json<OverviewView>> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let overview = repo::overview(&mut r).await?;
    let messages_24h = repo::message_health(&mut r, 24).await?;
    let failing = repo::failing_tenants(&mut r, 24).await?;
    r.finish().await?;
    let open_incidents = repo::incidents(&s.state.pool, 0)
        .await?
        .iter()
        .filter(|i| i.resolved_at.is_none())
        .count();
    Ok(Json(OverviewView {
        overview,
        messages_24h,
        failing,
        open_incidents,
    }))
}

// ---------------------------------------------------------------- métricas

#[derive(Debug, Serialize)]
pub struct MonthView {
    #[serde(flatten)]
    pub m: mayas_db::repo::metrics::MonthRevenue,
    /// Cancelados no mês sobre pagantes no início do mês.
    pub churn_bp: i64,
    /// Receita perdida sobre a receita do início do mês.
    pub revenue_churn_bp: i64,
}

#[derive(Debug, Serialize)]
pub struct CohortView {
    #[serde(flatten)]
    pub c: mayas_db::repo::metrics::Cohort,
    pub activation_bp: i64,
    pub conversion_bp: i64,
}

#[derive(Debug, Serialize)]
pub struct ModuleView {
    pub module: String,
    pub name: &'static str,
    pub tenants: i64,
    pub events: i64,
    /// Salões que usaram sobre os salões com algum uso no período.
    pub adoption_bp: i64,
}

#[derive(Debug, Serialize)]
pub struct MetricsView {
    pub months: Vec<MonthView>,
    pub cohorts: Vec<CohortView>,
    pub nps: mayas_domain::metrics::Nps,
    pub nps_comments: Vec<mayas_db::repo::metrics::NpsAnswer>,
    pub active_tenants_30d: i64,
    pub modules: Vec<ModuleView>,
}

/// MRR, churn, ativação, NPS e uso por módulo (seção 4.5, V1.5).
pub async fn metrics(s: StaffCtx) -> ApiResult<Json<MetricsView>> {
    use mayas_db::repo::metrics as m;
    use mayas_domain::metrics as dm;
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let revenue = m::revenue(&mut r).await?;
    let cohorts = m::cohorts(&mut r).await?;
    let answers = m::nps_answers(&mut r, 90).await?;
    let usage = m::module_usage(&mut r, 30).await?;
    r.finish().await?;
    // Salões com qualquer uso no período (base da adoção).
    let active = usage
        .iter()
        .find(|u| u.module == "*")
        .map_or(0, |u| u.tenants);
    let mut months = Vec::with_capacity(revenue.len());
    let mut prev_mrr = 0;
    for x in revenue {
        months.push(MonthView {
            churn_bp: dm::ratio_bp(x.churned, x.paying_start),
            revenue_churn_bp: dm::ratio_bp(x.churned_cents, prev_mrr),
            m: x,
        });
        prev_mrr = months.last().map_or(0, |v| v.m.mrr_cents);
    }
    let scores: Vec<i32> = answers.iter().map(|a| a.score).collect();
    let mut comments: Vec<_> = answers
        .into_iter()
        .filter(|a| !a.comment.is_empty())
        .collect();
    comments.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    comments.truncate(30);
    let mut modules: Vec<ModuleView> = dm::MODULES
        .iter()
        .map(|(k, name)| {
            let u = usage.iter().find(|u| u.module == *k);
            let tenants = u.map_or(0, |u| u.tenants);
            ModuleView {
                module: (*k).to_owned(),
                name,
                tenants,
                events: u.map_or(0, |u| u.events),
                adoption_bp: dm::ratio_bp(tenants, active),
            }
        })
        .collect();
    modules.sort_by(|a, b| b.tenants.cmp(&a.tenants).then(b.events.cmp(&a.events)));
    Ok(Json(MetricsView {
        months,
        cohorts: cohorts
            .into_iter()
            .map(|c| CohortView {
                activation_bp: dm::ratio_bp(c.activated, c.signups),
                conversion_bp: dm::ratio_bp(c.paid, c.signups),
                c,
            })
            .collect(),
        nps: dm::nps(&scores),
        nps_comments: comments,
        active_tenants_30d: active,
        modules,
    }))
}

#[derive(Debug, Deserialize)]
pub struct TenantFilter {
    pub q: Option<String>,
    pub status: Option<String>,
}

pub async fn tenants(
    s: StaffCtx,
    Query(f): Query<TenantFilter>,
) -> ApiResult<Json<Vec<repo::TenantRow>>> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let list = repo::tenants(
        &mut r,
        f.q.as_deref(),
        f.status.as_deref().filter(|x| !x.is_empty()),
    )
    .await?;
    r.finish().await?;
    Ok(Json(list))
}

#[derive(Debug, Serialize)]
pub struct FlagState {
    pub key: String,
    pub description: String,
    /// Resultado para este salão.
    pub on: bool,
    /// Ajuste só deste salão (`None` = segue a regra geral).
    pub tenant_override: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct TenantDetail {
    pub tenant: repo::TenantRow,
    pub usage: repo::Usage,
    pub invoices: Vec<repo::InvoiceRow>,
    pub flags: Vec<FlagState>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub support_until: Option<time::OffsetDateTime>,
    pub log: Vec<repo::StaffEvent>,
}

pub async fn tenant(s: StaffCtx, Path(id): Path<Uuid>) -> ApiResult<Json<TenantDetail>> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let tenant = repo::tenants(&mut r, None, None)
        .await?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(ApiError::NotFound)?;
    let usage = repo::usage(&mut r, id).await?;
    let invoices = repo::invoices(&mut r, Some(id), None).await?;
    let support_until = repo::active_grant(&mut r, id).await?;
    r.finish().await?;
    let plan = tenant.plan.clone().unwrap_or_else(|| "equipe".into());
    let flags = repo::flags_for(&s.state.pool, id)
        .await?
        .into_iter()
        .map(|(f, o)| FlagState {
            on: dom::flag_enabled(f.enabled, &f.plans, f.rollout_pct, &f.key, id, &plan, o),
            key: f.key,
            description: f.description,
            tenant_override: o,
        })
        .collect();
    let log = repo::staff_events(&s.state.pool, Some(id), 30).await?;
    s.log("tenant.viewed", Some(id), serde_json::json!({}))
        .await?;
    Ok(Json(TenantDetail {
        tenant,
        usage,
        invoices,
        flags,
        support_until,
        log,
    }))
}

#[derive(Debug, Deserialize)]
pub struct OverrideInput {
    /// `true`/`false` força; `null` volta para a regra geral.
    pub enabled: Option<bool>,
}

pub async fn set_tenant_flag(
    s: StaffCtx,
    Path((id, key)): Path<(Uuid, String)>,
    Json(i): Json<OverrideInput>,
) -> ApiResult<StatusCode> {
    s.admin()?;
    if !repo::flags(&s.state.pool)
        .await?
        .iter()
        .any(|f| f.key == key)
    {
        return Err(ApiError::NotFound);
    }
    repo::set_override(&s.state.pool, id, &key, i.enabled, s.staff.id).await?;
    s.log(
        "flag.tenant_set",
        Some(id),
        serde_json::json!({"key": key, "enabled": i.enabled}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Abre o app na conta do dono, em modo suporte. Exige autorização vigente
/// do dono; a sessão dura no máximo 2 h (e nunca passa do prazo dado).
pub async fn support_session(s: StaffCtx, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let until = repo::active_grant(&mut r, id).await?;
    let owner = repo::owner_of(&mut r, id).await?;
    r.finish().await?;
    let Some(until) = until else {
        return Err(ApiError::rule(
            "O dono do salão ainda não autorizou o acesso do suporte (Configurações › Senha e aparelhos).",
        ));
    };
    let owner = owner.ok_or(ApiError::NotFound)?;
    let expires =
        until.min(time::OffsetDateTime::now_utc() + time::Duration::hours(SUPPORT_SESSION_HOURS));
    let token = new_token()?;
    repo::create_support_session(
        &s.state.pool,
        id,
        owner,
        s.staff.id,
        &token_hash(&token),
        expires,
    )
    .await?;
    // Fica também no log do salão, que o dono vê na auditoria.
    let mut tx = TenantTx::begin(&s.state.pool, id.into()).await?;
    sessions::act_as_staff(&mut tx, s.staff.id).await?;
    audit::log(
        &mut tx,
        None,
        "support.session_started",
        "support_session",
        None,
        auth::NONE,
        Some(&serde_json::json!({"staff": s.staff.full_name, "until": expires.unix_timestamp()})),
    )
    .await?;
    tx.commit().await?;
    s.log(
        "support.session_started",
        Some(id),
        serde_json::json!({"until": expires.unix_timestamp()}),
    )
    .await?;
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        auth::session_cookie(&token, s.state.config.cookie_secure),
    );
    Ok(resp)
}

#[derive(Debug, Deserialize)]
pub struct InvoiceFilter {
    pub status: Option<String>,
}

pub async fn invoices(
    s: StaffCtx,
    Query(f): Query<InvoiceFilter>,
) -> ApiResult<Json<Vec<repo::InvoiceRow>>> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let list = repo::invoices(&mut r, None, f.status.as_deref().filter(|x| !x.is_empty())).await?;
    r.finish().await?;
    Ok(Json(list))
}

#[derive(Debug, Serialize)]
pub struct MessagesView {
    pub last_24h: Vec<repo::MessageHealth>,
    pub last_7d: Vec<repo::MessageHealth>,
    pub failing: Vec<repo::FailingTenant>,
}

pub async fn messages(s: StaffCtx) -> ApiResult<Json<MessagesView>> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let v = MessagesView {
        last_24h: repo::message_health(&mut r, 24).await?,
        last_7d: repo::message_health(&mut r, 24 * 7).await?,
        failing: repo::failing_tenants(&mut r, 24 * 7).await?,
    };
    r.finish().await?;
    Ok(Json(v))
}

// ---------------------------------------------------------------- flags

pub async fn flags(s: StaffCtx) -> ApiResult<Json<Vec<repo::Flag>>> {
    Ok(Json(repo::flags(&s.state.pool).await?))
}

#[derive(Debug, Deserialize)]
pub struct FlagInput {
    pub key: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub plans: Vec<String>,
    #[serde(default)]
    pub rollout_pct: i32,
}

pub async fn save_flag(s: StaffCtx, Json(i): Json<FlagInput>) -> ApiResult<Json<Vec<repo::Flag>>> {
    s.admin()?;
    let key = i.key.trim().to_lowercase();
    if key.len() < 2
        || key.len() > 60
        || !key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
    {
        return Err(ApiError::invalid(
            "key",
            "Use letras minúsculas, números, ponto e sublinhado.",
        ));
    }
    if !(0..=100).contains(&i.rollout_pct) {
        return Err(ApiError::invalid("rollout_pct", "Entre 0 e 100."));
    }
    if let Some(p) = i
        .plans
        .iter()
        .find(|p| mayas_domain::account::Plan::parse(p).is_none())
    {
        return Err(ApiError::invalid(
            "plans",
            format!("Plano desconhecido: {p}"),
        ));
    }
    repo::upsert_flag(
        &s.state.pool,
        &key,
        i.description.trim(),
        i.enabled,
        &i.plans,
        i.rollout_pct,
    )
    .await?;
    s.log(
        "flag.saved",
        None,
        serde_json::json!({"key": key, "enabled": i.enabled, "plans": i.plans, "rollout_pct": i.rollout_pct}),
    )
    .await?;
    Ok(Json(repo::flags(&s.state.pool).await?))
}

pub async fn delete_flag(s: StaffCtx, Path(key): Path<String>) -> ApiResult<Json<Vec<repo::Flag>>> {
    s.admin()?;
    if !repo::delete_flag(&s.state.pool, &key).await? {
        return Err(ApiError::NotFound);
    }
    s.log("flag.deleted", None, serde_json::json!({"key": key}))
        .await?;
    Ok(Json(repo::flags(&s.state.pool).await?))
}

// ---------------------------------------------------------------- status

pub async fn incidents(s: StaffCtx) -> ApiResult<Json<Vec<repo::Incident>>> {
    Ok(Json(repo::incidents(&s.state.pool, 90).await?))
}

#[derive(Debug, Deserialize)]
pub struct IncidentInput {
    pub title: String,
    pub impact: String,
    pub status: String,
    pub components: Vec<String>,
    pub message: String,
}

pub async fn create_incident(
    s: StaffCtx,
    Json(i): Json<IncidentInput>,
) -> ApiResult<Json<Vec<repo::Incident>>> {
    let title = i.title.trim();
    if title.is_empty() || title.chars().count() > 120 {
        return Err(ApiError::invalid("title", "Título de até 120 caracteres."));
    }
    if !IMPACTS.contains(&i.impact.as_str()) {
        return Err(ApiError::invalid("impact", "Impacto inválido."));
    }
    if !INCIDENT_STATUS.contains(&i.status.as_str()) {
        return Err(ApiError::invalid("status", "Situação inválida."));
    }
    if i.components.is_empty() || i.components.iter().any(|c| !dom::is_component(c)) {
        return Err(ApiError::invalid(
            "components",
            "Escolha as partes afetadas.",
        ));
    }
    if i.message.trim().is_empty() {
        return Err(ApiError::invalid(
            "message",
            "Escreva o que está acontecendo.",
        ));
    }
    let id = repo::create_incident(
        &s.state.pool,
        title,
        &i.impact,
        &i.status,
        &i.components,
        i.message.trim(),
        s.staff.id,
    )
    .await?;
    s.log(
        "incident.created",
        None,
        serde_json::json!({"id": id, "title": title, "impact": i.impact}),
    )
    .await?;
    Ok(Json(repo::incidents(&s.state.pool, 90).await?))
}

#[derive(Debug, Deserialize)]
pub struct UpdateInput {
    pub status: String,
    pub message: String,
}

pub async fn update_incident(
    s: StaffCtx,
    Path(id): Path<Uuid>,
    Json(i): Json<UpdateInput>,
) -> ApiResult<Json<Vec<repo::Incident>>> {
    if !INCIDENT_STATUS.contains(&i.status.as_str()) {
        return Err(ApiError::invalid("status", "Situação inválida."));
    }
    if i.message.trim().is_empty() {
        return Err(ApiError::invalid("message", "Escreva a atualização."));
    }
    if !repo::update_incident(&s.state.pool, id, &i.status, i.message.trim(), s.staff.id).await? {
        return Err(ApiError::NotFound);
    }
    s.log(
        "incident.updated",
        None,
        serde_json::json!({"id": id, "status": i.status}),
    )
    .await?;
    Ok(Json(repo::incidents(&s.state.pool, 90).await?))
}

// ---------------------------------------------------------------- equipe

pub async fn team(s: StaffCtx) -> ApiResult<Json<Vec<Staff>>> {
    s.admin()?;
    Ok(Json(repo::staff_list(&s.state.pool).await?))
}

#[derive(Debug, Deserialize)]
pub struct StaffInput {
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub password: String,
}

pub async fn add_staff(s: StaffCtx, Json(i): Json<StaffInput>) -> ApiResult<Json<Vec<Staff>>> {
    s.admin()?;
    let email = i.email.trim().to_lowercase();
    if !email.contains('@') {
        return Err(ApiError::invalid("email", "E-mail inválido."));
    }
    if i.full_name.trim().is_empty() {
        return Err(ApiError::invalid("full_name", "Informe o nome."));
    }
    if !["admin", "support"].contains(&i.role.as_str()) {
        return Err(ApiError::invalid("role", "Papel inválido."));
    }
    if i.password.chars().count() < 12 {
        return Err(ApiError::invalid(
            "password",
            "Senha da equipe: pelo menos 12 caracteres.",
        ));
    }
    let hash = auth::hash_password(&i.password)?;
    let id = repo::upsert_staff(&s.state.pool, &email, i.full_name.trim(), &i.role, &hash).await?;
    s.log(
        "staff.saved",
        None,
        serde_json::json!({"id": id, "email": email, "role": i.role}),
    )
    .await?;
    Ok(Json(repo::staff_list(&s.state.pool).await?))
}

#[derive(Debug, Deserialize)]
pub struct ActiveInput {
    pub active: bool,
}

pub async fn set_staff_active(
    s: StaffCtx,
    Path(id): Path<Uuid>,
    Json(i): Json<ActiveInput>,
) -> ApiResult<Json<Vec<Staff>>> {
    s.admin()?;
    if id == s.staff.id {
        return Err(ApiError::rule("Você não pode desativar a própria conta."));
    }
    if !repo::set_staff_active(&s.state.pool, id, i.active).await? {
        return Err(ApiError::NotFound);
    }
    s.log(
        "staff.active",
        None,
        serde_json::json!({"id": id, "active": i.active}),
    )
    .await?;
    Ok(Json(repo::staff_list(&s.state.pool).await?))
}

pub async fn log(s: StaffCtx) -> ApiResult<Json<Vec<repo::StaffEvent>>> {
    Ok(Json(repo::staff_events(&s.state.pool, None, 200).await?))
}

// ---------------------------------------------------------------- suporte (PL-06)

#[derive(Debug, Deserialize)]
pub struct SupportFilter {
    pub status: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SupportQueue {
    pub items: Vec<mayas_db::repo::support::QueueRow>,
    pub waiting: i64,
}

/// Conversas passadas para a equipe (em aberto por padrão).
pub async fn support_queue(
    s: StaffCtx,
    Query(f): Query<SupportFilter>,
) -> ApiResult<Json<SupportQueue>> {
    let status = f
        .status
        .as_deref()
        .filter(|x| ["waiting", "staff", "closed"].contains(x));
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let items = mayas_db::repo::support::queue(&mut r, status).await?;
    let waiting = mayas_db::repo::support::waiting_count(&mut r).await?;
    r.finish().await?;
    Ok(Json(SupportQueue { items, waiting }))
}

#[derive(Debug, Serialize)]
pub struct SupportDetail {
    pub conversation: mayas_db::repo::support::Conversation,
    pub messages: Vec<mayas_db::repo::support::Message>,
    pub tenant: repo::TenantRow,
}

async fn support_load(s: &StaffCtx, tenant: Uuid, id: Uuid) -> ApiResult<SupportDetail> {
    let mut r = StaffRead::begin(&s.state.pool).await?;
    let (conversation, messages) = mayas_db::repo::support::staff_view(&mut r, tenant, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let t = repo::tenants(&mut r, None, None)
        .await?
        .into_iter()
        .find(|t| t.id == tenant)
        .ok_or(ApiError::NotFound)?;
    r.finish().await?;
    Ok(SupportDetail {
        conversation,
        messages,
        tenant: t,
    })
}

pub async fn support_get(
    s: StaffCtx,
    Path((tenant, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<SupportDetail>> {
    let d = support_load(&s, tenant, id).await?;
    s.log(
        "support.viewed",
        Some(tenant),
        serde_json::json!({"conversation": id}),
    )
    .await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize)]
pub struct ReplyInput {
    pub body: String,
}

pub async fn support_reply(
    s: StaffCtx,
    Path((tenant, id)): Path<(Uuid, Uuid)>,
    Json(i): Json<ReplyInput>,
) -> ApiResult<Json<SupportDetail>> {
    let body =
        mayas_domain::support::check_message(&i.body).map_err(|(f, m)| ApiError::invalid(f, m))?;
    let mut tx = TenantTx::begin(&s.state.pool, tenant.into()).await?;
    let conv = mayas_db::repo::support::get(&mut tx, id)
        .await?
        .filter(|c| c.handed_off_at.is_some())
        .ok_or(ApiError::NotFound)?;
    if conv.status == "closed" {
        return Err(ApiError::rule("A conversa foi encerrada."));
    }
    crate::routes::support::staff_reply(&mut tx, &conv, (s.staff.id, &s.staff.full_name), &body)
        .await?;
    tx.commit().await?;
    s.log(
        "support.replied",
        Some(tenant),
        serde_json::json!({"conversation": id}),
    )
    .await?;
    Ok(Json(support_load(&s, tenant, id).await?))
}

pub async fn support_close(
    s: StaffCtx,
    Path((tenant, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<SupportDetail>> {
    let mut tx = TenantTx::begin(&s.state.pool, tenant.into()).await?;
    let conv = mayas_db::repo::support::get(&mut tx, id)
        .await?
        .filter(|c| c.handed_off_at.is_some())
        .ok_or(ApiError::NotFound)?;
    if mayas_db::repo::support::close(&mut tx, conv.id).await? {
        let empty = serde_json::json!([]);
        let text = format!(
            "{} encerrou o atendimento. Se precisar, é só escrever de novo.",
            s.staff.full_name.split(' ').next().unwrap_or("A equipe")
        );
        mayas_db::repo::support::add_message(
            &mut tx,
            conv.id,
            &mayas_db::repo::support::NewMessage {
                author: "system",
                staff: None,
                body: &text,
                links: &empty,
            },
        )
        .await?;
    }
    tx.commit().await?;
    s.log(
        "support.closed",
        Some(tenant),
        serde_json::json!({"conversation": id}),
    )
    .await?;
    Ok(Json(support_load(&s, tenant, id).await?))
}
