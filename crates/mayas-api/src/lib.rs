//! API HTTP do Mayas Control.
//!
//! Por enquanto só expõe saúde e o contrato OpenAPI. Os módulos funcionais
//! (agenda, clientes, comandas...) entram como submódulos de `routes`, cada
//! um abrindo uma [`mayas_db::TenantTx`] a partir do contexto autenticado.

mod error;
mod routes;

use std::time::Duration;

use axum::Router;
use axum::http::{HeaderName, StatusCode};
use mayas_db::PgPool;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;

pub use error::ApiError;

/// Estado compartilhado entre as rotas.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub version: &'static str,
}

#[derive(OpenApi)]
#[openapi(
    info(title = "Mayas Control API", description = "API do Mayas Control"),
    paths(routes::health::health),
    components(schemas(routes::health::Health))
)]
pub struct ApiDoc;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Monta o roteador da API, montado em `/api`. Compressão fica no binário,
/// para valer também para a SPA.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(routes::router())
        .fallback(|| async { ApiError::NotFound })
        .with_state(state);

    Router::new().nest("/api", api).layer(
        ServiceBuilder::new()
            .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
            .layer(TraceLayer::new_for_http())
            .layer(PropagateRequestIdLayer::new(REQUEST_ID))
            .layer(TimeoutLayer::with_status_code(
                StatusCode::REQUEST_TIMEOUT,
                Duration::from_secs(15),
            )),
    )
}
