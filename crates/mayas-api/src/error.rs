use std::borrow::Cow;

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// Erro padrão da API. O corpo é sempre
/// `{ "error": código, "message": texto, "field"?: campo }` e nunca expõe
/// detalhes internos.
#[derive(Debug)]
pub enum ApiError {
    /// 400: dado inválido; `field` indica o campo do formulário.
    Invalid {
        field: Option<&'static str>,
        message: Cow<'static, str>,
    },
    /// 401: sem sessão ou sessão expirada.
    Unauthorized,
    /// 403: o perfil de acesso não permite a ação.
    Forbidden,
    /// 402: a assinatura está em atraso ou em modo leitura (CF-05).
    ReadOnly,
    NotFound,
    Conflict,
    /// 409 com mensagem de negócio específica.
    Rule(Cow<'static, str>),
    /// 409 de horário ocupado na agenda: o front oferece encaixe (AG-05).
    Clash(Cow<'static, str>),
    /// 429: proteção contra força bruta / limite de taxa.
    TooManyRequests,
    Unavailable,
    Internal,
}

#[derive(Serialize)]
struct Body<'a> {
    error: &'static str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
}

impl ApiError {
    pub fn invalid(field: &'static str, message: impl Into<Cow<'static, str>>) -> Self {
        Self::Invalid {
            field: Some(field),
            message: message.into(),
        }
    }

    pub fn bad(message: impl Into<Cow<'static, str>>) -> Self {
        Self::Invalid {
            field: None,
            message: message.into(),
        }
    }

    pub fn rule(message: impl Into<Cow<'static, str>>) -> Self {
        Self::Rule(message.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error, message, field): (StatusCode, &'static str, Cow<'static, str>, _) =
            match self {
                Self::Invalid { field, message } => {
                    (StatusCode::BAD_REQUEST, "invalid", message, field)
                }
                Self::Unauthorized => (
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "Entre na sua conta para continuar.".into(),
                    None,
                ),
                Self::Forbidden => (
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Seu perfil de acesso não permite esta ação.".into(),
                    None,
                ),
                Self::ReadOnly => (
                    StatusCode::PAYMENT_REQUIRED,
                    "read_only",
                    "A assinatura está pendente: esta área está em modo leitura até o pagamento."
                        .into(),
                    None,
                ),
                Self::NotFound => (
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Recurso não encontrado.".into(),
                    None,
                ),
                Self::Conflict => (
                    StatusCode::CONFLICT,
                    "conflict",
                    "O registro foi alterado por outra pessoa. Recarregue e tente de novo.".into(),
                    None,
                ),
                Self::Rule(message) => (StatusCode::CONFLICT, "rule", message, None),
                Self::Clash(message) => (StatusCode::CONFLICT, "clash", message, None),
                Self::TooManyRequests => (
                    StatusCode::TOO_MANY_REQUESTS,
                    "too_many_requests",
                    "Muitas tentativas. Espere alguns minutos e tente de novo.".into(),
                    None,
                ),
                Self::Unavailable => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "Serviço temporariamente indisponível.".into(),
                    None,
                ),
                Self::Internal => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "Algo deu errado do nosso lado.".into(),
                    None,
                ),
            };
        (
            status,
            Json(Body {
                error,
                message: &message,
                field,
            }),
        )
            .into_response()
    }
}

impl From<mayas_db::DbError> for ApiError {
    fn from(err: mayas_db::DbError) -> Self {
        match err {
            mayas_db::DbError::NotFound => Self::NotFound,
            mayas_db::DbError::Conflict => Self::Conflict,
            mayas_db::DbError::Sqlx(sqlx_err) => match &sqlx_err {
                sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
                    Self::bad("Um dos registros informados não existe.")
                }
                sqlx::Error::Database(db) if db.is_check_violation() => {
                    tracing::debug!(error = %sqlx_err, "check violado");
                    Self::bad("Algum valor informado é inválido.")
                }
                sqlx::Error::Database(db) if db.is_unique_violation() => Self::Conflict,
                _ => {
                    tracing::error!(error = %sqlx_err, "erro de banco");
                    Self::Internal
                }
            },
            other => {
                tracing::error!(error = %other, "erro de banco");
                Self::Internal
            }
        }
    }
}

impl From<mayas_domain::MoneyError> for ApiError {
    fn from(err: mayas_domain::MoneyError) -> Self {
        Self::bad(err.to_string())
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rej: JsonRejection) -> Self {
        Self::bad(format!("Corpo da requisição inválido: {}", rej.body_text()))
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rej: QueryRejection) -> Self {
        Self::bad(format!("Parâmetros inválidos: {}", rej.body_text()))
    }
}

impl From<PathRejection> for ApiError {
    fn from(_: PathRejection) -> Self {
        Self::NotFound
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
