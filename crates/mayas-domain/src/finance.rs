//! Financeiro e caixa (FN-01 a FN-06): recorrência de lançamentos, regras
//! de data e conferência, transferências e o fechamento cego do caixa.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FinanceError {
    #[error("O valor precisa ser maior que zero.")]
    NonPositive,
    #[error("A taxa não pode passar do valor bruto.")]
    FeeAboveGross,
    #[error("Escolha contas diferentes para a transferência.")]
    SameAccount,
    #[error("A recorrência aceita de 2 a 60 repetições.")]
    BadRecurrence,
    #[error("Lançamentos com data de mais de {0} dias atrás exigem permissão especial.")]
    Backdated(i32),
    #[error("Este lançamento já foi conferido. Alterar exige permissão especial.")]
    Checked,
    #[error("Abra o caixa antes de receber ou movimentar dinheiro.")]
    CashClosed,
    #[error("Você já tem um caixa aberto.")]
    CashAlreadyOpen,
    #[error("Já existe um caixa aberto nesta unidade e o salão usa caixa único.")]
    SingleCash,
    #[error("A sangria não pode passar do dinheiro em caixa ({0} centavos).")]
    BleedAboveCash(i64),
}

/// Regras do financeiro configuráveis pelo salão (FN-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinanceRules {
    /// Receber na comanda e lançar no caixa só com caixa aberto.
    pub require_open_cash: bool,
    /// Quantos dias para trás um lançamento pode ser datado sem permissão especial.
    pub backdate_days: i32,
    /// Lançamento ou caixa conferido só muda com permissão especial.
    pub lock_checked: bool,
    /// Vários caixas abertos ao mesmo tempo na unidade (um por operador).
    pub multiple_cash: bool,
    /// Fechamento cego: o operador informa o contado antes de ver o esperado.
    pub blind_close: bool,
}

impl Default for FinanceRules {
    fn default() -> Self {
        Self {
            require_open_cash: false,
            backdate_days: 7,
            lock_checked: true,
            multiple_cash: true,
            blind_close: true,
        }
    }
}

impl FinanceRules {
    /// Confere a data de um lançamento manual. `special` é a permissão especial.
    ///
    /// # Errors
    /// [`FinanceError::Backdated`] se a data passar do limite sem permissão.
    pub fn check_date(&self, today: Date, date: Date, special: bool) -> Result<(), FinanceError> {
        if special || date >= today - Duration::days(i64::from(self.backdate_days.max(0))) {
            Ok(())
        } else {
            Err(FinanceError::Backdated(self.backdate_days))
        }
    }

    /// Confere se um lançamento ou caixa conferido pode mudar.
    ///
    /// # Errors
    /// [`FinanceError::Checked`] se estiver conferido, a regra travar e não houver permissão.
    pub const fn check_locked(&self, checked: bool, special: bool) -> Result<(), FinanceError> {
        if checked && self.lock_checked && !special {
            Err(FinanceError::Checked)
        } else {
            Ok(())
        }
    }

    /// Confere se o operador pode abrir um caixa.
    ///
    /// # Errors
    /// Se ele já tiver um aberto ou se o salão usar caixa único e outro estiver aberto.
    pub const fn check_open(&self, mine_open: bool, others_open: bool) -> Result<(), FinanceError> {
        if mine_open {
            Err(FinanceError::CashAlreadyOpen)
        } else if others_open && !self.multiple_cash {
            Err(FinanceError::SingleCash)
        } else {
            Ok(())
        }
    }
}

/// Bruto, taxa e líquido de um lançamento (FN-01).
///
/// # Errors
/// Valor não positivo ou taxa maior que o bruto.
pub const fn net(gross_cents: i64, fee_cents: i64) -> Result<i64, FinanceError> {
    if gross_cents <= 0 {
        return Err(FinanceError::NonPositive);
    }
    if fee_cents < 0 || fee_cents > gross_cents {
        return Err(FinanceError::FeeAboveGross);
    }
    Ok(gross_cents - fee_cents)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    Weekly,
    Monthly,
    Yearly,
}

/// Datas de uma recorrência a partir da primeira. No mensal, dia 31 vira o
/// último dia dos meses mais curtos, sem "escorregar" nos seguintes.
///
/// # Errors
/// [`FinanceError::BadRecurrence`] fora de 2 a 60 repetições.
pub fn recurrence(
    first: Date,
    freq: Frequency,
    interval: u8,
    count: u16,
) -> Result<Vec<Date>, FinanceError> {
    if !(2..=60).contains(&count) || interval == 0 {
        return Err(FinanceError::BadRecurrence);
    }
    let step = i32::from(interval);
    Ok((0..i32::from(count))
        .map(|k| match freq {
            Frequency::Weekly => first + Duration::weeks(i64::from(k * step)),
            Frequency::Monthly => add_months(first, k * step),
            Frequency::Yearly => add_months(first, k * step * 12),
        })
        .collect())
}

fn add_months(d: Date, months: i32) -> Date {
    let total = d.year() * 12 + i32::from(u8::from(d.month())) - 1 + months;
    let (year, month0) = (total.div_euclid(12), total.rem_euclid(12));
    let month = Month::try_from(u8::try_from(month0 + 1).unwrap_or(1)).unwrap_or(Month::January);
    let last = month.length(year);
    Date::from_calendar_date(year, month, d.day().min(last)).unwrap_or(d)
}

/// Confere uma transferência entre contas.
///
/// # Errors
/// Mesma conta ou valor não positivo.
pub fn transfer<T: PartialEq>(from: &T, to: &T, amount_cents: i64) -> Result<(), FinanceError> {
    if from == to {
        return Err(FinanceError::SameAccount);
    }
    if amount_cents <= 0 {
        return Err(FinanceError::NonPositive);
    }
    Ok(())
}

/// Linha do fechamento: esperado pelo sistema, contado pelo operador e a
/// diferença (positiva = sobra, negativa = quebra).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseLine<K> {
    pub key: K,
    pub expected_cents: i64,
    pub counted_cents: i64,
    pub diff_cents: i64,
}

/// Fechamento do caixa por forma de pagamento (FN-04/FN-05). Formas que
/// aparecem só no esperado ou só no contado entram com zero do outro lado.
#[must_use]
pub fn close<K: Ord + Clone>(expected: &[(K, i64)], counted: &[(K, i64)]) -> Vec<CloseLine<K>> {
    let mut m: BTreeMap<K, (i64, i64)> = BTreeMap::new();
    for (k, v) in expected {
        m.entry(k.clone()).or_default().0 += v;
    }
    for (k, v) in counted {
        m.entry(k.clone()).or_default().1 += v;
    }
    m.into_iter()
        .map(|(key, (e, c))| CloseLine {
            key,
            expected_cents: e,
            counted_cents: c,
            diff_cents: c - e,
        })
        .collect()
}

/// Dinheiro esperado na gaveta: fundo de troco + suprimentos − sangrias + recebido em dinheiro.
#[must_use]
pub const fn cash_expected(
    opening: i64,
    supplies: i64,
    bleeds: i64,
    cash_in: i64,
    cash_out: i64,
) -> i64 {
    opening + supplies - bleeds + cash_in - cash_out
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn recorrencia_mensal_segura_o_fim_do_mes() {
        let d = recurrence(date!(2027 - 01 - 31), Frequency::Monthly, 1, 4).unwrap();
        assert_eq!(
            d,
            vec![
                date!(2027 - 01 - 31),
                date!(2027 - 02 - 28),
                date!(2027 - 03 - 31),
                date!(2027 - 04 - 30)
            ]
        );
        let w = recurrence(date!(2026 - 12 - 28), Frequency::Weekly, 2, 3).unwrap();
        assert_eq!(
            w,
            vec![
                date!(2026 - 12 - 28),
                date!(2027 - 01 - 11),
                date!(2027 - 01 - 25)
            ]
        );
        let y = recurrence(date!(2028 - 02 - 29), Frequency::Yearly, 1, 2).unwrap();
        assert_eq!(y[1], date!(2029 - 02 - 28));
        assert_eq!(
            recurrence(date!(2027 - 01 - 01), Frequency::Monthly, 1, 1),
            Err(FinanceError::BadRecurrence)
        );
        assert_eq!(
            recurrence(date!(2027 - 01 - 01), Frequency::Monthly, 1, 61),
            Err(FinanceError::BadRecurrence)
        );
    }

    #[test]
    fn regras_de_data_conferencia_e_abertura() {
        let r = FinanceRules::default();
        let today = date!(2026 - 12 - 10);
        assert!(r.check_date(today, date!(2026 - 12 - 03), false).is_ok());
        assert_eq!(
            r.check_date(today, date!(2026 - 12 - 02), false),
            Err(FinanceError::Backdated(7))
        );
        assert!(r.check_date(today, date!(2026 - 01 - 01), true).is_ok());
        assert!(r.check_date(today, date!(2027 - 05 - 01), false).is_ok());
        assert_eq!(r.check_locked(true, false), Err(FinanceError::Checked));
        assert!(r.check_locked(true, true).is_ok());
        assert!(
            FinanceRules {
                lock_checked: false,
                ..r
            }
            .check_locked(true, false)
            .is_ok()
        );
        assert_eq!(
            r.check_open(true, false),
            Err(FinanceError::CashAlreadyOpen)
        );
        assert!(r.check_open(false, true).is_ok());
        assert_eq!(
            FinanceRules {
                multiple_cash: false,
                ..r
            }
            .check_open(false, true),
            Err(FinanceError::SingleCash)
        );
    }

    #[test]
    fn liquido_e_transferencia() {
        assert_eq!(net(10_000, 320), Ok(9_680));
        assert_eq!(net(0, 0), Err(FinanceError::NonPositive));
        assert_eq!(net(100, 101), Err(FinanceError::FeeAboveGross));
        assert_eq!(transfer(&1, &1, 10), Err(FinanceError::SameAccount));
        assert_eq!(transfer(&1, &2, 0), Err(FinanceError::NonPositive));
        assert!(transfer(&1, &2, 10).is_ok());
    }

    #[test]
    fn fechamento_cego_aponta_quebra_e_sobra() {
        let lines = close(
            &[("cash", 35_000), ("pix", 12_000), ("debit", 8_000)],
            &[("cash", 34_500), ("debit", 8_000), ("pix", 12_050)],
        );
        assert_eq!(lines.len(), 3);
        let by = |k: &str| lines.iter().find(|l| l.key == k).unwrap().diff_cents;
        assert_eq!(by("cash"), -500);
        assert_eq!(by("pix"), 50);
        assert_eq!(by("debit"), 0);
        let extra = close(&[("cash", 100)], &[("cash", 100), ("voucher", 30)]);
        assert_eq!(extra[1].expected_cents, 0);
        assert_eq!(extra[1].diff_cents, 30);
        assert_eq!(cash_expected(20_000, 5_000, 10_000, 30_000, 0), 45_000);
    }
}
