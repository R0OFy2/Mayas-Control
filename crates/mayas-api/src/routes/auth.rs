//! Cadastro self-service, login, sessão e "eu".

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mayas_db::TenantTx;
use mayas_db::repo::{
    access_profiles, professionals, sessions, subscriptions, tenants, units, users,
};
use mayas_domain::access::PermissionMatrix;
use mayas_domain::account::Slug;
use mayas_domain::people::{Email, Role, validate_password};
use mayas_domain::schedule::WeekSchedule;
use mayas_domain::{ProfessionalId, TenantId, UnitId, UserId, Version};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{self, Ctx};
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult, AppState};

#[derive(Debug, Deserialize, ToSchema)]
pub struct SignupInput {
    pub salon_name: String,
    pub slug: String,
    pub owner_name: String,
    pub email: String,
    pub password: String,
    #[serde(default = "default_business")]
    pub business_type: String,
    /// Aceite dos termos de uso, política de privacidade e DPA (LGPD).
    pub accept_terms: bool,
}

fn default_business() -> String {
    "salon".into()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginInput {
    pub email: String,
    pub password: String,
    /// Obrigatório quando o mesmo e-mail tem acesso a mais de um salão.
    pub tenant_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TenantChoice {
    pub tenant_id: Uuid,
    pub name: String,
    pub slug: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LoginChoice {
    /// O e-mail tem acesso a mais de um salão: reenvie com `tenant_id`.
    pub choose_tenant: Vec<TenantChoice>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeView {
    pub user: users::User,
    pub tenant: tenants::CompanyView,
    pub professional_id: Option<Uuid>,
    pub is_owner: bool,
    /// Matriz efetiva para o front esconder o que o servidor já bloqueia.
    #[schema(value_type = Object)]
    pub permissions: PermissionMatrix,
    pub unread_notifications: i64,
    /// Conversas do WhatsApp com mensagem não lida (MK-07).
    pub unread_conversations: i64,
    /// A equipe Mayas respondeu no suporte e a pessoa ainda não viu (PL-06).
    pub support_unread: bool,
    pub units: Vec<units::Unit>,
    /// A pessoa só trabalha em algumas unidades (sem a opção "todas").
    pub units_restricted: bool,
    /// Recursos liberados para o salão (feature flags, seção 4.5).
    pub features: Vec<String>,
    /// Nome de quem da equipe Mayas está em sessão de suporte.
    pub support_staff: Option<String>,
}

pub(crate) async fn me_view(ctx: &mut Ctx) -> ApiResult<MeView> {
    let tenant = tenants::company(&mut ctx.tx).await?;
    let unread =
        mayas_db::repo::notifications::unread_count(&mut ctx.tx, ctx.user.id.into_uuid()).await?;
    let units: Vec<_> = units::list(&mut ctx.tx)
        .await?
        .into_iter()
        .filter(|u| ctx.unit_allowed(u.id.into_uuid()))
        .collect();
    let unread_conversations = crate::routes::inbox::unread_for(ctx).await?;
    let features = crate::routes::status::features(ctx).await?;
    let support_unread = crate::routes::support::unread_for(ctx).await?;
    let support_staff = match ctx.support_staff {
        Some(id) => mayas_db::repo::ops::staff(&ctx.state.pool, id)
            .await?
            .map(|s| s.full_name),
        None => None,
    };
    Ok(MeView {
        user: ctx.user.clone(),
        tenant,
        professional_id: ctx.professional_id.map(ProfessionalId::into_uuid),
        is_owner: ctx.grants.is_owner() && ctx.support_staff.is_none(),
        permissions: ctx.grants.effective(),
        unread_notifications: unread,
        unread_conversations,
        support_unread,
        units_restricted: !ctx.allowed_units.is_empty(),
        units,
        features,
        support_staff,
    })
}

fn with_cookie(
    state: &AppState,
    token: &str,
    status: StatusCode,
    body: impl Serialize,
) -> Response {
    let mut resp = (status, axum::Json(body)).into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        auth::session_cookie(token, state.config.cookie_secure),
    );
    resp
}

async fn open_session(tx: &mut TenantTx, user: UserId, headers: &HeaderMap) -> ApiResult<String> {
    let token = auth::new_token()?;
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(200).collect::<String>());
    let ip = auth::client_ip(headers);
    sessions::create(
        tx,
        Uuid::now_v7(),
        user.into_uuid(),
        &auth::token_hash(&token),
        ua.as_deref(),
        ip.as_deref(),
        OffsetDateTime::now_utc() + Duration::days(auth::SESSION_DAYS),
    )
    .await?;
    Ok(token)
}

/// Cria um salão novo (cadastro self-service, seção 4.5) e já entra.
#[utoipa::path(post, path = "/api/auth/signup", tag = "auth", request_body = SignupInput,
    responses((status = 201, body = MeView), (status = 400), (status = 409)))]
pub async fn signup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SignupInput>,
) -> ApiResult<Response> {
    if !input.accept_terms {
        return Err(ApiError::invalid(
            "accept_terms",
            "É preciso aceitar os termos de uso e a política de privacidade.",
        ));
    }
    let salon_name = input.salon_name.trim();
    if salon_name.is_empty() || salon_name.chars().count() > 120 {
        return Err(ApiError::invalid("salon_name", "Informe o nome do salão."));
    }
    let owner_name = input.owner_name.trim();
    if owner_name.is_empty() || owner_name.chars().count() > 120 {
        return Err(ApiError::invalid("owner_name", "Informe seu nome."));
    }
    let slug = Slug::parse(&input.slug).map_err(|e| ApiError::invalid("slug", e.to_string()))?;
    let email =
        Email::parse(&input.email).map_err(|e| ApiError::invalid("email", e.to_string()))?;
    validate_password(&input.password).map_err(|e| ApiError::invalid("password", e.to_string()))?;
    if !["salon", "barbershop", "aesthetics", "nails", "spa", "other"]
        .contains(&input.business_type.as_str())
    {
        return Err(ApiError::invalid(
            "business_type",
            "Tipo de negócio inválido.",
        ));
    }
    let hash = auth::hash_password(&input.password)?;

    let tenant = TenantId::new();
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    let now = OffsetDateTime::now_utc();
    let trial_end = now + Duration::days(state.config.trial_days);
    tenants::create(
        &mut tx,
        &tenants::NewTenant {
            name: salon_name.to_owned(),
            slug,
            timezone: "America/Sao_Paulo".into(),
            trial_ends_at: Some(trial_end),
        },
    )
    .await
    .map_err(|e| match e {
        mayas_db::DbError::Conflict => {
            ApiError::invalid("slug", "Este endereço já está em uso. Escolha outro.")
        }
        other => other.into(),
    })?;
    sqlx::query!(
        "UPDATE tenants SET business_type = $1, email = $2",
        input.business_type,
        email.as_str()
    )
    .execute(tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    let unit = units::create(&mut tx, UnitId::new(), "Unidade principal").await?;
    access_profiles::seed_defaults(&mut tx).await?;
    let user = users::create(
        &mut tx,
        &users::NewUser {
            id: UserId::new(),
            email,
            full_name: owner_name.to_owned(),
            role: Role::Owner,
            password_hash: Some(hash),
        },
    )
    .await?;
    let pro = professionals::create(
        &mut tx,
        &professionals::NewProfessional {
            id: ProfessionalId::new(),
            unit_id: unit.id,
            user_id: Some(user.id),
            display_name: owner_name.to_owned(),
            is_partner: false,
        },
    )
    .await?;
    let fields = professionals::ProfessionalFields {
        display_name: pro.display_name.clone(),
        user_id: pro.user_id,
        takes_appointments: true,
        bookable_online: true,
        is_partner: false,
        receives_commission: false,
        is_stockist: true,
        active: true,
        phone: None,
        email: None,
        document: None,
        color: "#8E3B8A".into(),
        bio: String::new(),
        sort_order: 0,
        agenda_group: None,
        schedule: WeekSchedule::standard(),
    };
    professionals::update(&mut tx, pro.id, &fields, Version::INITIAL).await?;
    subscriptions::create_trial(&mut tx, "equipe", now, trial_end).await?;
    crate::routes::seed::after_signup(&mut tx, unit.id).await?;
    mayas_db::repo::audit::log(
        &mut tx,
        Some(user.id),
        "tenant.signup",
        "tenant",
        Some(tenant.into_uuid()),
        crate::auth::NONE,
        Some(&serde_json::json!({ "name": salon_name, "terms_accepted_at": now.unix_timestamp() })),
    )
    .await?;
    let token = open_session(&mut tx, user.id, &headers).await?;
    tx.commit().await?;

    let mut ctx = ctx_for_token(&state, &token).await?;
    let me = me_view(&mut ctx).await?;
    Ok(with_cookie(&state, &token, StatusCode::CREATED, me))
}

async fn ctx_for_token(state: &AppState, token: &str) -> ApiResult<Ctx> {
    use axum::extract::FromRequestParts;
    let req = axum::http::Request::builder()
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(())
        .map_err(|_| ApiError::Internal)?;
    let (mut parts, ()) = req.into_parts();
    Ctx::from_request_parts(&mut parts, state).await
}

/// Entra com e-mail e senha.
#[utoipa::path(post, path = "/api/auth/login", tag = "auth", request_body = LoginInput,
    responses((status = 200, body = MeView), (status = 300, body = LoginChoice),
              (status = 401), (status = 429)))]
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<LoginInput>,
) -> ApiResult<Response> {
    let email = Email::parse(&input.email).map_err(|_| ApiError::Unauthorized)?;
    let ip = auth::client_ip(&headers).unwrap_or_default();
    let keys = [format!("e:{}", email.as_str()), format!("i:{ip}")];
    if keys.iter().any(|k| state.login_limiter.is_blocked(k)) {
        return Err(ApiError::TooManyRequests);
    }
    let fail = |state: &AppState| {
        for k in &keys {
            state.login_limiter.fail(k);
        }
        ApiError::invalid("password", "E-mail ou senha incorretos.")
    };

    let candidates = sessions::login_candidates(&state.pool, email.as_str()).await?;
    let candidates: Vec<_> = match input.tenant_id {
        Some(t) => candidates
            .into_iter()
            .filter(|c| c.tenant_id == t)
            .collect(),
        None => candidates,
    };
    if candidates.is_empty() {
        auth::dummy_verify(&input.password);
        return Err(fail(&state));
    }
    // Confere a senha em cada salão; a escolha só aparece para quem acertou.
    let mut matched = Vec::new();
    for c in &candidates {
        let mut tx = TenantTx::begin(&state.pool, c.tenant_id.into()).await?;
        let hash = users::password_hash(&mut tx, c.user_id.into()).await?;
        tx.rollback().await?;
        if hash.is_some_and(|h| auth::verify_password(&input.password, &h)) {
            matched.push(c);
        }
    }
    match matched.as_slice() {
        [] => Err(fail(&state)),
        [c] => {
            for k in &keys {
                state.login_limiter.reset(k);
            }
            let mut tx = TenantTx::begin(&state.pool, c.tenant_id.into()).await?;
            users::touch_login(&mut tx, c.user_id.into()).await?;
            let token = open_session(&mut tx, c.user_id.into(), &headers).await?;
            tx.commit().await?;
            let mut ctx = ctx_for_token(&state, &token).await?;
            let me = me_view(&mut ctx).await?;
            Ok(with_cookie(&state, &token, StatusCode::OK, me))
        }
        many => Ok((
            StatusCode::MULTIPLE_CHOICES,
            axum::Json(LoginChoice {
                choose_tenant: many
                    .iter()
                    .map(|c| TenantChoice {
                        tenant_id: c.tenant_id,
                        name: c.tenant_name.clone(),
                        slug: c.tenant_slug.clone(),
                    })
                    .collect(),
            }),
        )
            .into_response()),
    }
}

/// Sai da conta neste aparelho.
#[utoipa::path(post, path = "/api/auth/logout", tag = "auth", responses((status = 204)))]
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(token) = auth::token_from_headers(&headers) {
        sessions::revoke_by_hash(&state.pool, &auth::token_hash(&token)).await?;
    }
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, auth::clear_cookie());
    Ok(resp)
}

/// Usuário, salão e permissões efetivas da sessão.
#[utoipa::path(get, path = "/api/auth/me", tag = "auth", responses((status = 200, body = MeView), (status = 401)))]
pub async fn me(mut ctx: Ctx) -> ApiResult<Json<MeView>> {
    Ok(Json(me_view(&mut ctx).await?))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SlugQuery {
    pub slug: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SlugAvailability {
    pub available: bool,
    pub message: Option<String>,
}

/// O endereço `<slug>.mayascontrol.com.br` está livre?
#[utoipa::path(get, path = "/api/auth/slug-available", tag = "auth", params(SlugQuery),
    responses((status = 200, body = SlugAvailability)))]
pub async fn slug_available(
    State(state): State<AppState>,
    Query(q): Query<SlugQuery>,
) -> ApiResult<Json<SlugAvailability>> {
    let slug = match Slug::parse(&q.slug) {
        Ok(s) => s,
        Err(e) => {
            return Ok(Json(SlugAvailability {
                available: false,
                message: Some(e.to_string()),
            }));
        }
    };
    let taken = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM tenant_directory WHERE slug = $1) AS "e!""#,
        slug.as_str()
    )
    .fetch_one(&state.pool)
    .await
    .map_err(mayas_db::DbError::from)?;
    Ok(Json(SlugAvailability {
        available: !taken,
        message: taken.then(|| "Este endereço já está em uso.".to_owned()),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordInput {
    pub current_password: String,
    pub new_password: String,
}

/// Troca a própria senha e encerra as outras sessões.
#[utoipa::path(post, path = "/api/auth/password", tag = "auth", request_body = PasswordInput,
    responses((status = 204), (status = 400)))]
pub async fn change_password(
    mut ctx: Ctx,
    Json(input): Json<PasswordInput>,
) -> ApiResult<StatusCode> {
    let current = users::password_hash(&mut ctx.tx, ctx.user.id).await?;
    if !current.is_some_and(|h| auth::verify_password(&input.current_password, &h)) {
        return Err(ApiError::invalid(
            "current_password",
            "Senha atual incorreta.",
        ));
    }
    validate_password(&input.new_password)
        .map_err(|e| ApiError::invalid("new_password", e.to_string()))?;
    let hash = auth::hash_password(&input.new_password)?;
    let uid = ctx.user.id;
    users::set_password_hash(&mut ctx.tx, uid, &hash).await?;
    sessions::revoke_all(&mut ctx.tx, uid.into_uuid(), Some(ctx.session_id)).await?;
    ctx.audit(
        "user.password_changed",
        "user",
        Some(uid.into_uuid()),
        auth::NONE,
        auth::NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionView {
    #[serde(flatten)]
    pub session: sessions::SessionInfo,
    pub current: bool,
}

/// Aparelhos conectados (sessões revogáveis por aparelho, seção 8.2).
#[utoipa::path(get, path = "/api/auth/sessions", tag = "auth", responses((status = 200, body = [SessionView])))]
pub async fn list_sessions(mut ctx: Ctx) -> ApiResult<Json<Vec<SessionView>>> {
    let uid = ctx.user.id.into_uuid();
    let current = ctx.session_id;
    let list = sessions::list_for_user(&mut ctx.tx, uid).await?;
    Ok(Json(
        list.into_iter()
            .map(|s| SessionView {
                current: s.id == current,
                session: s,
            })
            .collect(),
    ))
}

#[utoipa::path(delete, path = "/api/auth/sessions/{id}", tag = "auth", responses((status = 204), (status = 404)))]
pub async fn revoke_session(
    mut ctx: Ctx,
    crate::extract::Path(id): crate::extract::Path<Uuid>,
) -> ApiResult<StatusCode> {
    let uid = ctx.user.id.into_uuid();
    if !sessions::revoke(&mut ctx.tx, uid, id).await? {
        return Err(ApiError::NotFound);
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
