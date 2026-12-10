//! Regras puras dos relatórios (RL-01 a RL-04): período, comparação com o
//! período anterior, ticket médio e taxa de retorno.

use time::{Date, Duration};

/// Maior período aceito num relatório (um ano e um dia, para "ano passado").
pub const MAX_DAYS: i64 = 366;

/// Valida o período (inclusive nas duas pontas).
pub fn check_period(from: Date, to: Date) -> Result<(), (&'static str, String)> {
    if to < from {
        return Err(("to", "A data final vem antes da inicial.".into()));
    }
    if (to - from).whole_days() >= MAX_DAYS {
        return Err(("to", "Escolha um período de até 1 ano.".into()));
    }
    Ok(())
}

/// Período anterior de mesmo tamanho, imediatamente antes de `from`.
/// Um mês inteiro (dia 1 ao último) compara com o mês anterior inteiro.
#[must_use]
pub fn previous(from: Date, to: Date) -> (Date, Date) {
    let whole_month = from.day() == 1
        && to.month() == from.month()
        && to.year() == from.year()
        && to.next_day().is_none_or(|n| n.month() != to.month());
    if whole_month {
        let pto = from.previous_day().unwrap_or(from);
        let pfrom = pto.replace_day(1).unwrap_or(pto);
        return (pfrom, pto);
    }
    let len = (to - from).whole_days() + 1;
    let pto = from - Duration::days(1);
    (pto - Duration::days(len - 1), pto)
}

/// Variação em pontos-base; `None` quando não há base para comparar.
#[must_use]
pub fn delta_bp(current: i64, previous: i64) -> Option<i64> {
    if previous == 0 {
        return None;
    }
    let d = i128::from(current - previous) * 10_000 / i128::from(previous.abs());
    i64::try_from(d).ok()
}

/// Ticket médio arredondado para o centavo mais próximo.
#[must_use]
pub fn ticket(total_cents: i64, orders: i64) -> i64 {
    if orders <= 0 {
        return 0;
    }
    (total_cents + orders / 2) / orders
}

/// Parte em pontos-base (0 quando o total é zero).
#[must_use]
pub fn share_bp(part: i64, total: i64) -> i64 {
    if total <= 0 {
        return 0;
    }
    part * 10_000 / total
}

/// Data do aniversário dentro de um ano (29/02 cai em 28/02 fora do bissexto).
#[must_use]
pub fn birthday_in(year: i32, birthday: Date) -> Option<Date> {
    Date::from_calendar_date(year, birthday.month(), birthday.day())
        .ok()
        .or_else(|| Date::from_calendar_date(year, birthday.month(), 28).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn periodo_anterior() {
        assert_eq!(
            previous(date!(2026 - 12 - 01), date!(2026 - 12 - 31)),
            (date!(2026 - 11 - 01), date!(2026 - 11 - 30))
        );
        assert_eq!(
            previous(date!(2026 - 03 - 01), date!(2026 - 03 - 31)),
            (date!(2026 - 02 - 01), date!(2026 - 02 - 28))
        );
        // Mês em andamento: compara a mesma quantidade de dias.
        assert_eq!(
            previous(date!(2026 - 12 - 01), date!(2026 - 12 - 10)),
            (date!(2026 - 11 - 21), date!(2026 - 11 - 30))
        );
        assert_eq!(
            previous(date!(2026 - 12 - 10), date!(2026 - 12 - 10)),
            (date!(2026 - 12 - 09), date!(2026 - 12 - 09))
        );
        assert!(check_period(date!(2026 - 12 - 10), date!(2026 - 12 - 09)).is_err());
        assert!(check_period(date!(2025 - 12 - 09), date!(2026 - 12 - 10)).is_err());
        assert!(check_period(date!(2025 - 12 - 10), date!(2026 - 12 - 10)).is_ok());
    }

    #[test]
    fn variacao_ticket_e_parte() {
        assert_eq!(delta_bp(150, 100), Some(5_000));
        assert_eq!(delta_bp(50, 100), Some(-5_000));
        assert_eq!(delta_bp(10, 0), None);
        assert_eq!(ticket(10_000, 3), 3_333);
        assert_eq!(ticket(10_001, 2), 5_001);
        assert_eq!(ticket(500, 0), 0);
        assert_eq!(share_bp(1, 4), 2_500);
        assert_eq!(share_bp(1, 0), 0);
    }

    #[test]
    fn aniversario_bissexto() {
        assert_eq!(
            birthday_in(2027, date!(2000 - 02 - 29)),
            Some(date!(2027 - 02 - 28))
        );
        assert_eq!(
            birthday_in(2028, date!(2000 - 02 - 29)),
            Some(date!(2028 - 02 - 29))
        );
    }
}
