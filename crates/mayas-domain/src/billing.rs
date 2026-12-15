//! Cobrança da assinatura do salão (seção 4.5, CF-04, CF-05): vencimento,
//! pró-rata de upgrade e de troca do dia, reembolso proporcional no
//! cancelamento e situação pela fatura mais antiga em aberto.

use time::{Date, Duration, Month};

use crate::account::{Plan, TenantStatus};

/// Dias de carência depois do vencimento (agenda continua funcionando).
pub const GRACE_DAYS: i64 = 15;
/// A fatura da renovação é criada alguns dias antes do vencimento.
pub const INVOICE_AHEAD_DAYS: i64 = 5;

/// Preços mensais em centavos por plano (definidos pelo operador; seção 10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prices {
    pub solo: i64,
    pub equipe: i64,
    pub salao: i64,
    pub rede: i64,
}

impl Default for Prices {
    /// Valores provisórios até a decisão de preço (10.3).
    fn default() -> Self {
        Self {
            solo: 4_990,
            equipe: 9_990,
            salao: 19_990,
            rede: 39_990,
        }
    }
}

impl Prices {
    #[must_use]
    pub const fn of(&self, plan: Plan) -> i64 {
        match plan {
            Plan::Solo => self.solo,
            Plan::Equipe => self.equipe,
            Plan::Salao => self.salao,
            Plan::Rede => self.rede,
        }
    }

    /// Lê "solo=4990,equipe=9990,..." (o que faltar fica no padrão).
    #[must_use]
    pub fn parse(s: &str) -> Self {
        let mut p = Self::default();
        for part in s.split(',') {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let Ok(v) = v.trim().parse::<i64>() else {
                continue;
            };
            if v < 0 {
                continue;
            }
            match k.trim() {
                "solo" => p.solo = v,
                "equipe" => p.equipe = v,
                "salao" => p.salao = v,
                "rede" => p.rede = v,
                _ => {}
            }
        }
        p
    }
}

fn last_day(year: i32, month: Month) -> u8 {
    time::util::days_in_month(month, year)
}

/// Data no mês com o dia de vencimento (31 vira o último dia do mês).
#[must_use]
pub fn on_day(year: i32, month: Month, day: u8) -> Date {
    let d = day.clamp(1, last_day(year, month));
    Date::from_calendar_date(year, month, d).unwrap_or(Date::MIN)
}

/// Próximo vencimento estritamente depois de `after`.
#[must_use]
pub fn next_due(after: Date, day: u8) -> Date {
    let this = on_day(after.year(), after.month(), day);
    if this > after {
        return this;
    }
    let (y, m) = if after.month() == Month::December {
        (after.year() + 1, Month::January)
    } else {
        (after.year(), after.month().next())
    };
    on_day(y, m, day)
}

/// Valor proporcional aos dias (arredonda para baixo, a favor do cliente
/// quando é crédito e do salão não pagar além do devido quando é cobrança).
#[must_use]
pub fn prorate(price: i64, days: i64, period_days: i64) -> i64 {
    if period_days <= 0 || days <= 0 {
        return 0;
    }
    let days = days.min(period_days);
    i64::try_from(i128::from(price) * i128::from(days) / i128::from(period_days)).unwrap_or(0)
}

/// Reembolso ao cancelar: dias que faltam do período já pago (o dia do
/// cancelamento conta como usado).
#[must_use]
pub fn refund(paid: i64, start: Date, end: Date, today: Date) -> i64 {
    let total = (end - start).whole_days();
    let left = (end - today).whole_days() - 1;
    prorate(paid, left, total)
}

/// Upgrade imediato: diferença de preço pelos dias que faltam.
#[must_use]
pub fn upgrade_charge(old: i64, new: i64, start: Date, end: Date, today: Date) -> i64 {
    if new <= old {
        return 0;
    }
    let total = (end - start).whole_days();
    let left = (end - today).whole_days();
    prorate(new - old, left, total)
}

/// Ajuste da troca do dia de vencimento: dias a mais (ou a menos) no
/// período atual, cobrados (ou descontados) na próxima fatura.
#[must_use]
pub fn day_change_adjust(price: i64, old_end: Date, new_end: Date) -> i64 {
    let diff = (new_end - old_end).whole_days();
    let p = prorate(price, diff.abs(), 30);
    if diff < 0 { -p } else { p }
}

/// Fim do período quando o dia de vencimento muda: o próximo dia novo
/// depois de hoje que não encurte o período em mais de um mês.
#[must_use]
pub fn moved_end(today: Date, day: u8) -> Date {
    next_due(today, day)
}

/// Situação do salão pela fatura em aberto mais antiga.
#[must_use]
pub fn status_for(trialing: bool, today: Date, oldest_open_due: Option<Date>) -> TenantStatus {
    match oldest_open_due {
        Some(due) if today > due + Duration::days(GRACE_DAYS) => TenantStatus::ReadOnly,
        Some(due) if today > due => TenantStatus::PastDue,
        _ if trialing => TenantStatus::Trial,
        _ => TenantStatus::Active,
    }
}

/// Aviso a mandar hoje para uma fatura em aberto (antes, no dia, depois e
/// no fim da carência). `None` quando não há aviso hoje.
#[must_use]
pub fn notice(today: Date, due: Date) -> Option<&'static str> {
    let d = (today - due).whole_days();
    match d {
        -3 => Some("before"),
        0 => Some("due"),
        1 => Some("late"),
        10 => Some("grace_ending"),
        x if x == GRACE_DAYS + 1 => Some("read_only"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn vencimento() {
        assert_eq!(next_due(date!(2026 - 12 - 09), 10), date!(2026 - 12 - 10));
        assert_eq!(next_due(date!(2026 - 12 - 10), 10), date!(2027 - 01 - 10));
        assert_eq!(next_due(date!(2027 - 01 - 31), 31), date!(2027 - 02 - 28));
        assert_eq!(next_due(date!(2026 - 12 - 31), 5), date!(2027 - 01 - 05));
    }

    #[test]
    fn pro_rata_e_reembolso() {
        let (s, e) = (date!(2026 - 12 - 10), date!(2027 - 01 - 10)); // 31 dias
        // Cancela no dia 25: faltam 15 dias além do dia de hoje (26..09).
        assert_eq!(refund(9_990, s, e, date!(2026 - 12 - 25)), 9_990 * 15 / 31);
        assert_eq!(refund(9_990, s, e, date!(2027 - 01 - 09)), 0);
        assert_eq!(refund(9_990, s, e, s), 9_990 * 30 / 31);
        assert_eq!(
            upgrade_charge(9_990, 19_990, s, e, date!(2026 - 12 - 25)),
            10_000 * 16 / 31
        );
        assert_eq!(
            upgrade_charge(19_990, 9_990, s, e, date!(2026 - 12 - 25)),
            0
        );
        assert_eq!(
            day_change_adjust(9_000, date!(2027 - 01 - 10), date!(2027 - 01 - 20)),
            3_000
        );
        assert_eq!(
            day_change_adjust(9_000, date!(2027 - 01 - 10), date!(2027 - 01 - 05)),
            -1_500
        );
    }

    #[test]
    fn carencia_e_avisos() {
        let due = date!(2027 - 01 - 10);
        assert_eq!(
            status_for(true, date!(2027 - 01 - 10), Some(due)),
            TenantStatus::Trial
        );
        assert_eq!(
            status_for(false, date!(2027 - 01 - 11), Some(due)),
            TenantStatus::PastDue
        );
        assert_eq!(
            status_for(false, date!(2027 - 01 - 25), Some(due)),
            TenantStatus::PastDue
        );
        assert_eq!(
            status_for(false, date!(2027 - 01 - 26), Some(due)),
            TenantStatus::ReadOnly
        );
        assert_eq!(
            status_for(false, date!(2027 - 01 - 26), None),
            TenantStatus::Active
        );
        assert_eq!(notice(date!(2027 - 01 - 07), due), Some("before"));
        assert_eq!(notice(date!(2027 - 01 - 26), due), Some("read_only"));
        assert_eq!(notice(date!(2027 - 01 - 15), due), None);
        let p = Prices::parse("solo=1000, rede=x, salao=-5");
        assert_eq!(p.solo, 1000);
        assert_eq!(p.rede, Prices::default().rede);
        assert_eq!(p.salao, Prices::default().salao);
    }
}
