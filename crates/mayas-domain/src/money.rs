//! Dinheiro.
//!
//! Convenção 7.1: inteiro em centavos (`bigint` no banco) e código de moeda;
//! nunca ponto flutuante. Toda operação que pode estourar é verificada.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Moedas aceitas. A V1 opera só em real; o enum existe para que o código de
/// moeda viaje junto com o valor desde o primeiro dia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    Brl,
}

impl Currency {
    /// Código ISO 4217.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Brl => "BRL",
        }
    }

    pub fn from_code(code: &str) -> Result<Self, MoneyError> {
        match code {
            "BRL" => Ok(Self::Brl),
            other => Err(MoneyError::UnknownCurrency(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoneyError {
    #[error("moedas diferentes: {0} e {1}")]
    CurrencyMismatch(&'static str, &'static str),
    #[error("valor fora do intervalo permitido")]
    Overflow,
    #[error("moeda desconhecida: {0}")]
    UnknownCurrency(String),
}

/// Valor monetário em centavos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Money {
    cents: i64,
    currency: Currency,
}

impl Money {
    #[must_use]
    pub const fn from_cents(cents: i64, currency: Currency) -> Self {
        Self { cents, currency }
    }

    #[must_use]
    pub const fn brl(cents: i64) -> Self {
        Self::from_cents(cents, Currency::Brl)
    }

    #[must_use]
    pub const fn zero(currency: Currency) -> Self {
        Self::from_cents(0, currency)
    }

    #[must_use]
    pub const fn cents(self) -> i64 {
        self.cents
    }

    #[must_use]
    pub const fn currency(self) -> Currency {
        self.currency
    }

    pub fn checked_add(self, other: Self) -> Result<Self, MoneyError> {
        self.same_currency(other)?;
        self.cents
            .checked_add(other.cents)
            .map(|c| Self::from_cents(c, self.currency))
            .ok_or(MoneyError::Overflow)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, MoneyError> {
        self.same_currency(other)?;
        self.cents
            .checked_sub(other.cents)
            .map(|c| Self::from_cents(c, self.currency))
            .ok_or(MoneyError::Overflow)
    }

    /// Aplica um percentual expresso em pontos-base (1% = 100 bp), com
    /// arredondamento "meio para cima" afastando do zero. É a base de
    /// comissões e descontos percentuais.
    pub fn percent_bp(self, basis_points: i64) -> Result<Self, MoneyError> {
        let product = i128::from(self.cents) * i128::from(basis_points);
        let half = if product >= 0 { 5_000 } else { -5_000 };
        let rounded = (product + half) / 10_000;
        i64::try_from(rounded)
            .map(|c| Self::from_cents(c, self.currency))
            .map_err(|_| MoneyError::Overflow)
    }

    fn same_currency(self, other: Self) -> Result<(), MoneyError> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(MoneyError::CurrencyMismatch(
                self.currency.code(),
                other.currency.code(),
            ))
        }
    }
}

impl fmt::Display for Money {
    /// Formato brasileiro simples: `R$ 1.234,56`. A formatação final da
    /// interface fica com o front (Intl.NumberFormat).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.cents < 0 { "-" } else { "" };
        let abs = self.cents.unsigned_abs();
        let reais = abs / 100;
        let centavos = abs % 100;
        let digits = reais.to_string();
        let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                grouped.push('.');
            }
            grouped.push(ch);
        }
        match self.currency {
            Currency::Brl => write!(f, "{sign}R$ {grouped},{centavos:02}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soma_e_subtrai_em_centavos() {
        let a = Money::brl(10_050);
        let b = Money::brl(2_525);
        assert_eq!(a.checked_add(b).unwrap().cents(), 12_575);
        assert_eq!(a.checked_sub(b).unwrap().cents(), 7_525);
    }

    #[test]
    fn estouro_vira_erro() {
        let max = Money::brl(i64::MAX);
        assert_eq!(max.checked_add(Money::brl(1)), Err(MoneyError::Overflow));
    }

    #[test]
    fn percentual_arredonda_meio_para_cima() {
        // 40% de R$ 33,33 = 13,332 -> 13,33
        assert_eq!(Money::brl(3_333).percent_bp(4_000).unwrap().cents(), 1_333);
        // 50% de R$ 0,05 = 0,025 -> 0,03
        assert_eq!(Money::brl(5).percent_bp(5_000).unwrap().cents(), 3);
        // estorno: -50% de 0,05 -> -0,03
        assert_eq!(Money::brl(-5).percent_bp(5_000).unwrap().cents(), -3);
    }

    #[test]
    fn formata_em_reais() {
        assert_eq!(Money::brl(123_456).to_string(), "R$ 1.234,56");
        assert_eq!(Money::brl(5).to_string(), "R$ 0,05");
        assert_eq!(Money::brl(-10_000_000).to_string(), "-R$ 100.000,00");
    }

    #[test]
    fn serializa_com_codigo_de_moeda() {
        let json = serde_json::to_string(&Money::brl(990)).unwrap();
        assert_eq!(json, r#"{"cents":990,"currency":"BRL"}"#);
    }
}
