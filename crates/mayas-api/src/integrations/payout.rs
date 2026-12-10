//! Envio de Pix pela conta do salão (repasse de comissões em lote, CO-07).
//!
//! Bancos com API Pix de pagamento recebem a chave, o valor e um id nosso
//! (idempotência: o mesmo id nunca gera dois Pix). A resposta pode vir na
//! hora (enviado ou recusado) ou ficar em processamento; nesse caso a rotina
//! consulta de novo. O banco real é decisão em aberto (seção 10.3). O
//! simulado envia tudo, menos chaves que contêm `falha` (recusa do DICT) ou
//! `pendente` (fica em processamento até a próxima consulta).

use std::future::Future;
use std::pin::Pin;

pub struct PayoutRequest<'a> {
    /// Id do repasse: chave de idempotência no banco.
    pub id: &'a str,
    pub key_type: &'a str,
    pub key: &'a str,
    pub amount_cents: i64,
    pub description: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayoutStatus {
    /// Liquidado: id fim a fim do Pix.
    Sent {
        end_to_end_id: String,
    },
    /// Em processamento no banco: consultar depois por este id.
    Pending {
        provider_id: String,
    },
    Failed {
        reason: String,
    },
}

pub type PayoutFuture<'a> = Pin<Box<dyn Future<Output = Result<PayoutStatus, String>> + Send + 'a>>;

pub trait PixPayout: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    /// Envia (ou devolve o resultado do envio anterior com o mesmo id).
    /// Err = falha de comunicação: nada foi decidido, pode tentar de novo.
    fn send<'a>(&'a self, req: &'a PayoutRequest<'a>) -> PayoutFuture<'a>;
    fn status<'a>(&'a self, provider_id: &'a str) -> PayoutFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedPayout;

fn e2e(id: &str) -> String {
    let d: String = id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(20)
        .collect();
    format!("E00000000{d}")
}

impl PixPayout for SimulatedPayout {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn send<'a>(&'a self, req: &'a PayoutRequest<'a>) -> PayoutFuture<'a> {
        Box::pin(async move {
            if req.key.contains("falha") {
                return Ok(PayoutStatus::Failed {
                    reason: "Chave Pix não encontrada no DICT".to_owned(),
                });
            }
            if req.key.contains("pendente") {
                return Ok(PayoutStatus::Pending {
                    provider_id: format!("sim-{}", req.id),
                });
            }
            Ok(PayoutStatus::Sent {
                end_to_end_id: e2e(req.id),
            })
        })
    }
    fn status<'a>(&'a self, provider_id: &'a str) -> PayoutFuture<'a> {
        Box::pin(async move {
            Ok(PayoutStatus::Sent {
                end_to_end_id: e2e(provider_id.trim_start_matches("sim-")),
            })
        })
    }
}
