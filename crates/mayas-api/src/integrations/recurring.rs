//! Cobrança recorrente no cartão salvo (assinaturas de clientes, PC-04).
//!
//! O cartão é cadastrado na página do gateway (o número nunca passa pelo
//! Mayas): guardamos só o token e os 4 últimos dígitos. O gateway real é
//! decisão em aberto (seção 10.3); o simulado aprova qualquer token, menos os
//! que contêm `recusa` (para testar a régua de cobrança).

use std::future::Future;
use std::pin::Pin;

/// Cartão salvo no gateway.
pub struct SavedCard {
    pub token: String,
    pub last4: String,
}

pub struct EnrollRequest<'a> {
    /// Referência nossa (id da assinatura).
    pub reference: &'a str,
    /// Para onde o gateway devolve a cliente depois de cadastrar.
    pub return_url: &'a str,
}

pub type EnrollFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send + 'a>>;
pub type ChargeFuture<'a> = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;

pub trait RecurringCard: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    /// Página do gateway para cadastrar o cartão (`None` no simulado: a
    /// página da assinatura mostra um cadastro simulado).
    fn enroll_url<'a>(&'a self, req: &'a EnrollRequest<'a>) -> EnrollFuture<'a>;
    /// Cobra o cartão salvo. Ok = id da cobrança; Err = motivo da recusa.
    fn charge<'a>(
        &'a self,
        token: &'a str,
        amount_cents: i64,
        reference: &'a str,
    ) -> ChargeFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedRecurring;

impl RecurringCard for SimulatedRecurring {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn enroll_url<'a>(&'a self, _req: &'a EnrollRequest<'a>) -> EnrollFuture<'a> {
        Box::pin(async { Ok(None) })
    }
    fn charge<'a>(
        &'a self,
        token: &'a str,
        _amount_cents: i64,
        reference: &'a str,
    ) -> ChargeFuture<'a> {
        Box::pin(async move {
            if token.contains("recusa") {
                Err("Cartão recusado pelo emissor (simulado).".to_owned())
            } else {
                Ok(format!("sim-{reference}"))
            }
        })
    }
}

/// Token do cadastro simulado.
#[must_use]
pub fn simulated_card(decline: bool) -> SavedCard {
    SavedCard {
        token: format!(
            "sim_{}_{}",
            if decline { "recusa" } else { "ok" },
            uuid::Uuid::now_v7().simple()
        ),
        last4: if decline { "0002" } else { "4242" }.to_owned(),
    }
}
