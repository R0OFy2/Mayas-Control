//! Contrato OpenAPI gerado do código (seção 4.1, PL-02).

use utoipa::OpenApi;

use crate::routes::{audit, auth, health, me, settings, team};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Mayas Control API",
        description = "API REST do Mayas Control. Autentique com o cookie de sessão ou `Authorization: Bearer <token>`."
    ),
    paths(
        health::health,
        auth::signup,
        auth::login,
        auth::logout,
        auth::me,
        auth::slug_available,
        auth::change_password,
        auth::list_sessions,
        auth::revoke_session,
        me::put_preferences,
        me::get_notification_prefs,
        me::put_notification_prefs,
        me::list_notifications,
        me::read_notification,
        me::read_all_notifications,
        settings::get_company,
        settings::put_company,
        settings::permission_catalog,
        settings::list_profiles,
        settings::create_profile,
        settings::update_profile,
        settings::delete_profile,
        team::list_users,
        team::create_user,
        team::update_user,
        team::reset_password,
        team::list_professionals,
        team::get_professional,
        team::create_professional,
        team::update_professional,
        team::delete_professional,
        audit::search,
    ),
    components(schemas(health::Health))
)]
pub struct ApiDoc;
