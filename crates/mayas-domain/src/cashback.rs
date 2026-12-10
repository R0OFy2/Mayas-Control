//! Cashback por item (MK-10): cada serviço ou produto devolve um percentual
//! à cliente, com validade, e o uso por comanda tem teto.
//!
//! Regras:
//! - Gera só em serviço e produto faturados com cliente (cortesia, pacote,
//!   sessão de pacote e gorjeta não geram).
//! - A parte da comanda paga com cashback não gera cashback de novo: o
//!   valor de cada item é reduzido na mesma proporção.
//! - O uso numa comanda vai até `max_use_bp` do total e só vale a partir
//!   de `min_order_cents`.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Configuração do programa (guardada em `tenants.cashback_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Percentual padrão (pontos-base: 500 = 5%) para itens sem percentual próprio.
    pub default_bp: u32,
    /// Dias de validade de cada crédito gerado.
    pub validity_days: u32,
    /// Teto de uso por comanda, em pontos-base do total (5000 = metade).
    pub max_use_bp: u32,
    /// Valor mínimo da comanda para poder usar cashback.
    pub min_order_cents: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            default_bp: 500,
            validity_days: 90,
            max_use_bp: 5000,
            min_order_cents: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CashbackError {
    #[error("O percentual vai de 0% a 50%.")]
    Rate,
    #[error("A validade vai de 7 a 730 dias.")]
    Validity,
    #[error("O uso por comanda vai de 1% a 100% do total.")]
    MaxUse,
    #[error("O valor mínimo não pode ser negativo.")]
    MinOrder,
    #[error("Cashback só pode ser usado em comandas a partir de {0}.")]
    BelowMinimum(String),
    #[error("Nesta comanda dá para usar até {0} de cashback.")]
    OverLimit(String),
}

/// Maior percentual aceito por item (50%).
pub const MAX_RATE_BP: u32 = 5000;

impl Settings {
    /// Confere os limites antes de salvar.
    ///
    /// # Errors
    /// Valor fora da faixa permitida.
    pub const fn check(&self) -> Result<(), CashbackError> {
        if self.default_bp > MAX_RATE_BP {
            return Err(CashbackError::Rate);
        }
        if self.validity_days < 7 || self.validity_days > 730 {
            return Err(CashbackError::Validity);
        }
        if self.max_use_bp < 100 || self.max_use_bp > 10_000 {
            return Err(CashbackError::MaxUse);
        }
        if self.min_order_cents < 0 {
            return Err(CashbackError::MinOrder);
        }
        Ok(())
    }

    /// Percentual efetivo de um item (o próprio, ou o padrão).
    #[must_use]
    pub fn rate_for(&self, own_bp: Option<i32>) -> u32 {
        own_bp
            .and_then(|b| u32::try_from(b).ok())
            .unwrap_or(self.default_bp)
            .min(MAX_RATE_BP)
    }

    /// Quanto dá para usar numa comanda com este total.
    #[must_use]
    pub fn max_use(&self, total_cents: i64) -> i64 {
        if total_cents <= 0 || total_cents < self.min_order_cents {
            return 0;
        }
        let v = i128::from(total_cents) * i128::from(self.max_use_bp) / 10_000;
        i64::try_from(v).unwrap_or(0)
    }

    /// Confere o uso pedido numa comanda (o saldo da cliente é conferido à parte).
    ///
    /// # Errors
    /// Abaixo do mínimo ou acima do teto.
    pub fn check_use(&self, amount_cents: i64, total_cents: i64) -> Result<(), CashbackError> {
        if amount_cents <= 0 {
            return Ok(());
        }
        if total_cents < self.min_order_cents {
            return Err(CashbackError::BelowMinimum(crate::catalog::brl(
                self.min_order_cents,
            )));
        }
        let max = self.max_use(total_cents);
        if amount_cents > max {
            return Err(CashbackError::OverLimit(crate::catalog::brl(max)));
        }
        Ok(())
    }
}

/// Um item da comanda para o cálculo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Valor líquido do item (já com descontos).
    pub net_cents: i64,
    /// Percentual efetivo; 0 = não gera.
    pub rate_bp: u32,
}

/// Cashback gerado por item. `total_cents` é o total da comanda (sem
/// gorjeta) e `paid_with_cashback` o que foi pago com cashback nela.
#[must_use]
pub fn earn(lines: &[Line], total_cents: i64, paid_with_cashback: i64) -> Vec<i64> {
    if total_cents <= 0 {
        return vec![0; lines.len()];
    }
    let paid = (total_cents - paid_with_cashback.clamp(0, total_cents)).max(0);
    lines
        .iter()
        .map(|l| {
            if l.net_cents <= 0 || l.rate_bp == 0 {
                return 0;
            }
            let num = i128::from(l.net_cents) * i128::from(l.rate_bp) * i128::from(paid);
            let den = 10_000_i128 * i128::from(total_cents);
            i64::try_from((num * 2 + den) / (den * 2)).unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Settings {
        Settings {
            enabled: true,
            ..Settings::default()
        }
    }

    #[test]
    fn gera_por_item_com_percentual_proprio_ou_padrao() {
        let s = on();
        let lines = [
            Line {
                net_cents: 10_000,
                rate_bp: s.rate_for(Some(1000)),
            },
            Line {
                net_cents: 5_000,
                rate_bp: s.rate_for(None),
            },
            Line {
                net_cents: 3_000,
                rate_bp: s.rate_for(Some(0)),
            },
        ];
        assert_eq!(earn(&lines, 18_000, 0), vec![1000, 250, 0]);
    }

    #[test]
    fn parte_paga_com_cashback_nao_gera_de_novo() {
        let lines = [Line {
            net_cents: 10_000,
            rate_bp: 1000,
        }];
        // Pagou R$ 20 de R$ 100 com cashback: gera sobre R$ 80.
        assert_eq!(earn(&lines, 10_000, 2_000), vec![800]);
        assert_eq!(earn(&lines, 10_000, 10_000), vec![0]);
        assert_eq!(earn(&lines, 0, 0), vec![0]);
    }

    #[test]
    fn arredonda_meio_centavo_para_cima() {
        let lines = [Line {
            net_cents: 1_005,
            rate_bp: 500,
        }];
        // 5% de 10,05 = 0,5025 → 50 centavos.
        assert_eq!(earn(&lines, 1_005, 0), vec![50]);
        let lines = [Line {
            net_cents: 1_010,
            rate_bp: 500,
        }];
        assert_eq!(earn(&lines, 1_010, 0), vec![51]);
    }

    #[test]
    fn teto_e_minimo_por_comanda() {
        let s = Settings {
            min_order_cents: 5_000,
            max_use_bp: 3000,
            ..on()
        };
        assert_eq!(s.max_use(10_000), 3_000);
        assert_eq!(s.max_use(4_999), 0);
        assert!(s.check_use(3_000, 10_000).is_ok());
        assert_eq!(
            s.check_use(3_001, 10_000),
            Err(CashbackError::OverLimit("R$ 30,00".into()))
        );
        assert!(matches!(
            s.check_use(100, 4_000),
            Err(CashbackError::BelowMinimum(_))
        ));
        assert!(s.check_use(0, 1).is_ok());
    }

    #[test]
    fn limites_da_configuracao() {
        assert!(on().check().is_ok());
        let bad = |f: fn(&mut Settings)| {
            let mut s = on();
            f(&mut s);
            s.check().is_err()
        };
        assert!(bad(|s| s.default_bp = 5001));
        assert!(bad(|s| s.validity_days = 3));
        assert!(bad(|s| s.validity_days = 731));
        assert!(bad(|s| s.max_use_bp = 50));
        assert!(bad(|s| s.min_order_cents = -1));
        // Configuração antiga sem campos usa os padrões.
        let s: Settings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(s.validity_days, 90);
    }
}
