//! Configurações: dados da empresa (CF-01) e perfis de acesso (CF-02).

use axum::http::StatusCode;
use mayas_db::repo::{access_profiles, tenants};
use mayas_domain::access::{Action, Module, PermissionMatrix};
use mayas_domain::people::Role;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::{ApiError, ApiResult};

const THEMES: [&str; 3] = ["auto", "light", "dark"];
const DENSITIES: [&str; 2] = ["comfortable", "compact"];

#[utoipa::path(get, path = "/api/settings/company", tag = "settings",
    responses((status = 200, body = tenants::CompanyView)))]
pub async fn get_company(mut ctx: Ctx) -> ApiResult<Json<tenants::CompanyView>> {
    ctx.require(Module::Settings, Action::Access)?;
    Ok(Json(tenants::company(&mut ctx.tx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CompanyInput {
    #[serde(flatten)]
    pub settings: tenants::CompanySettings,
    pub version: i64,
}

/// Altera os dados da empresa (exige a ação especial de Configurações).
#[utoipa::path(put, path = "/api/settings/company", tag = "settings", request_body = CompanyInput,
    responses((status = 200, body = tenants::CompanyView), (status = 403), (status = 409)))]
pub async fn put_company(
    mut ctx: Ctx,
    Json(input): Json<CompanyInput>,
) -> ApiResult<Json<tenants::CompanyView>> {
    ctx.require(Module::Settings, Action::Special)?;
    let s = &input.settings;
    if s.name.trim().is_empty() || s.name.chars().count() > 120 {
        return Err(ApiError::invalid("name", "Informe o nome do salão."));
    }
    if !THEMES.contains(&s.default_theme.as_str()) {
        return Err(ApiError::invalid("default_theme", "Tema inválido."));
    }
    if !DENSITIES.contains(&s.default_density.as_str()) {
        return Err(ApiError::invalid("default_density", "Densidade inválida."));
    }
    if s.currency != "BRL" {
        return Err(ApiError::invalid(
            "currency",
            "Por enquanto só operamos em real (BRL).",
        ));
    }
    if let Some(doc) = s.document.as_deref().filter(|d| !d.trim().is_empty())
        && !mayas_domain::br::valid_cpf_or_cnpj(doc)
    {
        return Err(ApiError::invalid("document", "CPF ou CNPJ inválido."));
    }
    if !is_hex_color(&s.accent_color) {
        return Err(ApiError::invalid(
            "accent_color",
            "Cor inválida; use #RRGGBB.",
        ));
    }
    let before = tenants::company(&mut ctx.tx).await?;
    let after = tenants::update_company(&mut ctx.tx, s, input.version).await?;
    let id = after.id;
    ctx.audit(
        "company.updated",
        "tenant",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

pub(crate) fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ActionInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleInfo {
    pub id: String,
    pub label: String,
    pub special: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionCatalog {
    pub modules: Vec<ModuleInfo>,
    pub actions: Vec<ActionInfo>,
    pub roles: Vec<ActionInfo>,
}

/// Módulos, ações e papéis para montar a matriz na tela.
#[utoipa::path(get, path = "/api/settings/permissions", tag = "settings",
    responses((status = 200, body = PermissionCatalog)))]
pub async fn permission_catalog(ctx: Ctx) -> ApiResult<Json<PermissionCatalog>> {
    ctx.require(Module::Team, Action::Access)?;
    Ok(Json(PermissionCatalog {
        modules: Module::ALL
            .iter()
            .map(|m| ModuleInfo {
                id: m.as_str().into(),
                label: m.label().into(),
                special: m.special_label().into(),
            })
            .collect(),
        actions: Action::ALL
            .iter()
            .map(|a| ActionInfo {
                id: a.as_str().into(),
                label: a.label().into(),
            })
            .collect(),
        roles: Role::ALL
            .iter()
            .map(|r| ActionInfo {
                id: r.as_str().into(),
                label: r.label().into(),
            })
            .collect(),
    }))
}

#[utoipa::path(get, path = "/api/settings/profiles", tag = "settings",
    responses((status = 200, body = [access_profiles::AccessProfile])))]
pub async fn list_profiles(mut ctx: Ctx) -> ApiResult<Json<Vec<access_profiles::AccessProfile>>> {
    ctx.require(Module::Team, Action::Access)?;
    Ok(Json(access_profiles::list(&mut ctx.tx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfileInput {
    pub id: Option<Uuid>,
    pub name: String,
    pub base_role: String,
    #[schema(value_type = Object)]
    pub matrix: PermissionMatrix,
    pub version: Option<i64>,
}

fn parse_base_role(s: &str) -> ApiResult<Role> {
    match Role::parse(s) {
        Some(Role::Owner) | None => Err(ApiError::invalid("base_role", "Papel inválido.")),
        Some(r) => Ok(r),
    }
}

/// Cria perfil de acesso (só o proprietário mexe em permissões).
#[utoipa::path(post, path = "/api/settings/profiles", tag = "settings", request_body = ProfileInput,
    responses((status = 201, body = access_profiles::AccessProfile), (status = 403)))]
pub async fn create_profile(
    mut ctx: Ctx,
    Json(input): Json<ProfileInput>,
) -> ApiResult<(StatusCode, Json<access_profiles::AccessProfile>)> {
    ctx.require_owner()?;
    ctx.require(Module::Settings, Action::Access)?;
    let role = parse_base_role(&input.base_role)?;
    if input.name.trim().is_empty() {
        return Err(ApiError::invalid("name", "Dê um nome ao perfil."));
    }
    let id = input.id.unwrap_or_else(Uuid::now_v7);
    let matrix = input.matrix.normalized();
    let p = access_profiles::create(&mut ctx.tx, id, &input.name, role, &matrix, false)
        .await
        .map_err(|e| match e {
            mayas_db::DbError::Conflict => {
                ApiError::invalid("name", "Já existe um perfil com esse nome.")
            }
            o => o.into(),
        })?;
    ctx.audit(
        "profile.created",
        "access_profile",
        Some(id),
        NONE,
        Some(&p),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(put, path = "/api/settings/profiles/{id}", tag = "settings", request_body = ProfileInput,
    responses((status = 200, body = access_profiles::AccessProfile), (status = 403), (status = 409)))]
pub async fn update_profile(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(input): Json<ProfileInput>,
) -> ApiResult<Json<access_profiles::AccessProfile>> {
    ctx.require_owner()?;
    let before = access_profiles::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let matrix = input.matrix.normalized();
    let after = access_profiles::update(
        &mut ctx.tx,
        id,
        &input.name,
        &matrix,
        input.version.unwrap_or(before.version),
    )
    .await?;
    ctx.audit(
        "profile.updated",
        "access_profile",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(delete, path = "/api/settings/profiles/{id}", tag = "settings",
    responses((status = 204), (status = 409, description = "Perfil em uso")))]
pub async fn delete_profile(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require_owner()?;
    let before = access_profiles::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if before.is_system {
        return Err(ApiError::rule(
            "Perfis padrão não podem ser excluídos; edite-os.",
        ));
    }
    access_profiles::delete(&mut ctx.tx, id)
        .await
        .map_err(|e| match e {
            mayas_db::DbError::Conflict => {
                ApiError::rule("Há pessoas usando este perfil. Troque o perfil delas antes.")
            }
            o => o.into(),
        })?;
    ctx.audit(
        "profile.deleted",
        "access_profile",
        Some(id),
        Some(&before),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
