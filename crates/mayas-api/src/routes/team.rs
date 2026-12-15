//! Equipe: acessos (usuários) e profissionais (CO-01).

use axum::http::StatusCode;
use mayas_db::repo::{access_profiles, professionals, sessions, subscriptions, users};
use mayas_domain::access::{Action, Module, PermissionMatrix};
use mayas_domain::account::Plan;
use mayas_domain::people::{Email, Role, validate_password};
use mayas_domain::{ProfessionalId, UnitId, UserId, Version};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{self, Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult};

#[utoipa::path(get, path = "/api/team/users", tag = "team", responses((status = 200, body = [users::User])))]
pub async fn list_users(mut ctx: Ctx) -> ApiResult<Json<Vec<users::User>>> {
    ctx.require(Module::Team, Action::ViewAll)?;
    Ok(Json(users::list(&mut ctx.tx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewUserInput {
    pub id: Option<Uuid>,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub access_profile_id: Option<Uuid>,
    /// Senha inicial; a pessoa troca no primeiro acesso.
    pub password: String,
    pub phone: Option<String>,
}

fn parse_role(s: &str, ctx: &Ctx) -> ApiResult<Role> {
    let role = Role::parse(s).ok_or_else(|| ApiError::invalid("role", "Papel inválido."))?;
    // Só o proprietário cria outro proprietário.
    if role == Role::Owner && !ctx.grants.is_owner() {
        return Err(ApiError::Forbidden);
    }
    Ok(role)
}

/// Dá acesso ao sistema para uma pessoa da equipe.
#[utoipa::path(post, path = "/api/team/users", tag = "team", request_body = NewUserInput,
    responses((status = 201, body = users::User), (status = 403)))]
pub async fn create_user(
    mut ctx: Ctx,
    Json(input): Json<NewUserInput>,
) -> ApiResult<(StatusCode, Json<users::User>)> {
    ctx.require(Module::Team, Action::Create)?;
    let role = parse_role(&input.role, &ctx)?;
    // Mexer em perfis/permissões é do proprietário; os outros só usam o padrão do papel.
    if input.access_profile_id.is_some() && !ctx.grants.is_owner() {
        return Err(ApiError::Forbidden);
    }
    let email =
        Email::parse(&input.email).map_err(|e| ApiError::invalid("email", e.to_string()))?;
    let name = input.full_name.trim();
    if name.is_empty() {
        return Err(ApiError::invalid("full_name", "Informe o nome."));
    }
    validate_password(&input.password).map_err(|e| ApiError::invalid("password", e.to_string()))?;
    let profile = match input.access_profile_id {
        Some(id) => Some(
            access_profiles::get(&mut ctx.tx, id)
                .await?
                .ok_or_else(|| {
                    ApiError::invalid("access_profile_id", "Perfil de acesso não encontrado.")
                })?,
        ),
        None => default_profile(&mut ctx, role).await?,
    };
    let id = UserId::from_uuid(input.id.unwrap_or_else(Uuid::now_v7));
    let hash = auth::hash_password(&input.password)?;
    let user = users::create(
        &mut ctx.tx,
        &users::NewUser {
            id,
            email,
            full_name: name.to_owned(),
            role,
            password_hash: Some(hash),
        },
    )
    .await
    .map_err(|e| match e {
        mayas_db::DbError::Conflict => {
            ApiError::invalid("email", "Já existe alguém com este e-mail.")
        }
        o => o.into(),
    })?;
    let user = users::update(
        &mut ctx.tx,
        id,
        &users::UserChanges {
            full_name: user.full_name.clone(),
            phone: input.phone.clone(),
            role,
            access_profile_id: profile.map(|p| p.id),
            permissions_override: None,
            active: true,
        },
        user.version,
    )
    .await?;
    ctx.audit(
        "user.created",
        "user",
        Some(id.into_uuid()),
        NONE,
        Some(&user),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn default_profile(
    ctx: &mut Ctx,
    role: Role,
) -> ApiResult<Option<access_profiles::AccessProfile>> {
    Ok(access_profiles::list(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|p| p.is_system && p.base_role == role.as_str()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUserInput {
    pub full_name: String,
    pub phone: Option<String>,
    pub role: String,
    pub access_profile_id: Option<Uuid>,
    /// Matriz própria (ajuste por pessoa). `null` volta a usar a do perfil.
    #[schema(value_type = Option<Object>)]
    pub permissions_override: Option<PermissionMatrix>,
    pub active: bool,
    pub version: i64,
}

#[utoipa::path(put, path = "/api/team/users/{id}", tag = "team", request_body = UpdateUserInput,
    responses((status = 200, body = users::User), (status = 403), (status = 409)))]
pub async fn update_user(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateUserInput>,
) -> ApiResult<Json<users::User>> {
    ctx.require(Module::Team, Action::Edit)?;
    let id = UserId::from_uuid(id);
    let before = users::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let role = parse_role(&input.role, &ctx)?;
    let touches_access = role != before.role
        || input.access_profile_id != before.access_profile_id
        || input.permissions_override != before.permissions_override;
    if touches_access && !ctx.grants.is_owner() {
        return Err(ApiError::Forbidden);
    }
    if before.role == Role::Owner && !ctx.grants.is_owner() {
        return Err(ApiError::Forbidden);
    }
    if id == ctx.user.id && (!input.active || role != Role::Owner) && before.role == Role::Owner {
        return Err(ApiError::rule(
            "Você não pode tirar o próprio acesso de proprietário.",
        ));
    }
    let after = users::update(
        &mut ctx.tx,
        id,
        &users::UserChanges {
            full_name: input.full_name.trim().to_owned(),
            phone: input.phone,
            role,
            access_profile_id: input.access_profile_id,
            permissions_override: input.permissions_override.map(PermissionMatrix::normalized),
            active: input.active,
        },
        Version::new(input.version),
    )
    .await?;
    if !after.active {
        sessions::revoke_all(&mut ctx.tx, id.into_uuid(), None).await?;
    }
    ctx.audit(
        "user.updated",
        "user",
        Some(id.into_uuid()),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResetPasswordInput {
    pub password: String,
}

/// Define uma nova senha para alguém da equipe e derruba as sessões dela.
#[utoipa::path(post, path = "/api/team/users/{id}/password", tag = "team", request_body = ResetPasswordInput,
    responses((status = 204), (status = 403)))]
pub async fn reset_password(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(input): Json<ResetPasswordInput>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Team, Action::Special)?;
    let id = UserId::from_uuid(id);
    let target = users::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if target.role == Role::Owner && !ctx.grants.is_owner() {
        return Err(ApiError::Forbidden);
    }
    validate_password(&input.password).map_err(|e| ApiError::invalid("password", e.to_string()))?;
    let hash = auth::hash_password(&input.password)?;
    users::set_password_hash(&mut ctx.tx, id, &hash).await?;
    sessions::revoke_all(&mut ctx.tx, id.into_uuid(), None).await?;
    ctx.audit(
        "user.password_reset",
        "user",
        Some(id.into_uuid()),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Profissionais ----

#[utoipa::path(get, path = "/api/team/professionals", tag = "team",
    responses((status = 200, body = [professionals::Professional])))]
pub async fn list_professionals(mut ctx: Ctx) -> ApiResult<Json<Vec<professionals::Professional>>> {
    // Todo mundo com acesso à agenda precisa ver a lista de profissionais.
    if !ctx.can(Module::Team, Action::Access) && !ctx.can(Module::Agenda, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    let mut list = professionals::list(&mut ctx.tx).await?;
    if !ctx.can(Module::Team, Action::ViewAll) {
        // Sem "ver todos" na equipe, esconde documentos e contatos dos colegas.
        let me = ctx.professional_id;
        for p in &mut list {
            if Some(p.id) != me {
                p.document = None;
                p.phone = None;
                p.email = None;
            }
        }
    }
    Ok(Json(list))
}

#[utoipa::path(get, path = "/api/team/professionals/{id}", tag = "team",
    responses((status = 200, body = professionals::Professional)))]
pub async fn get_professional(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<professionals::Professional>> {
    let id = ProfessionalId::from_uuid(id);
    if !(ctx.can(Module::Team, Action::ViewAll) || ctx.professional_id == Some(id)) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(
        professionals::get(&mut ctx.tx, id)
            .await?
            .ok_or(ApiError::NotFound)?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfessionalInput {
    pub id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: professionals::ProfessionalFields,
    pub version: Option<i64>,
}

fn validate_professional(f: &professionals::ProfessionalFields) -> ApiResult<()> {
    let n = f.display_name.trim().chars().count();
    if n == 0 || n > 80 {
        return Err(ApiError::invalid(
            "display_name",
            "Informe o nome (até 80 caracteres).",
        ));
    }
    f.schedule
        .validate()
        .map_err(|e| ApiError::invalid("schedule", e.to_string()))?;
    if !super::settings::is_hex_color(&f.color) {
        return Err(ApiError::invalid("color", "Cor inválida; use #RRGGBB."));
    }
    if let Some(doc) = f.document.as_deref().filter(|d| !d.trim().is_empty())
        && !mayas_domain::br::valid_cpf_or_cnpj(doc)
    {
        return Err(ApiError::invalid("document", "CPF ou CNPJ inválido."));
    }
    Ok(())
}

/// Confere o limite de profissionais do plano (seção 4.5).
async fn check_plan_limit(ctx: &mut Ctx) -> ApiResult<()> {
    let plan = subscriptions::current(&mut ctx.tx)
        .await?
        .and_then(|s| Plan::parse(&s.plan))
        .unwrap_or(Plan::Solo);
    if let Some(max) = plan.max_professionals() {
        let n = professionals::count_active(&mut ctx.tx).await?;
        if n >= i64::from(max) {
            return Err(ApiError::rule(format!(
                "Seu plano permite até {max} profissionais ativos. Faça upgrade em Minha assinatura."
            )));
        }
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/team/professionals", tag = "team", request_body = ProfessionalInput,
    responses((status = 201, body = professionals::Professional), (status = 403), (status = 409)))]
pub async fn create_professional(
    mut ctx: Ctx,
    Json(input): Json<ProfessionalInput>,
) -> ApiResult<(StatusCode, Json<professionals::Professional>)> {
    ctx.require(Module::Team, Action::Create)?;
    validate_professional(&input.fields)?;
    if input.fields.active {
        check_plan_limit(&mut ctx).await?;
    }
    let unit = UnitId::from_uuid(ctx.unit_or(input.unit_id).await?);
    let id = ProfessionalId::from_uuid(input.id.unwrap_or_else(Uuid::now_v7));
    let p = professionals::create_full(&mut ctx.tx, id, unit, &input.fields).await?;
    ctx.audit(
        "professional.created",
        "professional",
        Some(id.into_uuid()),
        NONE,
        Some(&p),
    )
    .await?;
    mayas_db::repo::tenants::complete_onboarding_step(&mut ctx.tx, "team").await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(put, path = "/api/team/professionals/{id}", tag = "team", request_body = ProfessionalInput,
    responses((status = 200, body = professionals::Professional), (status = 403), (status = 409)))]
pub async fn update_professional(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(input): Json<ProfessionalInput>,
) -> ApiResult<Json<professionals::Professional>> {
    let id = ProfessionalId::from_uuid(id);
    let own = ctx.professional_id == Some(id);
    if !(ctx.can(Module::Team, Action::Edit) || own) {
        return Err(ApiError::Forbidden);
    }
    ctx.require(Module::Team, Action::Access)
        .or_else(|e| if own { Ok(()) } else { Err(e) })?;
    validate_professional(&input.fields)?;
    let before = professionals::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    // A própria profissional só ajusta contato, bio e expediente; flags ficam com a gestão.
    let mut f = input.fields;
    if !ctx.can(Module::Team, Action::Edit) {
        f.user_id = before.user_id;
        f.takes_appointments = before.takes_appointments;
        f.bookable_online = before.bookable_online;
        f.is_partner = before.is_partner;
        f.receives_commission = before.receives_commission;
        f.is_stockist = before.is_stockist;
        f.active = before.active;
        f.sort_order = before.sort_order;
    }
    if f.active && !before.active {
        check_plan_limit(&mut ctx).await?;
    }
    let version = input.version.map_or(before.version, Version::new);
    let mut after = professionals::update(&mut ctx.tx, id, &f, version).await?;
    if let Some(u) = input.unit_id
        && u != before.unit_id.into_uuid()
        && ctx.can(Module::Team, Action::Edit)
    {
        let u = ctx.unit_or(Some(u)).await?;
        mayas_db::repo::units::move_professional(&mut ctx.tx, id.into_uuid(), u).await?;
        after = professionals::get(&mut ctx.tx, id)
            .await?
            .ok_or(ApiError::NotFound)?;
    }
    ctx.audit(
        "professional.updated",
        "professional",
        Some(id.into_uuid()),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(delete, path = "/api/team/professionals/{id}", tag = "team",
    responses((status = 204), (status = 403)))]
pub async fn delete_professional(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Team, Action::Delete)?;
    let id = ProfessionalId::from_uuid(id);
    let before = professionals::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    professionals::soft_delete(&mut ctx.tx, id).await?;
    ctx.audit(
        "professional.deleted",
        "professional",
        Some(id.into_uuid()),
        Some(&before),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
