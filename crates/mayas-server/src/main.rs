//! Binário do Mayas Control.
//!
//! Uso:
//! - `mayas-server` roda em primeiro plano (console).
//! - `mayas-server service install|uninstall|start|stop` gerencia o serviço
//!   do Windows (só no Windows; precisa de prompt de administrador).
//! - `mayas-server staff add <email> "<nome>" [admin|support]` cria ou
//!   atualiza alguém da equipe Mayas no backoffice. A senha vem de
//!   `MAYAS_STAFF_PASSWORD` ou é pedida no terminal.
//!
//! Configuração: variáveis de ambiente ou o arquivo `mayas.env` ao lado do
//! executável (variáveis do ambiente têm precedência). Veja `config.rs`.

mod config;
#[cfg(windows)]
mod service;
mod spa;

use std::future::Future;

use anyhow::Context;
use tokio::net::TcpListener;
use tower_http::compression::CompressionLayer;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

fn main() -> anyhow::Result<()> {
    config::load_env_file();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => run_console(),
        Some("service") => service_command(&args[1..]),
        Some("staff") => staff_command(&args[1..]),
        Some("--version" | "-V") => {
            println!("mayas-server {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => anyhow::bail!(
            "comando desconhecido: {other}\nuso: mayas-server [service install|uninstall|start|stop | staff add <email> <nome> [admin|support]]"
        ),
    }
}

#[cfg(windows)]
fn service_command(args: &[String]) -> anyhow::Result<()> {
    service::command(args)
}

#[cfg(not(windows))]
fn service_command(_args: &[String]) -> anyhow::Result<()> {
    anyhow::bail!(
        "o modo serviço só existe no Windows; aqui rode `mayas-server` direto (systemd, etc.)"
    )
}

/// Cria ou atualiza alguém da equipe Mayas (primeiro acesso ao backoffice).
fn staff_command(args: &[String]) -> anyhow::Result<()> {
    let [cmd, email, name, rest @ ..] = args else {
        anyhow::bail!("uso: mayas-server staff add <email> \"<nome>\" [admin|support]");
    };
    anyhow::ensure!(
        cmd == "add",
        "uso: mayas-server staff add <email> \"<nome>\" [admin|support]"
    );
    let role = rest.first().map_or("admin", String::as_str);
    anyhow::ensure!(
        role == "admin" || role == "support",
        "papel deve ser admin ou support"
    );
    let email = email.trim().to_lowercase();
    anyhow::ensure!(email.contains('@'), "e-mail inválido");
    let password = match std::env::var("MAYAS_STAFF_PASSWORD") {
        Ok(p) => p,
        Err(_) => {
            eprint!("Senha (pelo menos 12 caracteres): ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim_end_matches(['\r', '\n']).to_owned()
        }
    };
    anyhow::ensure!(
        password.chars().count() >= 12,
        "a senha precisa de pelo menos 12 caracteres"
    );
    let config = Config::from_env()?;
    runtime()?.block_on(async move {
        let pool = mayas_db::connect(&config.db)
            .await
            .context("falha ao conectar no Postgres")?;
        mayas_db::migrate(&pool)
            .await
            .context("falha ao aplicar migrações")?;
        let hash = mayas_api::auth::hash_password(&password)
            .map_err(|_| anyhow::anyhow!("falha ao gerar o hash"))?;
        let id = mayas_db::repo::ops::upsert_staff(&pool, &email, name.trim(), role, &hash).await?;
        println!("Equipe Mayas: {email} ({role}) pronto. Entre em /backoffice. id={id}");
        anyhow::Ok(())
    })
}

fn run_console() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let _guard = init_tracing(&config)?;
    runtime()?.block_on(serve(config, shutdown_signal()))
}

pub(crate) fn runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("falha ao iniciar o runtime")
}

/// Conecta, migra e serve até `shutdown` completar.
pub(crate) async fn serve(
    config: Config,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let pool = mayas_db::connect(&config.db)
        .await
        .context("falha ao conectar no Postgres")?;
    if config.run_migrations {
        mayas_db::migrate(&pool)
            .await
            .context("falha ao aplicar migrações")?;
        tracing::info!("migrações aplicadas");
    }

    let state = mayas_api::AppState::new(pool, env!("CARGO_PKG_VERSION"), config.api.clone());
    // Fila de mensagens (WhatsApp/e-mail): entrega a cada 30 s.
    {
        let pool = state.pool.clone();
        let messenger = state.messenger.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                tick.tick().await;
                if let Err(e) =
                    mayas_api::integrations::messaging::deliver_pending(&pool, &messenger).await
                {
                    tracing::warn!(error = %e, "falha ao entregar mensagens");
                }
            }
        });
    }
    // Webhooks de saída (PL-02): entrega e reenvio a cada 30 s.
    {
        let pool = state.pool.clone();
        let sender = state.webhooks.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                tick.tick().await;
                if let Err(e) = mayas_api::jobs::webhooks_all(&pool, sender.as_ref()).await {
                    tracing::warn!(error = %e, "falha ao entregar webhooks");
                }
            }
        });
    }
    // Baixa automática dos recebíveis vencidos (cartões), aviso de pacotes e
    // automações de mensagens (lembretes, aniversário...): de hora em hora.
    {
        let pool = state.pool.clone();
        let domain = state.config.public_domain.clone();
        let prices = state.config.plan_prices;
        let billing = state.billing.clone();
        let fiscal = state.fiscal.clone();
        let st = state.clone();
        tokio::spawn(async move {
            // A cada 15 min: o lembrete sai perto do prazo e as diárias na hora escolhida.
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(900));
            loop {
                tick.tick().await;
                match mayas_api::jobs::auto_settle_all(&pool).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(baixados = n, "baixa automática de recebíveis")
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "falha na baixa automática"),
                }
                // Aviso de pacote vencendo (PC-03).
                match mayas_api::jobs::warn_expiring_all(&pool, &domain).await {
                    Ok(n) if n > 0 => tracing::info!(avisos = n, "pacotes vencendo avisados"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "falha no aviso de pacotes"),
                }
                // Reservas online com sinal vencido liberam o horário (MK-03).
                match mayas_api::jobs::expire_deposits(&pool, &domain).await {
                    Ok(n) if n > 0 => tracing::info!(liberados = n, "reservas sem sinal liberadas"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "falha ao liberar reservas sem sinal"),
                }
                // Lembretes e automações (MK-04, MK-05).
                match mayas_api::jobs::run_all(&pool, &domain).await {
                    Ok(n) if n > 0 => tracing::info!(mensagens = n, "automações enfileiradas"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "falha nas automações"),
                }
                // Segmentação RFM das clientes, uma vez por dia (CL-08).
                match mayas_api::jobs::rfm_all(&pool).await {
                    Ok(n) if n > 0 => tracing::info!(saloes = n, "segmentação RFM recalculada"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "falha na segmentação RFM"),
                }
                // Validades e estoque mínimo (ES-02).
                match mayas_api::jobs::stock_alerts_all(&pool).await {
                    Ok(n) if n > 0 => tracing::info!(avisos = n, "avisos de estoque"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha nos avisos de estoque"),
                }
                // Metas atingidas e bônus do mês encerrado (CO-08).
                match mayas_api::jobs::goals_all(&pool).await {
                    Ok(n) if n > 0 => tracing::info!(metas = n, "metas avaliadas"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha na avaliação de metas"),
                }
                // Contratos de parceria vencendo (CO-09).
                match mayas_api::jobs::contracts_expiring_all(&pool).await {
                    Ok(n) if n > 0 => tracing::info!(contratos = n, "contratos vencendo avisados"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha no aviso de contratos"),
                }
                // Relatórios agendados por e-mail (RL-07).
                match mayas_api::jobs::report_schedules_all(&pool, &domain).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(relatorios = n, "relatórios agendados enviados")
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha no envio de relatórios agendados"),
                }
                // Notas fiscais que ficaram em processamento (FN-11).
                match mayas_api::jobs::fiscal_retry_all(&pool, fiscal.as_ref()).await {
                    Ok(n) if n > 0 => tracing::info!(notas = n, "notas fiscais reenviadas"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha ao reenviar notas fiscais"),
                }
                // Repasses por Pix que ficaram em processamento no banco (CO-07).
                match mayas_api::jobs::payouts_all(&st).await {
                    Ok(n) if n > 0 => tracing::info!(repasses = n, "repasses Pix conferidos"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha na rotina de repasses"),
                }
                // Avisos push do App Profissional.
                match mayas_api::jobs::push_all(&st).await {
                    Ok(n) if n > 0 => tracing::info!(avisos = n, "avisos push enviados"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = ?e, "falha na rotina de avisos push"),
                }
                // Assinaturas das clientes: renovação, cartão e atraso (PC-04).
                match mayas_api::jobs::memberships_all(&st).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(assinaturas = n, "rotina de assinaturas de clientes")
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = ?e, "falha na rotina de assinaturas de clientes")
                    }
                }
                // Assinatura: faturas, avisos, carência e modo leitura (CF-04, CF-05).
                if let Err(e) = mayas_api::jobs::billing_all(&pool, &prices, billing.as_ref()).await
                {
                    tracing::warn!(error = %e, "falha na rotina de cobrança da assinatura");
                }
            }
        });
    }
    let app = mayas_api::router(state.clone())
        .fallback(spa::serve)
        .layer(CompressionLayer::new());

    let listener = TcpListener::bind(&config.bind_addr)
        .await
        .with_context(|| format!("falha ao abrir {}", config.bind_addr))?;
    tracing::info!(addr = %config.bind_addr, "Mayas Control no ar");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await?;
    tracing::info!("encerrado");
    Ok(())
}

/// Logs no console ou, com `LOG_DIR`, em arquivo diário (`mayas.log.AAAA-MM-DD`).
/// O guard precisa viver até o fim do processo para não perder linhas.
pub(crate) fn init_tracing(config: &Config) -> anyhow::Result<Option<WorkerGuard>> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,mayas=debug,tower_http=info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if let Some(dir) = &config.log_dir {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("falha ao criar a pasta de logs {}", dir.display()))?;
        let appender = tracing_appender::rolling::daily(dir, "mayas.log");
        let (writer, guard) = tracing_appender::non_blocking(appender);
        let builder = builder.with_writer(writer).with_ansi(false);
        if config.json_logs {
            builder.json().init();
        } else {
            builder.init();
        }
        Ok(Some(guard))
    } else {
        if config.json_logs {
            builder.json().init();
        } else {
            builder.init();
        }
        Ok(None)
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
