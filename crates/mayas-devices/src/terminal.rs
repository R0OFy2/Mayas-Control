//! Maquininha de cartão. A adquirente de verdade (Stone, Cielo, PagBank,
//! Rede, TEF/SiTef) é decisão em aberto; o contrato fica neste trait e o
//! simulado responde como uma maquininha real (aguarda, aprova ou recusa).

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Credit,
    Debit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChargeRequest {
    pub amount_cents: i64,
    pub kind: CardKind,
    #[serde(default = "one")]
    pub installments: u8,
    /// Número da comanda (aparece na tela da maquininha).
    pub reference: Option<String>,
}

const fn one() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ChargeStatus {
    /// Esperando a cliente aproximar, inserir ou digitar a senha.
    Pending {
        message: String,
    },
    Approved {
        brand: String,
        nsu: String,
        auth_code: String,
        last4: String,
    },
    Declined {
        reason: String,
    },
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Charge {
    pub id: Uuid,
    pub request: ChargeRequest,
    #[serde(flatten)]
    pub status: ChargeStatus,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TerminalError {
    #[error("Valor inválido.")]
    Amount,
    #[error("Parcelamento de 1 a 12 vezes, só no crédito.")]
    Installments,
    #[error("Cobrança não encontrada.")]
    NotFound,
    #[error("Já existe uma cobrança em andamento na maquininha.")]
    Busy,
    #[error("Esta cobrança já terminou.")]
    Finished,
}

pub trait CardTerminal: Send + Sync {
    /// Nome mostrado nos ajustes.
    fn name(&self) -> &'static str;
    /// Manda o valor para a maquininha.
    ///
    /// # Errors
    /// Valor/parcelas inválidos ou maquininha ocupada.
    fn start(&self, req: ChargeRequest) -> Result<Charge, TerminalError>;
    /// Situação atual (a tela consulta a cada segundo).
    ///
    /// # Errors
    /// Cobrança desconhecida.
    fn status(&self, id: Uuid) -> Result<Charge, TerminalError>;
    /// Cancela antes de a cliente pagar.
    ///
    /// # Errors
    /// Cobrança desconhecida ou já concluída.
    fn cancel(&self, id: Uuid) -> Result<Charge, TerminalError>;
}

/// Valida o pedido (regras comuns a todas as adquirentes).
///
/// # Errors
/// Valor zero, acima de R$ 100 mil, ou parcelas fora do permitido.
pub fn validate(req: &ChargeRequest) -> Result<(), TerminalError> {
    if req.amount_cents <= 0 || req.amount_cents > 10_000_000 {
        return Err(TerminalError::Amount);
    }
    let ok = match req.kind {
        CardKind::Debit => req.installments == 1,
        CardKind::Credit => (1..=12).contains(&req.installments),
    };
    if !ok {
        return Err(TerminalError::Installments);
    }
    Ok(())
}

/// Maquininha simulada: fica "aguardando" nas primeiras consultas e aprova.
/// Valor terminado em 13 centavos é recusado (saldo insuficiente), para
/// treinar a equipe e testar a tela.
#[derive(Default)]
pub struct SimulatedTerminal {
    charges: Mutex<HashMap<Uuid, (Charge, u8)>>,
    /// Consultas em "aguardando" antes da resposta.
    pub polls_until_done: u8,
}

impl SimulatedTerminal {
    #[must_use]
    pub fn new(polls_until_done: u8) -> Self {
        Self {
            charges: Mutex::default(),
            polls_until_done,
        }
    }
}

fn digits(id: Uuid, n: usize) -> String {
    id.as_u128().to_string().chars().rev().take(n).collect()
}

impl CardTerminal for SimulatedTerminal {
    fn name(&self) -> &'static str {
        "Maquininha simulada"
    }

    fn start(&self, req: ChargeRequest) -> Result<Charge, TerminalError> {
        validate(&req)?;
        let mut m = self.charges.lock().map_err(|_| TerminalError::Busy)?;
        if m.values()
            .any(|(c, _)| matches!(c.status, ChargeStatus::Pending { .. }))
        {
            return Err(TerminalError::Busy);
        }
        let c = Charge {
            id: Uuid::now_v7(),
            request: req,
            status: ChargeStatus::Pending {
                message: "Aproxime, insira ou passe o cartão".into(),
            },
        };
        m.insert(c.id, (c.clone(), 0));
        Ok(c)
    }

    fn status(&self, id: Uuid) -> Result<Charge, TerminalError> {
        let mut m = self.charges.lock().map_err(|_| TerminalError::Busy)?;
        let (c, polls) = m.get_mut(&id).ok_or(TerminalError::NotFound)?;
        if matches!(c.status, ChargeStatus::Pending { .. }) {
            *polls += 1;
            if *polls == 1 {
                c.status = ChargeStatus::Pending {
                    message: "Digite a senha".into(),
                };
            }
            if *polls > self.polls_until_done {
                c.status = if c.request.amount_cents % 100 == 13 {
                    ChargeStatus::Declined {
                        reason: "Saldo insuficiente".into(),
                    }
                } else {
                    ChargeStatus::Approved {
                        brand: if c.request.kind == CardKind::Debit {
                            "Elo".into()
                        } else {
                            "Visa".into()
                        },
                        nsu: digits(id, 6),
                        auth_code: digits(Uuid::now_v7(), 6),
                        last4: "4242".into(),
                    }
                };
            }
        }
        Ok(c.clone())
    }

    fn cancel(&self, id: Uuid) -> Result<Charge, TerminalError> {
        let mut m = self.charges.lock().map_err(|_| TerminalError::Busy)?;
        let (c, _) = m.get_mut(&id).ok_or(TerminalError::NotFound)?;
        if !matches!(c.status, ChargeStatus::Pending { .. }) {
            return Err(TerminalError::Finished);
        }
        c.status = ChargeStatus::Cancelled;
        Ok(c.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(cents: i64, kind: CardKind, n: u8) -> ChargeRequest {
        ChargeRequest {
            amount_cents: cents,
            kind,
            installments: n,
            reference: Some("42".into()),
        }
    }

    #[test]
    fn aprova_depois_de_aguardar() {
        let t = SimulatedTerminal::new(2);
        let c = t.start(req(12_000, CardKind::Credit, 3)).unwrap();
        assert!(matches!(c.status, ChargeStatus::Pending { .. }));
        // Outra cobrança com uma em andamento: ocupada.
        assert_eq!(
            t.start(req(100, CardKind::Debit, 1)),
            Err(TerminalError::Busy)
        );
        assert!(
            matches!(t.status(c.id).unwrap().status, ChargeStatus::Pending { ref message } if message == "Digite a senha")
        );
        assert!(matches!(
            t.status(c.id).unwrap().status,
            ChargeStatus::Pending { .. }
        ));
        let done = t.status(c.id).unwrap();
        let ChargeStatus::Approved { brand, nsu, .. } = done.status else {
            panic!("{done:?}")
        };
        assert_eq!(brand, "Visa");
        assert_eq!(nsu.len(), 6);
        assert_eq!(t.cancel(c.id), Err(TerminalError::Finished));
        // Livre de novo.
        assert!(t.start(req(100, CardKind::Debit, 1)).is_ok());
    }

    #[test]
    fn recusa_cancela_e_valida() {
        let t = SimulatedTerminal::new(0);
        let c = t.start(req(5_013, CardKind::Debit, 1)).unwrap();
        assert!(matches!(
            t.status(c.id).unwrap().status,
            ChargeStatus::Declined { .. }
        ));
        let c = t.start(req(5_000, CardKind::Debit, 1)).unwrap();
        assert_eq!(t.cancel(c.id).unwrap().status, ChargeStatus::Cancelled);
        assert_eq!(t.status(Uuid::now_v7()), Err(TerminalError::NotFound));
        assert_eq!(
            t.start(req(0, CardKind::Debit, 1)),
            Err(TerminalError::Amount)
        );
        assert_eq!(
            t.start(req(100, CardKind::Debit, 2)),
            Err(TerminalError::Installments)
        );
        assert_eq!(
            t.start(req(100, CardKind::Credit, 13)),
            Err(TerminalError::Installments)
        );
    }
}
