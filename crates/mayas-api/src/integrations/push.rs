//! Avisos push para o App Profissional (Android e iOS). O provedor real
//! (FCM e APNs) é decisão em aberto (seção 10.3). O simulado guarda o que
//! "enviou": token com `invalido` vira token vencido e com `falha` vira erro
//! temporário, para testar a rotina de reenvio.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushMessage {
    pub title: String,
    pub body: String,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// O token não vale mais (app desinstalado): desativar o aparelho.
    InvalidToken,
    /// Erro temporário: tentar de novo depois.
    Failed(String),
}

pub type PushFuture<'a> = Pin<Box<dyn Future<Output = Result<(), PushError>> + Send + 'a>>;

pub trait PushSender: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    fn send<'a>(
        &'a self,
        platform: &'a str,
        token: &'a str,
        msg: &'a PushMessage,
    ) -> PushFuture<'a>;
}

/// Simulado: registra os envios em memória.
#[derive(Debug, Default)]
pub struct SimulatedPush {
    sent: Mutex<Vec<(String, PushMessage)>>,
}

impl SimulatedPush {
    /// Token e mensagem de cada envio aceito, na ordem.
    #[must_use]
    pub fn sent(&self) -> Vec<(String, PushMessage)> {
        self.sent.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl PushSender for SimulatedPush {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn send<'a>(
        &'a self,
        _platform: &'a str,
        token: &'a str,
        msg: &'a PushMessage,
    ) -> PushFuture<'a> {
        Box::pin(async move {
            if token.contains("invalido") {
                return Err(PushError::InvalidToken);
            }
            if token.contains("falha") {
                return Err(PushError::Failed("provedor indisponível".into()));
            }
            if let Ok(mut v) = self.sent.lock() {
                v.push((token.to_string(), msg.clone()));
            }
            Ok(())
        })
    }
}
