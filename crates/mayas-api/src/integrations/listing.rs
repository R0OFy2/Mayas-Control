//! Publicação do salão nos parceiros (MK-13): Actions Center do Google
//! (Reserve with Google), link de agendamento no Perfil da Empresa e botão
//! Reservar do Instagram. O cadastro como parceiro do Google e da Meta é
//! decisão em aberto (seção 10.3); até lá, a publicação é simulada e o
//! booking server responde de verdade em `/api/partners/google/v3`.

use std::future::Future;
use std::pin::Pin;

use mayas_domain::listing::Channel;

/// Resultado da publicação: id no parceiro e se já está no ar ou em análise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub external_id: String,
    pub live: bool,
}

pub type PublishFuture<'a> = Pin<Box<dyn Future<Output = Result<Published, String>> + Send + 'a>>;

pub trait ListingPublisher: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    /// Envia (ou atualiza) os dados do salão no canal.
    fn publish<'a>(
        &'a self,
        channel: Channel,
        merchant_id: &'a str,
        payload: &'a serde_json::Value,
    ) -> PublishFuture<'a>;
}

/// Simulado: publica na hora. Nome do salão com "Recusar" força recusa.
#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedPublisher;

impl ListingPublisher for SimulatedPublisher {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn publish<'a>(
        &'a self,
        channel: Channel,
        merchant_id: &'a str,
        payload: &'a serde_json::Value,
    ) -> PublishFuture<'a> {
        Box::pin(async move {
            let name = payload["merchant"]["name"].as_str().unwrap_or("");
            if name.contains("Recusar") {
                return Err(
                    "O parceiro recusou o cadastro: confira nome, endereço e telefone.".into(),
                );
            }
            Ok(Published {
                external_id: format!("sim-{}-{merchant_id}", channel.as_str()),
                live: true,
            })
        })
    }
}
