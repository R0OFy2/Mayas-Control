//! Assistente de suporte com IA (PL-06). O provedor de IA real é decisão em
//! aberto (seção 10.3); até lá, o simulado responde pela base de ajuda e
//! pelas dicas da conta (`mayas_domain::support`). Um provedor real recebe o
//! mesmo contexto (tela + resumo da conta, sem dados de clientes) e o
//! histórico da conversa.

use std::future::Future;
use std::pin::Pin;

use mayas_domain::support::{self as dom, Context, Link};

pub struct Turn<'a> {
    /// user, assistant, staff ou system.
    pub author: &'a str,
    pub body: &'a str,
}

pub struct AssistantReply {
    pub text: String,
    pub links: Vec<Link>,
    pub suggest_handoff: bool,
}

pub type ReplyFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AssistantReply, String>> + Send + 'a>>;

pub trait SupportAssistant: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    /// Responde à última mensagem da pessoa no histórico.
    fn reply<'a>(&'a self, ctx: &'a Context, history: &'a [Turn<'a>]) -> ReplyFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedAssistant;

impl SupportAssistant for SimulatedAssistant {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn reply<'a>(&'a self, ctx: &'a Context, history: &'a [Turn<'a>]) -> ReplyFuture<'a> {
        Box::pin(async move {
            let last = history
                .iter()
                .rev()
                .find(|t| t.author == "user")
                .map_or("", |t| t.body);
            let r = dom::reply(last, ctx);
            Ok(AssistantReply {
                text: r.text,
                links: r.links,
                suggest_handoff: r.suggest_handoff,
            })
        })
    }
}

/// Assistente que sempre falha (testes do caminho de erro).
#[derive(Debug, Default, Clone, Copy)]
pub struct FailingAssistant;

impl SupportAssistant for FailingAssistant {
    fn name(&self) -> &'static str {
        "falha"
    }
    fn simulated(&self) -> bool {
        false
    }
    fn reply<'a>(&'a self, _ctx: &'a Context, _history: &'a [Turn<'a>]) -> ReplyFuture<'a> {
        Box::pin(async { Err("indisponível".to_owned()) })
    }
}
