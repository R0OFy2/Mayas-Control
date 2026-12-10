//! Gateway de cobrança da assinatura do Mayas Control (seção 4.5): cartão
//! recorrente, Pix Automático ou boleto. O gateway é decisão da plataforma
//! (10.3); o simulado não cobra nada e a tela mostra "Pagar (simulado)".

use std::future::Future;
use std::pin::Pin;

pub struct ChargeRequest<'a> {
    /// Id da fatura.
    pub reference: &'a str,
    pub amount_cents: i64,
    pub description: &'a str,
}

pub struct Charge {
    pub provider_ref: String,
    /// Página de pagamento (cartão/boleto). `None` no simulado.
    pub pay_url: Option<String>,
    /// Pix copia e cola. `None` no simulado.
    pub pix_payload: Option<String>,
}

pub type BillingFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait BillingGateway: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    fn charge<'a>(&'a self, req: &'a ChargeRequest<'a>) -> BillingFuture<'a, Charge>;
    /// Devolve parte do valor pago (reembolso proporcional).
    fn refund<'a>(&'a self, provider_ref: &'a str, cents: i64) -> BillingFuture<'a, ()>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedBilling;

impl BillingGateway for SimulatedBilling {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn charge<'a>(&'a self, req: &'a ChargeRequest<'a>) -> BillingFuture<'a, Charge> {
        Box::pin(async move {
            Ok(Charge {
                provider_ref: format!("sim-{}", req.reference),
                pay_url: None,
                pix_payload: None,
            })
        })
    }
    fn refund<'a>(&'a self, _provider_ref: &'a str, _cents: i64) -> BillingFuture<'a, ()> {
        Box::pin(async move { Ok(()) })
    }
}
