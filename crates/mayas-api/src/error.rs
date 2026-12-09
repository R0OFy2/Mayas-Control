use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// Erro padrão da API. O corpo é sempre `{ "error": código, "message": texto }`
/// e nunca expõe detalhes internos.
#[derive(Debug)]
pub enum ApiError {
    NotFound,
    Conflict,
    Unavailable,
    Internal,
}

#[derive(Serialize)]
struct Body {
    error: &'static str,
    message: &'static str,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error, message) = match self {
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "Recurso não encontrado.",
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "conflict",
                "O registro foi alterado por outra pessoa. Recarregue e tente de novo.",
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "Serviço temporariamente indisponível.",
            ),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Algo deu errado do nosso lado.",
            ),
        };
        (status, Json(Body { error, message })).into_response()
    }
}

impl From<mayas_db::DbError> for ApiError {
    fn from(err: mayas_db::DbError) -> Self {
        match err {
            mayas_db::DbError::NotFound => Self::NotFound,
            mayas_db::DbError::Conflict => Self::Conflict,
            other => {
                tracing::error!(error = %other, "erro de banco");
                Self::Internal
            }
        }
    }
}
