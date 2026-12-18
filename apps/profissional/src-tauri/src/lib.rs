//! App Profissional: abre a "Minha agenda" do Mayas Control numa janela própria
//! (Android, iOS e desktop) e entrega à página o token de avisos push do
//! aparelho em `window.__MAYAS_PUSH__`, que a tela usa para cadastrar o aparelho.
//!
//! O token vem de `push.json` na pasta de configuração do app (gravado pela
//! camada nativa do provedor de push, a decisão em aberto da seção 10.3:
//! FCM/APNs) ou, para desenvolvimento, das variáveis `MAYAS_PUSH_TOKEN` e
//! `MAYAS_PUSH_PLATFORM`.

use std::path::Path;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

const DEFAULT_URL: &str = "https://mayascontrol.com.br/minha-agenda";

/// Aparelho que recebe avisos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushInfo {
    pub platform: String,
    pub token: String,
    pub label: String,
}

/// Lê `push.json` (`{"platform","token","label"}`); o ambiente sobrescreve.
#[must_use]
pub fn push_info(dir: Option<&Path>, env: impl Fn(&str) -> Option<String>) -> Option<PushInfo> {
    let file = dir
        .map(|d| d.join("push.json"))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let field = |name: &str| {
        file.as_ref()
            .and_then(|v| v.get(name))
            .and_then(|v| v.as_str())
            .map(str::to_owned)
    };
    let token = env("MAYAS_PUSH_TOKEN").or_else(|| field("token"))?;
    let platform = env("MAYAS_PUSH_PLATFORM")
        .or_else(|| field("platform"))
        .unwrap_or_else(|| default_platform().into());
    if !["android", "ios"].contains(&platform.as_str()) || token.trim().len() < 8 {
        return None;
    }
    Some(PushInfo {
        platform,
        token: token.trim().to_owned(),
        label: field("label").unwrap_or_else(|| "Celular".into()),
    })
}

const fn default_platform() -> &'static str {
    if cfg!(target_os = "ios") { "ios" } else { "android" }
}

/// Script que roda antes da página carregar. Os valores vão como JSON, então
/// aspas e quebras de linha no token não escapam do texto.
#[must_use]
pub fn init_script(info: &PushInfo) -> String {
    let v = serde_json::json!({
        "platform": info.platform, "token": info.token, "label": info.label
    });
    format!("window.__MAYAS_PUSH__ = {v};")
}

/// Endereço da agenda: `MAYAS_APP_URL`, `app.json` ou o padrão.
#[must_use]
pub fn app_url(dir: Option<&Path>, env: impl Fn(&str) -> Option<String>) -> url::Url {
    let from_file = dir
        .map(|d| d.join("app.json"))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("app_url").and_then(|u| u.as_str()).map(str::to_owned));
    let raw = env("MAYAS_APP_URL").or(from_file).unwrap_or_else(|| DEFAULT_URL.into());
    match url::Url::parse(&raw) {
        Ok(u) if u.scheme() == "https" || u.host_str() == Some("localhost") => u,
        _ => url::Url::parse(DEFAULT_URL).expect("url padrão"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_config_dir().ok();
            let env = |k: &str| std::env::var(k).ok();
            let url = app_url(dir.as_deref(), env);
            let mut w = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("Mayas Profissional");
            if let Some(info) = push_info(dir.as_deref(), env) {
                w = w.initialization_script(init_script(&info));
            }
            #[cfg(desktop)]
            {
                w = w.inner_size(420.0, 860.0);
            }
            w.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("erro ao abrir o App Profissional");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn token_do_ambiente_vira_script_com_json() {
        let env = |k: &str| match k {
            "MAYAS_PUSH_TOKEN" => Some("abc\"123\n456".to_string()),
            "MAYAS_PUSH_PLATFORM" => Some("ios".to_string()),
            _ => None,
        };
        let info = push_info(None, env).expect("aparelho");
        assert_eq!(info.platform, "ios");
        let s = init_script(&info);
        assert!(s.starts_with("window.__MAYAS_PUSH__ = {"));
        assert!(!s.contains('\n'), "quebra de linha escapada");
        assert!(s.contains(r#"abc\"123\n456"#));
    }

    #[test]
    fn sem_token_ou_com_plataforma_invalida_nao_ha_aparelho() {
        assert!(push_info(None, no_env).is_none());
        let curto = |k: &str| (k == "MAYAS_PUSH_TOKEN").then(|| "curto".to_string());
        assert!(push_info(None, curto).is_none());
        let ruim = |k: &str| match k {
            "MAYAS_PUSH_TOKEN" => Some("token-comprido-ok".to_string()),
            "MAYAS_PUSH_PLATFORM" => Some("web".to_string()),
            _ => None,
        };
        assert!(push_info(None, ruim).is_none());
    }

    #[test]
    fn arquivo_push_json_e_lido_e_o_ambiente_manda() {
        let dir = std::env::temp_dir().join(format!("mayas-push-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("push.json"),
            r#"{"platform":"android","token":"do-arquivo-0001","label":"Pixel da Ana"}"#,
        )
        .unwrap();
        let info = push_info(Some(&dir), no_env).unwrap();
        assert_eq!((info.platform.as_str(), info.label.as_str()), ("android", "Pixel da Ana"));
        assert_eq!(info.token, "do-arquivo-0001");
        let env = |k: &str| (k == "MAYAS_PUSH_TOKEN").then(|| "do-ambiente-0002".to_string());
        assert_eq!(push_info(Some(&dir), env).unwrap().token, "do-ambiente-0002");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn endereco_so_aceita_https_ou_localhost() {
        let http = |k: &str| (k == "MAYAS_APP_URL").then(|| "http://evil.example/x".to_string());
        assert_eq!(app_url(None, http).as_str(), DEFAULT_URL);
        let ok = |k: &str| (k == "MAYAS_APP_URL").then(|| "https://salao.exemplo.com.br/minha-agenda".to_string());
        assert_eq!(app_url(None, ok).host_str(), Some("salao.exemplo.com.br"));
        let local = |k: &str| (k == "MAYAS_APP_URL").then(|| "http://localhost:5173/minha-agenda".to_string());
        assert_eq!(app_url(None, local).host_str(), Some("localhost"));
        assert_eq!(app_url(None, no_env).as_str(), DEFAULT_URL);
    }
}
