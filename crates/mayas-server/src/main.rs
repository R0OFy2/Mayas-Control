//! Binário do Mayas Control.
//!
//! Variáveis de ambiente:
//! - `DATABASE_URL` (obrigatória)
//! - `BIND_ADDR` (padrão `0.0.0.0:8080`)
//! - `DATABASE_MAX_CONNECTIONS` (padrão 10)
//! - `RUN_MIGRATIONS` (padrão `true`)
//! - `LOG_FORMAT` = `json` | `pretty` (padrão `pretty`)
//! - `RUST_LOG` (padrão `info,mayas=debug`)

mod config;
mod spa;

use anyhow::Context;
use tokio::net::TcpListener;
use tower_http::compression::CompressionLayer;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    init_tracing(&config);

    let pool = mayas_db::connect(&config.db)
        .await
        .context("falha ao conectar no Postgres")?;
    if config.run_migrations {
        mayas_db::migrate(&pool)
            .await
            .context("falha ao aplicar migrações")?;
        tracing::info!("migrações aplicadas");
    }

    let state = mayas_api::AppState {
        pool,
        version: env!("CARGO_PKG_VERSION"),
    };
    let app = mayas_api::router(state)
        .fallback(spa::serve)
        .layer(CompressionLayer::new());

    let listener = TcpListener::bind(&config.bind_addr)
        .await
        .with_context(|| format!("falha ao abrir {}", config.bind_addr))?;
    tracing::info!(addr = %config.bind_addr, "Mayas Control no ar");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

fn init_tracing(config: &Config) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,mayas=debug,tower_http=info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if config.json_logs {
        builder.json().init();
    } else {
        builder.init();
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("encerrando");
}
