pub mod audit;
pub mod auth;
pub mod health;
pub mod me;
pub mod seed;
pub mod settings;
pub mod team;

use axum::Router;
use axum::routing::{delete, get, post, put};

use crate::{ApiDoc, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health::health))
        .route("/openapi.json", get(openapi))
        // Autenticação
        .route("/auth/signup", post(auth::signup))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/slug-available", get(auth::slug_available))
        .route("/auth/password", post(auth::change_password))
        .route("/auth/sessions", get(auth::list_sessions))
        .route("/auth/sessions/{id}", delete(auth::revoke_session))
        // Eu
        .route("/me/preferences", put(me::put_preferences))
        .route(
            "/me/notification-prefs",
            get(me::get_notification_prefs).put(me::put_notification_prefs),
        )
        .route("/me/notifications", get(me::list_notifications))
        .route(
            "/me/notifications/read-all",
            post(me::read_all_notifications),
        )
        .route("/me/notifications/{id}/read", post(me::read_notification))
        // Configurações
        .route(
            "/settings/company",
            get(settings::get_company).put(settings::put_company),
        )
        .route("/settings/permissions", get(settings::permission_catalog))
        .route(
            "/settings/profiles",
            get(settings::list_profiles).post(settings::create_profile),
        )
        .route(
            "/settings/profiles/{id}",
            put(settings::update_profile).delete(settings::delete_profile),
        )
        // Equipe
        .route("/team/users", get(team::list_users).post(team::create_user))
        .route("/team/users/{id}", put(team::update_user))
        .route("/team/users/{id}/password", post(team::reset_password))
        .route(
            "/team/professionals",
            get(team::list_professionals).post(team::create_professional),
        )
        .route(
            "/team/professionals/{id}",
            get(team::get_professional)
                .put(team::update_professional)
                .delete(team::delete_professional),
        )
        // Auditoria
        .route("/audit", get(audit::search))
}

async fn openapi() -> axum::Json<utoipa::openapi::OpenApi> {
    use utoipa::OpenApi;
    axum::Json(ApiDoc::openapi())
}
