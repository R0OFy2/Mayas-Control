//! API HTTP do Mayas Control.
//!
//! Cada módulo funcional é um submódulo de `routes`. Rotas autenticadas
//! recebem um [`auth::Ctx`], que já traz a [`mayas_db::TenantTx`] do salão e
//! as permissões efetivas; toda rota checa a permissão no servidor (seção
//! 8.2) antes de tocar nos dados.

pub mod auth;
pub mod crypto;
mod error;
pub mod extract;
pub mod integrations;
mod openapi;
mod routes;

/// Rotinas de fundo chamadas pelo servidor.
pub mod jobs {
    pub use crate::integrations::webhooks::{deliver as webhooks, deliver_all as webhooks_all};
    pub use crate::routes::automations::{run, run_all};
    pub use crate::routes::booking::expire_all as expire_deposits;
    pub use crate::routes::finance::auto_settle_all;
    pub use crate::routes::fiscal::retry_all as fiscal_retry_all;
    pub use crate::routes::gallery::rfm_all;
    pub use crate::routes::goals::{evaluate as goals, evaluate_all as goals_all};
    pub use crate::routes::memberships::{run as memberships, run_all as memberships_all};
    pub use crate::routes::mobile::{run as push, run_all as push_all};
    pub use crate::routes::packages::{warn_expiring, warn_expiring_all};
    pub use crate::routes::partners::{
        warn_expiring as contracts_expiring, warn_expiring_all as contracts_expiring_all,
    };
    pub use crate::routes::payouts::run_all as payouts_all;
    pub use crate::routes::reports_v15::{
        send_due as report_schedules, send_due_all as report_schedules_all,
    };
    pub use crate::routes::stock_ops::{alerts as stock_alerts, alerts_all as stock_alerts_all};
    pub use crate::routes::subscription::{run as billing, run_all as billing_all};
}
pub mod storage;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderName, StatusCode};
use mayas_db::PgPool;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

pub use error::{ApiError, ApiResult};
pub use mayas_domain::billing::Prices;
pub use openapi::ApiDoc;

/// Configuração da API lida pelo binário.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// Cookie de sessão só por HTTPS. Desligue apenas em desenvolvimento.
    pub cookie_secure: bool,
    /// Dias de teste gratuito de um salão novo.
    pub trial_days: i64,
    /// Domínio base da página pública (`<slug>.<domínio>`).
    pub public_domain: String,
    /// Pasta dos arquivos enviados (fotos, documentos).
    pub storage_dir: std::path::PathBuf,
    /// Segredo que o banco envia no cabeçalho `x-webhook-token` do webhook Pix.
    /// Sem ele o webhook fica desligado.
    pub pix_webhook_token: Option<String>,
    /// Segredo do app na Meta: confere a assinatura `x-hub-signature-256` dos
    /// avisos de status do WhatsApp. Sem ele o webhook fica desligado.
    pub whatsapp_app_secret: Option<String>,
    /// Texto combinado com a Meta para validar a URL do webhook.
    pub whatsapp_verify_token: Option<String>,
    /// Preços mensais dos planos (env `PLAN_PRICES`, ex.: "solo=4990,equipe=9990").
    pub plan_prices: mayas_domain::billing::Prices,
    /// Segredo do retorno do gateway de cobrança (`x-webhook-token`).
    pub billing_webhook_token: Option<String>,
    /// Chave (32 bytes) que cifra anamneses e documentos (env `DATA_KEY`).
    /// Sem ela, usa uma chave fixa de desenvolvimento.
    pub data_key: Option<[u8; 32]>,
    /// Segredo que o Google manda no `Authorization: Bearer` das chamadas ao
    /// booking server (env `GOOGLE_BOOKING_TOKEN`). Sem ele, desligado.
    pub google_booking_token: Option<String>,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            cookie_secure: true,
            trial_days: 14,
            public_domain: "mayascontrol.com.br".into(),
            storage_dir: std::env::temp_dir().join("mayas-files"),
            pix_webhook_token: None,
            whatsapp_app_secret: None,
            whatsapp_verify_token: None,
            plan_prices: mayas_domain::billing::Prices::default(),
            billing_webhook_token: None,
            data_key: None,
            google_booking_token: None,
        }
    }
}

/// Estado compartilhado entre as rotas.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub version: &'static str,
    pub config: Arc<ApiConfig>,
    pub login_limiter: Arc<auth::Limiter>,
    /// Limite de requisições por chave de API (600 por minuto).
    pub api_limiter: Arc<auth::Limiter>,
    /// Telefones não encontrados no check-in por QR (por tela da recepção).
    pub checkin_limiter: Arc<auth::Limiter>,
    pub storage: storage::Storage,
    pub messenger: Arc<dyn integrations::messaging::Messenger>,
    pub pix: Arc<dyn integrations::pix::PixProvider>,
    pub card: Arc<dyn integrations::card::CardProvider>,
    /// Cartão salvo das assinaturas de clientes (PC-04).
    pub recurring: Arc<dyn integrations::recurring::RecurringCard>,
    pub fiscal: Arc<dyn integrations::fiscal::FiscalProvider>,
    /// Envio de Pix da conta do salão (repasse de comissões, CO-07).
    pub payout: Arc<dyn integrations::payout::PixPayout>,
    pub billing: Arc<dyn integrations::billing::BillingGateway>,
    pub webhooks: Arc<dyn integrations::webhooks::WebhookSender>,
    /// Assistente do suporte com IA (PL-06).
    pub assistant: Arc<dyn integrations::assistant::SupportAssistant>,
    /// Leitura das mensagens do assistente de agendamento no WhatsApp (MK-12).
    pub concierge: Arc<dyn integrations::concierge::BookingAi>,
    /// Publicação no Google e no Instagram (MK-13).
    pub listings: Arc<dyn integrations::listing::ListingPublisher>,
    /// Avisos push do App Profissional.
    pub push: Arc<dyn integrations::push::PushSender>,
    /// Cifra das anamneses e documentos (AN-01 a AN-03).
    pub sealer: Arc<crypto::Sealer>,
}

impl AppState {
    #[must_use]
    pub fn new(pool: PgPool, version: &'static str, config: ApiConfig) -> Self {
        Self {
            pool,
            version,
            storage: storage::Storage::local(config.storage_dir.clone()),
            messenger: Arc::new(integrations::messaging::SimulatedMessenger),
            pix: Arc::new(integrations::pix::SimulatedPix),
            card: Arc::new(integrations::card::SimulatedCard),
            recurring: Arc::new(integrations::recurring::SimulatedRecurring),
            fiscal: Arc::new(integrations::fiscal::SimulatedFiscal),
            payout: Arc::new(integrations::payout::SimulatedPayout),
            billing: Arc::new(integrations::billing::SimulatedBilling),
            webhooks: Arc::new(integrations::webhooks::HttpSender::new()),
            assistant: Arc::new(integrations::assistant::SimulatedAssistant),
            concierge: Arc::new(integrations::concierge::SimulatedAi),
            listings: Arc::new(integrations::listing::SimulatedPublisher),
            push: Arc::new(integrations::push::SimulatedPush::default()),
            sealer: Arc::new(crypto::Sealer::new(config.data_key)),
            config: Arc::new(config),
            login_limiter: Arc::new(auth::Limiter::new(8, Duration::from_secs(15 * 60))),
            api_limiter: Arc::new(auth::Limiter::new(600, Duration::from_secs(60))),
            checkin_limiter: Arc::new(auth::Limiter::new(20, Duration::from_secs(10 * 60))),
        }
    }
}

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Monta o roteador da API, montado em `/api`. Compressão fica no binário,
/// para valer também para a SPA.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(routes::router())
        .fallback(|| async { ApiError::NotFound })
        .with_state(state);

    Router::new().nest("/api", api).layer(
        ServiceBuilder::new()
            .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
            .layer(TraceLayer::new_for_http())
            .layer(PropagateRequestIdLayer::new(REQUEST_ID))
            .layer(TimeoutLayer::with_status_code(
                StatusCode::REQUEST_TIMEOUT,
                Duration::from_secs(15),
            )),
    )
}
