//! App Recepção: abre o Mayas Control numa janela própria e liga o agente
//! local (127.0.0.1:17777) que fala com a impressora térmica, a gaveta e a
//! maquininha. Sem internet, mostra a página de "sem conexão" e tenta de novo.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mayas_devices::agent::{self, Agent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

/// Endereço do sistema (pode mudar em `config.json` ou `MAYAS_APP_URL`).
fn app_url(dir: Option<&std::path::Path>) -> url::Url {
    let from_file = dir
        .map(|d| d.join("app.json"))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("app_url").and_then(|u| u.as_str()).map(str::to_owned));
    let raw = std::env::var("MAYAS_APP_URL")
        .ok()
        .or(from_file)
        .unwrap_or_else(|| "https://mayascontrol.com.br/agenda".into());
    url::Url::parse(&raw).unwrap_or_else(|_| {
        url::Url::parse("https://mayascontrol.com.br/agenda").expect("url padrão")
    })
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_config_dir().ok();
            let domain =
                std::env::var("MAYAS_DOMAIN").unwrap_or_else(|_| "mayascontrol.com.br".into());
            let a = Agent::load(dir.as_ref().map(|d| d.join("config.json")), &domain);
            tauri::async_runtime::spawn(async move {
                if let Err(e) = agent::serve(a, agent::DEFAULT_PORT).await {
                    eprintln!("agente da recepção: {e}");
                }
            });
            let url = app_url(dir.as_deref());
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("Mayas Control · Recepção")
                .inner_size(1280.0, 800.0)
                .min_inner_size(900.0, 600.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("erro ao abrir o App Recepção");
}
