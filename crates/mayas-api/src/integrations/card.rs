//! Cobrança de cartão online (sinal da reserva, MK-03).
//!
//! O provedor (gateway) é decisão do salão/plataforma (seção 10.3). Até lá a
//! implementação simulada não cobra nada: a página da reserva mostra um botão
//! "Pagar (simulado)" que confirma o pagamento.

use std::future::Future;
use std::pin::Pin;

/// Pedido de checkout.
pub struct CheckoutRequest<'a> {
    /// Referência nossa (id do sinal).
    pub reference: &'a str,
    pub amount_cents: i64,
    pub description: &'a str,
    /// Para onde o gateway devolve a cliente depois de pagar.
    pub return_url: &'a str,
}

/// Checkout criado no gateway.
pub struct Checkout {
    pub id: String,
    /// Página de pagamento do gateway. `None` no simulado.
    pub url: Option<String>,
}

pub type CardFuture<'a> = Pin<Box<dyn Future<Output = Result<Checkout, String>> + Send + 'a>>;

pub trait CardProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    fn checkout<'a>(&'a self, req: &'a CheckoutRequest<'a>) -> CardFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedCard;

impl CardProvider for SimulatedCard {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn checkout<'a>(&'a self, req: &'a CheckoutRequest<'a>) -> CardFuture<'a> {
        Box::pin(async move {
            Ok(Checkout {
                id: format!("sim-{}", req.reference),
                url: None,
            })
        })
    }
}
