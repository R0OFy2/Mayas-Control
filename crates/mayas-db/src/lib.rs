//! Acesso a dados do Mayas Control.
//!
//! Regra central: **toda leitura ou escrita de dados de salão passa por uma
//! [`TenantTx`]**. Ela abre uma transação, assume o papel `mayas_app` (sujeito
//! a RLS) e grava o tenant com `set_config(..., true)`, o equivalente
//! parametrizável de `SET LOCAL`. Ao fim da transação o Postgres descarta os
//! dois ajustes, então uma conexão devolvida ao pool nunca carrega o tenant
//! da requisição anterior.
//!
//! Os repositórios recebem `&mut TenantTx` e não uma conexão solta, para que
//! o compilador impeça consultar dados de negócio fora do contexto de tenant.

pub mod fmt;
pub mod repo;
mod tenant_tx;

pub use sqlx::PgPool;
pub use tenant_tx::{StaffRead, TenantTx};

use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;

/// Migrações versionadas, embutidas no binário.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("registro não encontrado")]
    NotFound,
    #[error("conflito: o registro já existe ou foi alterado por outra pessoa")]
    Conflict,
    #[error("dado inválido no banco: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

impl DbError {
    /// Converte violação de unicidade em [`DbError::Conflict`].
    pub(crate) fn from_write(err: sqlx::Error) -> Self {
        match &err {
            sqlx::Error::Database(db) if db.is_unique_violation() => Self::Conflict,
            _ => Self::Sqlx(err),
        }
    }
}

pub type DbResult<T> = Result<T, DbError>;

#[derive(Debug, Clone)]
pub struct DbConfig {
    pub url: String,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

impl DbConfig {
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            max_connections: 10,
            acquire_timeout: Duration::from_secs(5),
        }
    }
}

/// Abre o pool de conexões.
pub async fn connect(config: &DbConfig) -> DbResult<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(config.max_connections)
        .acquire_timeout(config.acquire_timeout)
        .connect(&config.url)
        .await?;
    Ok(pool)
}

/// Aplica as migrações pendentes.
pub async fn migrate(pool: &PgPool) -> DbResult<()> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

/// Verificação de saúde: o banco responde?
pub async fn ping(pool: &PgPool) -> DbResult<()> {
    sqlx::query_scalar!("SELECT 1 AS \"one!\"")
        .fetch_one(pool)
        .await?;
    Ok(())
}
