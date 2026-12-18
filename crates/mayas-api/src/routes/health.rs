use axum::Json;
use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{ApiError, AppState};

#[derive(Debug, Serialize, ToSchema)]
pub struct Health {
    /// Sempre "ok" quando a resposta é 200.
    pub status: &'static str,
    /// Versão do binário.
    pub version: &'static str,
}

/// Saúde do serviço: responde 200 se o banco estiver acessível.
#[utoipa::path(
    get,
    path = "/api/health",
    responses(
        (status = 200, description = "Serviço saudável", body = Health),
        (status = 503, description = "Banco indisponível")
    )
)]
pub async fn health(State(state): State<AppState>) -> Result<Json<Health>, ApiError> {
    mayas_db::ping(&state.pool).await.map_err(|err| {
        tracing::warn!(error = %err, "health: banco indisponível");
        ApiError::Unavailable
    })?;
    Ok(Json(Health {
        status: "ok",
        version: state.version,
    }))
}
