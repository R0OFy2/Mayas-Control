//! `mayas-agente`: o agente da recepção sem a janela do app (para quem usa
//! o Mayas Control no navegador e só quer a impressora e a gaveta).

use mayas_devices::agent::{self, Agent};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let path = std::env::var_os("MAYAS_AGENT_CONFIG")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
            Some(
                std::path::PathBuf::from(base)
                    .join(".mayas-recepcao")
                    .join("config.json"),
            )
        });
    let domain = std::env::var("MAYAS_DOMAIN").unwrap_or_else(|_| "mayascontrol.com.br".into());
    let port = std::env::var("MAYAS_AGENT_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(agent::DEFAULT_PORT);
    agent::serve(Agent::load(path, &domain), port).await
}
