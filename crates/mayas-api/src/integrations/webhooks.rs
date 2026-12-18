//! Webhooks de saída (PL-02): cada entrega leva o cabeçalho
//! `Mayas-Signature: t=<unix>,v1=<hex>`, onde `v1` é o HMAC-SHA256 de
//! `"<t>.<corpo>"` com o segredo do destino. Falhas voltam para a fila com
//! espera crescente; depois de [`MAX_ATTEMPTS`] a entrega é dada como falha e
//! o proprietário é avisado. Dez falhas definitivas seguidas desligam o destino.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use mayas_db::repo::{integrations as repo, notifications, subscriptions};
use mayas_db::{PgPool, TenantTx};
use mayas_domain::integration::{MAX_ATTEMPTS, retry_after};
use sha2::Sha256;
use uuid::Uuid;

/// Falhas definitivas seguidas que desligam um destino.
pub const DISABLE_AFTER: i64 = 10;

/// Assinatura do corpo: `t=<unix>,v1=<hex>`.
#[must_use]
pub fn sign(secret: &str, timestamp: i64, body: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC aceita qualquer chave");
    mac.update(format!("{timestamp}.{body}").as_bytes());
    format!(
        "t={timestamp},v1={}",
        hex::encode(mac.finalize().into_bytes())
    )
}

pub struct Request<'a> {
    pub url: &'a str,
    pub body: &'a str,
    pub headers: Vec<(&'static str, String)>,
}

pub enum Response {
    /// Código HTTP recebido.
    Status(u16),
    /// Não conectou, estourou o tempo etc.
    Error(String),
}

pub type SendFuture<'a> = Pin<Box<dyn Future<Output = Response> + Send + 'a>>;

pub trait WebhookSender: Send + Sync {
    fn send<'a>(&'a self, req: &'a Request<'a>) -> SendFuture<'a>;
}

/// Envio real por HTTPS: 10 s de limite e sem seguir redirecionamento.
pub struct HttpSender {
    client: reqwest::Client,
}

impl HttpSender {
    /// # Panics
    /// Se o cliente HTTP não puder ser criado (TLS indisponível).
    #[must_use]
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("MayasControl-Webhooks/1")
            .build()
            .expect("cliente HTTP");
        Self { client }
    }
}

impl Default for HttpSender {
    fn default() -> Self {
        Self::new()
    }
}

impl WebhookSender for HttpSender {
    fn send<'a>(&'a self, req: &'a Request<'a>) -> SendFuture<'a> {
        Box::pin(async move {
            let mut r = self
                .client
                .post(req.url)
                .header("content-type", "application/json")
                .body(req.body.to_owned());
            for (k, v) in &req.headers {
                r = r.header(*k, v);
            }
            match r.send().await {
                Ok(resp) => Response::Status(resp.status().as_u16()),
                Err(e) if e.is_timeout() => Response::Error("Tempo esgotado (10 s)".into()),
                Err(e) if e.is_connect() => Response::Error("Não foi possível conectar".into()),
                Err(_) => Response::Error("Falha no envio".into()),
            }
        })
    }
}

/// Requisição guardada pelo [`RecordingSender`]: URL, corpo e cabeçalhos.
pub type Recorded = (String, String, Vec<(&'static str, String)>);

/// Para testes: guarda as requisições e responde com o código configurado.
#[derive(Default)]
pub struct RecordingSender {
    pub sent: Mutex<Vec<Recorded>>,
    pub status: Mutex<u16>,
}

impl RecordingSender {
    #[must_use]
    pub fn new(status: u16) -> Arc<Self> {
        Arc::new(Self {
            sent: Mutex::new(Vec::new()),
            status: Mutex::new(status),
        })
    }
    pub fn set_status(&self, s: u16) {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = s;
    }
}

impl WebhookSender for RecordingSender {
    fn send<'a>(&'a self, req: &'a Request<'a>) -> SendFuture<'a> {
        Box::pin(async move {
            self.sent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((req.url.to_owned(), req.body.to_owned(), req.headers.clone()));
            let s = *self
                .status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s == 0 {
                Response::Error("Não foi possível conectar".into())
            } else {
                Response::Status(s)
            }
        })
    }
}

/// Entrega o que estiver vencido em todos os salões.
pub async fn deliver_all(
    pool: &PgPool,
    sender: &dyn WebhookSender,
) -> Result<usize, mayas_db::DbError> {
    let mut n = 0;
    for tenant in repo::tenants_with_pending(pool).await? {
        n += deliver(pool, tenant, sender).await?;
    }
    Ok(n)
}

/// Entrega as pendências de um salão. Envia fora da transação: reserva as
/// entregas, solta o banco e grava o resultado de cada uma.
pub async fn deliver(
    pool: &PgPool,
    tenant: Uuid,
    sender: &dyn WebhookSender,
) -> Result<usize, mayas_db::DbError> {
    let mut tx = TenantTx::begin(pool, tenant.into()).await?;
    let due = repo::due(&mut tx, 50).await?;
    if due.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }
    let ids: Vec<Uuid> = due.iter().map(|d| d.id).collect();
    repo::lease(&mut tx, &ids).await?;
    tx.commit().await?;

    let mut delivered = 0;
    for d in due {
        let body = d.payload.to_string();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let req = Request {
            url: &d.url,
            body: &body,
            headers: vec![
                ("mayas-signature", sign(&d.secret, now, &body)),
                ("mayas-event", d.event.clone()),
                ("mayas-delivery", d.id.to_string()),
            ],
        };
        let started = Instant::now();
        let resp = sender.send(&req).await;
        let ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
        let attempts = d.attempts + 1;
        let (code, error) = match resp {
            Response::Status(c) if (200..300).contains(&c) => (Some(i32::from(c)), None),
            Response::Status(c) => (Some(i32::from(c)), Some(format!("Respondeu {c}"))),
            Response::Error(e) => (None, Some(e)),
        };
        let mut tx = TenantTx::begin(pool, tenant.into()).await?;
        match error {
            None => {
                delivered += 1;
                repo::record(
                    &mut tx,
                    d.id,
                    &repo::Outcome {
                        status: "delivered",
                        attempts,
                        retry_in_secs: None,
                        response_code: code,
                        response_ms: Some(ms),
                        error: None,
                    },
                )
                .await?;
            }
            Some(err) => {
                let retry = retry_after(attempts);
                repo::record(
                    &mut tx,
                    d.id,
                    &repo::Outcome {
                        status: if retry.is_some() { "pending" } else { "failed" },
                        attempts,
                        retry_in_secs: retry,
                        response_code: code,
                        response_ms: Some(ms),
                        error: Some(&err),
                    },
                )
                .await?;
                if retry.is_none() {
                    give_up(&mut tx, &d, &err).await?;
                }
            }
        }
        tx.commit().await?;
    }
    Ok(delivered)
}

async fn give_up(tx: &mut TenantTx, d: &repo::Due, err: &str) -> Result<(), mayas_db::DbError> {
    let fails = repo::consecutive_failures(tx, d.endpoint_id).await?;
    let (title, body) = if fails >= DISABLE_AFTER {
        repo::disable_endpoint(
            tx,
            d.endpoint_id,
            &format!("Desligado depois de {fails} entregas com falha seguidas"),
        )
        .await?;
        (
            "Webhook desligado".to_owned(),
            format!(
                "{} falhou {fails} vezes seguidas e foi desligado. Corrija o destino e ligue de novo.",
                d.url
            ),
        )
    } else {
        (
            "Webhook com falha".to_owned(),
            format!(
                "O evento {} não foi entregue em {} depois de {MAX_ATTEMPTS} tentativas: {err}",
                d.event, d.url
            ),
        )
    };
    for u in subscriptions::owners(tx).await? {
        notifications::push(
            tx,
            u,
            "webhook.failed",
            &title,
            &body,
            Some("/ajustes/integracoes"),
        )
        .await?;
    }
    Ok(())
}
