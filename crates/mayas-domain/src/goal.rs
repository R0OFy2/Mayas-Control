//! Metas por profissional (CO-08): valor vendido, quantidade de serviços,
//! venda de produtos ou ticket médio no mês, com bônus ao atingir.
//! Os anéis de progresso da tela usam `progress_bp` e o ritmo do mês.

use serde::{Deserialize, Serialize};
use time::{Date, Month};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// Serviços + produtos (líquido de descontos), em centavos.
    Revenue,
    /// Quantidade de serviços feitos.
    Services,
    /// Venda de produtos, em centavos.
    Products,
    /// Ticket médio por comanda, em centavos.
    Ticket,
}

impl Metric {
    pub const ALL: [Self; 4] = [Self::Revenue, Self::Services, Self::Products, Self::Ticket];

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == s)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Revenue => "revenue",
            Self::Services => "services",
            Self::Products => "products",
            Self::Ticket => "ticket",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Revenue => "Faturamento",
            Self::Services => "Serviços feitos",
            Self::Products => "Venda de produtos",
            Self::Ticket => "Ticket médio",
        }
    }

    /// Meta em dinheiro (centavos) ou em quantidade.
    #[must_use]
    pub const fn is_money(self) -> bool {
        !matches!(self, Self::Services)
    }
}

/// O que a profissional fez no período.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub revenue_cents: i64,
    pub services: i64,
    pub products_cents: i64,
    pub orders: i64,
}

impl Totals {
    #[must_use]
    pub const fn value(&self, m: Metric) -> i64 {
        match m {
            Metric::Revenue => self.revenue_cents,
            Metric::Services => self.services,
            Metric::Products => self.products_cents,
            Metric::Ticket => {
                if self.orders == 0 {
                    0
                } else {
                    self.revenue_cents / self.orders
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalError {
    pub field: &'static str,
    pub message: String,
}

fn err(field: &'static str, message: &str) -> GoalError {
    GoalError {
        field,
        message: message.to_owned(),
    }
}

/// Valida alvo e bônus.
pub fn check(metric: Metric, target: i64, bonus_cents: i64) -> Result<(), GoalError> {
    let max = if metric.is_money() {
        10_000_000_000
    } else {
        100_000
    };
    if target <= 0 || target > max {
        return Err(err("target", "Informe um alvo maior que zero."));
    }
    if !(0..=10_000_000).contains(&bonus_cents) {
        return Err(err("bonus_cents", "Bônus entre R$ 0 e R$ 100.000."));
    }
    Ok(())
}

/// Quanto da meta foi feito, em pontos-base (10.000 = 100%). Passa de
/// 100% quando supera: o anel dá a segunda volta.
#[must_use]
pub fn progress_bp(value: i64, target: i64) -> i64 {
    if target <= 0 {
        return 0;
    }
    value.max(0).saturating_mul(10_000) / target
}

/// Primeiro e último dia do mês de `d`.
#[must_use]
pub fn month_bounds(d: Date) -> (Date, Date) {
    let first = d.replace_day(1).unwrap_or(d);
    let last = first
        .replace_day(d.month().length(d.year()))
        .unwrap_or(first);
    (first, last)
}

/// `AAAA-MM` → primeiro dia do mês.
#[must_use]
pub fn parse_month(s: &str) -> Option<Date> {
    let (y, m) = s.split_once('-')?;
    let y: i32 = y.parse().ok()?;
    let m: u8 = m.parse().ok()?;
    if !(2000..=2100).contains(&y) {
        return None;
    }
    Date::from_calendar_date(y, Month::try_from(m).ok()?, 1).ok()
}

/// Ritmo: projeção para o fim do mês no passo atual e se a meta sai.
/// Fora do mês corrente, a projeção é o próprio valor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pace {
    pub projected: i64,
    pub on_track: bool,
    /// Quanto falta por dia (restantes, contando hoje) para bater a meta.
    pub per_day: i64,
    pub days_left: i64,
}

#[must_use]
pub fn pace(metric: Metric, value: i64, target: i64, month: Date, today: Date) -> Pace {
    let (first, last) = month_bounds(month);
    if today > last || today < first || metric == Metric::Ticket {
        let done = today > last || metric == Metric::Ticket;
        return Pace {
            projected: value,
            on_track: value >= target,
            per_day: 0,
            days_left: if done && today > last {
                0
            } else {
                (last - today).whole_days().max(0) + 1
            },
        };
    }
    let elapsed = (today - first).whole_days() + 1;
    let total = (last - first).whole_days() + 1;
    let days_left = total - elapsed + 1;
    let projected = value * total / elapsed;
    let missing = (target - value).max(0);
    Pace {
        projected,
        on_track: projected >= target,
        per_day: (missing + days_left - 1) / days_left,
        days_left,
    }
}

/// Texto da bonificação lançada nas comissões.
#[must_use]
pub fn bonus_note(metric: Metric, month: Date) -> String {
    const MONTHS: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    format!(
        "Meta de {} de {} atingida",
        metric.label().to_lowercase(),
        MONTHS[usize::from(u8::from(month.month())) - 1]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn valor_por_metrica() {
        let t = Totals {
            revenue_cents: 90_000,
            services: 7,
            products_cents: 12_000,
            orders: 6,
        };
        assert_eq!(t.value(Metric::Revenue), 90_000);
        assert_eq!(t.value(Metric::Services), 7);
        assert_eq!(t.value(Metric::Products), 12_000);
        assert_eq!(t.value(Metric::Ticket), 15_000);
        assert_eq!(Totals::default().value(Metric::Ticket), 0);
    }

    #[test]
    fn progresso_passa_de_cem() {
        assert_eq!(progress_bp(5_000, 10_000), 5_000);
        assert_eq!(progress_bp(15_000, 10_000), 15_000);
        assert_eq!(progress_bp(-1, 10_000), 0);
        assert_eq!(progress_bp(1, 0), 0);
    }

    #[test]
    fn validacao() {
        assert!(check(Metric::Revenue, 1_000_000, 20_000).is_ok());
        assert_eq!(check(Metric::Services, 0, 0).unwrap_err().field, "target");
        assert_eq!(
            check(Metric::Services, 200_000, 0).unwrap_err().field,
            "target"
        );
        assert_eq!(
            check(Metric::Revenue, 100, -1).unwrap_err().field,
            "bonus_cents"
        );
    }

    #[test]
    fn meses() {
        assert_eq!(parse_month("2026-02"), Some(date!(2026 - 02 - 01)));
        assert_eq!(parse_month("2026-13"), None);
        assert_eq!(parse_month("x"), None);
        assert_eq!(
            month_bounds(date!(2028 - 02 - 10)),
            (date!(2028 - 02 - 01), date!(2028 - 02 - 29))
        );
    }

    #[test]
    fn ritmo_do_mes() {
        // 10 de 30 dias, fez 3.000 de 10.000: projeta 9.000, não chega.
        let p = pace(
            Metric::Revenue,
            3_000,
            10_000,
            date!(2026 - 11 - 01),
            date!(2026 - 11 - 10),
        );
        assert_eq!(p.projected, 9_000);
        assert!(!p.on_track);
        assert_eq!(p.days_left, 21);
        assert_eq!(p.per_day, 334);
        // Mês encerrado: projeção é o realizado.
        let p = pace(
            Metric::Services,
            12,
            10,
            date!(2026 - 10 - 01),
            date!(2026 - 11 - 10),
        );
        assert_eq!(p.projected, 12);
        assert!(p.on_track);
        assert_eq!(p.days_left, 0);
    }

    #[test]
    fn texto_do_bonus() {
        assert_eq!(
            bonus_note(Metric::Services, date!(2026 - 12 - 01)),
            "Meta de serviços feitos de dezembro atingida"
        );
    }
}
