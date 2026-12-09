use anyhow::Context;
use mayas_db::DbConfig;

pub struct Config {
    pub db: DbConfig,
    pub bind_addr: String,
    pub run_migrations: bool,
    pub json_logs: bool,
    pub api: mayas_api::ApiConfig,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let url = std::env::var("DATABASE_URL").context("defina DATABASE_URL")?;
        let mut db = DbConfig::new(url);
        if let Ok(v) = std::env::var("DATABASE_MAX_CONNECTIONS") {
            db.max_connections = v.parse().context("DATABASE_MAX_CONNECTIONS inválido")?;
        }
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
            },
        })
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(v.as_str(), "1" | "true" | "yes"),
        Err(_) => default,
    }
}
