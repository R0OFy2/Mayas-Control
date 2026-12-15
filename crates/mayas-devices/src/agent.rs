//! Servidor HTTP local (127.0.0.1:17777) que a tela do Mayas Control chama
//! para imprimir, abrir a gaveta e cobrar na maquininha. Roda dentro do App
//! Recepção (Tauri) ou sozinho (`mayas-agente`), e só aceita chamadas das
//! origens permitidas: um site qualquer não abre a gaveta do salão.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::escpos::DRAWER_KICK;
use crate::printer::{self, PrinterConfig, Spool};
use crate::receipt::{self, Receipt};
use crate::terminal::{CardTerminal, ChargeRequest, SimulatedTerminal, TerminalError};

pub const DEFAULT_PORT: u16 = 17777;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminalKind {
    None,
    Simulated,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentConfig {
    pub printer: PrinterConfig,
    /// Abre a gaveta ao imprimir recibo pago em dinheiro.
    pub drawer_on_cash: bool,
    /// Imprime o recibo sozinho ao faturar.
    pub print_on_bill: bool,
    pub terminal: TerminalKind,
    /// Origens extras além do domínio do Mayas e de localhost.
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            printer: PrinterConfig::None,
            drawer_on_cash: true,
            print_on_bill: false,
            terminal: TerminalKind::None,
            allowed_origins: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct Agent {
    pub config: Arc<RwLock<AgentConfig>>,
    pub path: Option<PathBuf>,
    pub spool: Spool,
    pub terminal: Arc<dyn CardTerminal>,
    /// Domínio do Mayas (`mayascontrol.com.br`): ele e os subdomínios podem chamar.
    pub domain: String,
}

impl Agent {
    /// Lê a configuração do arquivo (ou usa a padrão).
    #[must_use]
    pub fn load(path: Option<PathBuf>, domain: &str) -> Self {
        let config = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            config: Arc::new(RwLock::new(config)),
            path,
            spool: Spool::default(),
            terminal: Arc::new(SimulatedTerminal::new(2)),
            domain: domain.to_string(),
        }
    }

    fn cfg(&self) -> AgentConfig {
        self.config.read().map(|c| c.clone()).unwrap_or_default()
    }

    fn origin_ok(&self, origin: &str) -> bool {
        let local = [
            "http://localhost",
            "http://127.0.0.1",
            "tauri://localhost",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ];
        if local
            .iter()
            .any(|l| origin == *l || origin.starts_with(&format!("{l}:")))
        {
            return true;
        }
        let d = &self.domain;
        if origin == format!("https://{d}")
            || (origin.starts_with("https://") && origin.ends_with(&format!(".{d}")))
        {
            return true;
        }
        self.cfg().allowed_origins.iter().any(|o| o == origin)
    }
}

/// Erro em JSON no mesmo formato da API (`error`, `message`).
struct Fail(StatusCode, &'static str, String);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1, "message": self.2}))).into_response()
    }
}

impl From<TerminalError> for Fail {
    fn from(e: TerminalError) -> Self {
        let s = match e {
            TerminalError::NotFound => StatusCode::NOT_FOUND,
            TerminalError::Amount | TerminalError::Installments => StatusCode::BAD_REQUEST,
            TerminalError::Busy | TerminalError::Finished => StatusCode::CONFLICT,
        };
        Self(s, "terminal", e.to_string())
    }
}

async fn guard(State(a): State<Agent>, req: Request, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if let Some(o) = &origin
        && !a.origin_ok(o)
    {
        return Fail(
            StatusCode::FORBIDDEN,
            "origin",
            "Origem não autorizada.".into(),
        )
        .into_response();
    }
    let preflight = req.method() == Method::OPTIONS;
    let mut res = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    if let Some(o) = origin
        && let Ok(v) = HeaderValue::from_str(&o)
    {
        let h = res.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type"),
        );
        // Chrome: site público chamando a rede local (Private Network Access).
        h.insert(
            "access-control-allow-private-network",
            HeaderValue::from_static("true"),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
    }
    res
}

#[derive(Serialize)]
struct Status {
    version: &'static str,
    printer: bool,
    paper: Option<crate::escpos::Paper>,
    terminal: Option<&'static str>,
    config: AgentConfig,
}

async fn status(State(a): State<Agent>) -> Json<Status> {
    let c = a.cfg();
    Json(Status {
        version: VERSION,
        printer: c.printer.paper().is_some(),
        paper: c.printer.paper(),
        terminal: (c.terminal != TerminalKind::None).then(|| a.terminal.name()),
        config: c,
    })
}

async fn put_config(
    State(a): State<Agent>,
    Json(c): Json<AgentConfig>,
) -> Result<Json<AgentConfig>, Fail> {
    if let PrinterConfig::Network { address, .. } | PrinterConfig::Device { path: address, .. } =
        &c.printer
        && (address.trim().is_empty() || address.len() > 200)
    {
        return Err(Fail(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Informe o endereço da impressora.".into(),
        ));
    }
    if let Some(p) = &a.path {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let b = serde_json::to_vec_pretty(&c).unwrap_or_default();
        std::fs::write(p, b).map_err(|e| {
            Fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "io",
                format!("Não foi possível salvar: {e}"),
            )
        })?;
    }
    if let Ok(mut w) = a.config.write() {
        *w = c.clone();
    }
    Ok(Json(c))
}

async fn send(a: &Agent, bytes: Vec<u8>) -> Result<StatusCode, Fail> {
    let cfg = a.cfg().printer;
    let spool = a.spool.clone();
    tokio::task::spawn_blocking(move || printer::send(&cfg, &spool, &bytes))
        .await
        .map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, "print", e.to_string()))?
        .map_err(|e| {
            let s = if matches!(e, printer::PrintError::NotConfigured) {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_GATEWAY
            };
            Fail(s, "print", e.to_string())
        })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PrintReceipt {
    receipt: Receipt,
    /// Abrir a gaveta junto (ex.: pago em dinheiro). Ausente = regra dos ajustes.
    open_drawer: Option<bool>,
    #[serde(default)]
    paid_cash: bool,
}

async fn print_receipt(
    State(a): State<Agent>,
    Json(p): Json<PrintReceipt>,
) -> Result<StatusCode, Fail> {
    let c = a.cfg();
    let paper = c.printer.paper().ok_or_else(|| {
        Fail(
            StatusCode::CONFLICT,
            "print",
            "Nenhuma impressora configurada.".into(),
        )
    })?;
    let drawer = p.open_drawer.unwrap_or(c.drawer_on_cash && p.paid_cash);
    send(&a, receipt::render(&p.receipt, paper, drawer)).await
}

async fn print_test(State(a): State<Agent>) -> Result<StatusCode, Fail> {
    let paper = a.cfg().printer.paper().ok_or_else(|| {
        Fail(
            StatusCode::CONFLICT,
            "print",
            "Nenhuma impressora configurada.".into(),
        )
    })?;
    send(&a, receipt::test_page(paper)).await
}

async fn drawer(State(a): State<Agent>) -> Result<StatusCode, Fail> {
    send(&a, DRAWER_KICK.to_vec()).await
}

fn terminal(a: &Agent) -> Result<Arc<dyn CardTerminal>, Fail> {
    if a.cfg().terminal == TerminalKind::None {
        return Err(Fail(
            StatusCode::CONFLICT,
            "terminal",
            "Nenhuma maquininha configurada.".into(),
        ));
    }
    Ok(a.terminal.clone())
}

async fn card_start(
    State(a): State<Agent>,
    Json(r): Json<ChargeRequest>,
) -> Result<(StatusCode, Json<crate::terminal::Charge>), Fail> {
    Ok((StatusCode::CREATED, Json(terminal(&a)?.start(r)?)))
}

async fn card_status(
    State(a): State<Agent>,
    Path(id): Path<Uuid>,
) -> Result<Json<crate::terminal::Charge>, Fail> {
    Ok(Json(terminal(&a)?.status(id)?))
}

async fn card_cancel(
    State(a): State<Agent>,
    Path(id): Path<Uuid>,
) -> Result<Json<crate::terminal::Charge>, Fail> {
    Ok(Json(terminal(&a)?.cancel(id)?))
}

/// Modo demonstração: texto da última impressão (para conferir na tela).
async fn last_prints(State(a): State<Agent>) -> Json<serde_json::Value> {
    let last = a.spool.last().map(|b| crate::escpos::preview(&b));
    Json(json!({ "count": a.spool.len(), "last": last }))
}

pub fn router(a: Agent) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/config", axum::routing::put(put_config))
        .route("/print/receipt", post(print_receipt))
        .route("/print/test", post(print_test))
        .route("/print/spool", get(last_prints))
        .route("/drawer", post(drawer))
        .route("/card/charges", post(card_start))
        .route("/card/charges/{id}", get(card_status))
        .route("/card/charges/{id}/cancel", post(card_cancel))
        .fallback(|| async {
            Fail(
                StatusCode::NOT_FOUND,
                "not_found",
                "Rota desconhecida.".into(),
            )
        })
        .layer(middleware::from_fn_with_state(a.clone(), guard))
        .with_state(a)
}

/// Sobe o agente em 127.0.0.1 (nunca em outra interface).
///
/// # Errors
/// Porta ocupada (outro agente aberto).
pub async fn serve(a: Agent, port: u16) -> anyhow::Result<()> {
    let l = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!(port, "agente da recepção no ar");
    axum::serve(l, router(a)).await?;
    Ok(())
}
