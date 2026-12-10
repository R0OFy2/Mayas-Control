use std::path::PathBuf;

use anyhow::Context;
use mayas_db::DbConfig;

/// Nome do arquivo de configuração procurado ao lado do executável.
pub const ENV_FILE: &str = "mayas.env";

/// Configuração lida do ambiente.
///
/// - `DATABASE_URL` (obrigatória)
/// - `BIND_ADDR` (padrão `0.0.0.0:8080`)
/// - `DATABASE_MAX_CONNECTIONS` (padrão 10)
/// - `RUN_MIGRATIONS` (padrão `true`)
/// - `LOG_FORMAT` = `json` | `pretty` (padrão `pretty`)
/// - `LOG_DIR` grava logs em arquivo diário nessa pasta (relativa ao executável)
/// - `RUST_LOG` (padrão `info,mayas=debug,tower_http=info`)
pub struct Config {
    pub db: DbConfig,
    pub bind_addr: String,
    pub run_migrations: bool,
    pub json_logs: bool,
    pub api: mayas_api::ApiConfig,
    pub log_dir: Option<PathBuf>,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let url = std::env::var("DATABASE_URL")
            .with_context(|| format!("defina DATABASE_URL no ambiente ou em {ENV_FILE}"))?;
        let mut db = DbConfig::new(url);
        if let Ok(v) = std::env::var("DATABASE_MAX_CONNECTIONS") {
            db.max_connections = v.parse().context("DATABASE_MAX_CONNECTIONS inválido")?;
        }
        let log_dir = std::env::var("LOG_DIR")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|v| relative_to_exe(PathBuf::from(v)));
        Ok(Self {
            db,
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            run_migrations: env_bool("RUN_MIGRATIONS", true),
            json_logs: std::env::var("LOG_FORMAT").is_ok_and(|v| v == "json"),
            api: mayas_api::ApiConfig {
                cookie_secure: env_bool("COOKIE_SECURE", true),
                trial_days: std::env::var("TRIAL_DAYS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(14),
                public_domain: std::env::var("PUBLIC_DOMAIN")
                    .unwrap_or_else(|_| "mayascontrol.com.br".into()),
                storage_dir: std::env::var("STORAGE_DIR")
                    .map_or_else(|_| std::path::PathBuf::from("data/arquivos"), Into::into),
                google_booking_token: std::env::var("GOOGLE_BOOKING_TOKEN")
                    .ok()
                    .filter(|v| v.len() >= 16),
                pix_webhook_token: std::env::var("PIX_WEBHOOK_TOKEN")
                    .ok()
                    .filter(|v| v.len() >= 16),
                whatsapp_app_secret: std::env::var("WHATSAPP_APP_SECRET")
                    .ok()
                    .filter(|v| !v.is_empty()),
                whatsapp_verify_token: std::env::var("WHATSAPP_VERIFY_TOKEN")
                    .ok()
                    .filter(|v| !v.is_empty()),
                plan_prices: std::env::var("PLAN_PRICES")
                    .map(|v| mayas_api::Prices::parse(&v))
                    .unwrap_or_default(),
                billing_webhook_token: std::env::var("BILLING_WEBHOOK_TOKEN")
                    .ok()
                    .filter(|v| v.len() >= 16),
                data_key: data_key()?,
            },
            log_dir,
        })
    }
}

/// Carrega `mayas.env` da pasta do executável e, em seguida, da pasta atual.
/// Um serviço do Windows roda com a pasta atual em `System32`, por isso a
/// pasta do executável vem primeiro. Variáveis já definidas não são trocadas.
pub fn load_env_file() {
    if let Some(dir) = exe_dir() {
        let _ = dotenvy::from_path(dir.join(ENV_FILE));
    }
    let _ = dotenvy::from_filename(ENV_FILE);
    let _ = dotenvy::dotenv();
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
}

fn relative_to_exe(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        exe_dir().map_or(path.clone(), |d| d.join(&path))
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(v.as_str(), "1" | "true" | "yes"),
        Err(_) => default,
    }
}

/// `DATA_KEY`: 64 caracteres hexadecimais. Obrigatória em produção
/// (COOKIE_SECURE ligado): anamneses e documentos são cifrados com ela.
fn data_key() -> anyhow::Result<Option<[u8; 32]>> {
    match std::env::var("DATA_KEY")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    {
        Some(v) => {
            let bytes =
                hex::decode(&v).context("DATA_KEY precisa ser hexadecimal (64 caracteres)")?;
            let key: [u8; 32] = bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("DATA_KEY precisa ter 64 caracteres hexadecimais"))?;
            Ok(Some(key))
        }
        None if env_bool("COOKIE_SECURE", true) => anyhow::bail!(
            "defina DATA_KEY (64 caracteres hexadecimais) no ambiente ou em {ENV_FILE}: ela cifra anamneses e documentos. O install.ps1 gera uma."
        ),
        None => Ok(None),
    }
}
