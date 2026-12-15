//! Leitura das mensagens do assistente de agendamento no WhatsApp (MK-12).
//! O provedor de IA real é decisão em aberto (seção 10.3); até lá, a leitura
//! simulada usa palavras-chave em português (`mayas_domain::concierge`). Um
//! provedor real recebe o texto, a data de hoje e os nomes de serviços e
//! profissionais, e devolve o mesmo `Understanding`; horários, preços e
//! regras sempre vêm da agenda.

use std::future::Future;
use std::pin::Pin;

use mayas_domain::concierge::{self as dom, Understanding};
use time::Date;
use uuid::Uuid;

pub type UnderstandFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Understanding, String>> + Send + 'a>>;

pub trait BookingAi: Send + Sync {
    fn name(&self) -> &'static str;
    fn understand<'a>(
        &'a self,
        text: &'a str,
        today: Date,
        services: &'a [(Uuid, String)],
        professionals: &'a [(Uuid, String)],
    ) -> UnderstandFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedAi;

impl BookingAi for SimulatedAi {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn understand<'a>(
        &'a self,
        text: &'a str,
        today: Date,
        services: &'a [(Uuid, String)],
        professionals: &'a [(Uuid, String)],
    ) -> UnderstandFuture<'a> {
        Box::pin(async move { Ok(dom::understand(text, today, services, professionals)) })
    }
}

/// Provedor fora do ar (testes): o assistente passa a conversa para a equipe.
#[derive(Debug, Default, Clone, Copy)]
pub struct FailingAi;

impl BookingAi for FailingAi {
    fn name(&self) -> &'static str {
        "falha"
    }
    fn understand<'a>(
        &'a self,
        _: &'a str,
        _: Date,
        _: &'a [(Uuid, String)],
        _: &'a [(Uuid, String)],
    ) -> UnderstandFuture<'a> {
        Box::pin(async { Err("indisponível".to_owned()) })
    }
}
