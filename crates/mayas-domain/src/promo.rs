//! Promoções e cupons (MK-08, CM-02): período, dias da semana, serviços e
//! produtos alcançados, desconto percentual ou fixo, limites de uso e regra
//! de comissão.

use serde::{Deserialize, Serialize};
use time::{Date, Weekday};

use crate::catalog::round_div;
use crate::sales::allocate;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PromoError {
    #[error("Dê um nome à promoção.")]
    Name,
    #[error("Desconto percentual de 0,01% a 100%.")]
    Percent,
    #[error("Desconto fixo precisa ser maior que zero.")]
    Fixed,
    #[error("A data final não pode ser antes da inicial.")]
    Period,
    #[error("Escolha pelo menos um dia da semana.")]
    Weekdays,
    #[error("Escolha os serviços ou produtos, ou marque \"todos\".")]
    Targets,
    #[error("Código do cupom: 3 a 20 letras ou números, sem espaço.")]
    Code,
    #[error("Limites de uso precisam ser maiores que zero.")]
    Limits,
    #[error("Cupom não encontrado.")]
    NotFound,
    #[error("Cupom inativo.")]
    Inactive,
    #[error("Cupom fora do período de validade.")]
    OutOfPeriod,
    #[error("Cupom não vale hoje (dia da semana).")]
    Weekday,
    #[error("Cupom esgotado.")]
    Exhausted,
    #[error("Este cliente já usou o cupom o máximo de vezes.")]
    PerClient,
    #[error("Cupom limitado por cliente: escolha o cliente da comanda.")]
    NeedsClient,
    #[error("Pedido mínimo para o cupom: {0}.")]
    MinOrder(String),
    #[error("Nenhum item da comanda entra neste cupom.")]
    NoEligible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Discount {
    Percent { bp: i32 },
    Fixed { cents: i64 },
}

impl Discount {
    /// Desconto sobre `base` (nunca passa da base).
    #[must_use]
    pub fn on(self, base: i64) -> i64 {
        let base = base.max(0);
        match self {
            Self::Percent { bp } => round_div(base * i64::from(bp.clamp(0, 10_000)), 10_000),
            Self::Fixed { cents } => cents.clamp(0, base),
        }
        .min(base)
    }
}

/// Dias da semana em bits: segunda = 1, terça = 2, ..., domingo = 64.
pub const ALL_DAYS: i32 = 0b111_1111;

#[must_use]
pub fn day_bit(d: Weekday) -> i32 {
    1 << d.number_days_from_monday()
}

/// Regras de uma promoção ou cupom, como ficam no banco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promo {
    pub active: bool,
    pub discount: Discount,
    pub starts_on: Option<Date>,
    pub ends_on: Option<Date>,
    pub weekdays: i32,
    pub max_uses: Option<i32>,
    pub max_per_client: Option<i32>,
    pub min_order_cents: i64,
}

impl Promo {
    /// Vale neste dia (período e dia da semana).
    #[must_use]
    pub fn valid_on(&self, day: Date) -> bool {
        self.active
            && self.starts_on.is_none_or(|s| day >= s)
            && self.ends_on.is_none_or(|e| day <= e)
            && self.weekdays & day_bit(day.weekday()) != 0
    }
}

/// Confere o cadastro.
///
/// # Errors
/// Nome vazio, desconto inválido, período invertido, sem dias, sem alvo,
/// código inválido ou limite zerado.
pub fn validate(
    name: &str,
    code: Option<&str>,
    p: &Promo,
    applies_all: bool,
    targets: usize,
) -> Result<(), PromoError> {
    if name.trim().is_empty() {
        return Err(PromoError::Name);
    }
    match p.discount {
        Discount::Percent { bp } if !(1..=10_000).contains(&bp) => return Err(PromoError::Percent),
        Discount::Fixed { cents } if cents <= 0 => return Err(PromoError::Fixed),
        _ => {}
    }
    if let (Some(s), Some(e)) = (p.starts_on, p.ends_on)
        && e < s
    {
        return Err(PromoError::Period);
    }
    if p.weekdays & ALL_DAYS == 0 {
        return Err(PromoError::Weekdays);
    }
    if !applies_all && targets == 0 {
        return Err(PromoError::Targets);
    }
    if let Some(c) = code
        && (!(3..=20).contains(&c.chars().count())
            || !c.chars().all(|ch| ch.is_ascii_alphanumeric()))
    {
        return Err(PromoError::Code);
    }
    if p.max_uses.is_some_and(|n| n <= 0)
        || p.max_per_client.is_some_and(|n| n <= 0)
        || p.min_order_cents < 0
    {
        return Err(PromoError::Limits);
    }
    Ok(())
}

/// Código do cupom normalizado (maiúsculas, sem espaços).
#[must_use]
pub fn normalize_code(c: &str) -> String {
    c.trim().to_uppercase().replace(' ', "")
}

/// Uso do cupom até agora.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub total: i64,
    pub by_client: i64,
}

/// Valor do cupom numa comanda: `eligible` traz o líquido de cada item
/// (depois do desconto no item) e se o cupom alcança aquele item.
/// Devolve o desconto e quanto cabe a cada item (soma igual ao desconto).
///
/// # Errors
/// Fora do período, esgotado, por cliente, pedido mínimo ou sem item.
pub fn coupon_value(
    p: &Promo,
    today: Date,
    usage: Usage,
    has_client: bool,
    eligible: &[(i64, bool)],
) -> Result<(i64, Vec<i64>), PromoError> {
    if !p.active {
        return Err(PromoError::Inactive);
    }
    if p.starts_on.is_some_and(|s| today < s) || p.ends_on.is_some_and(|e| today > e) {
        return Err(PromoError::OutOfPeriod);
    }
    if p.weekdays & day_bit(today.weekday()) == 0 {
        return Err(PromoError::Weekday);
    }
    if p.max_uses.is_some_and(|m| usage.total >= i64::from(m)) {
        return Err(PromoError::Exhausted);
    }
    if let Some(m) = p.max_per_client {
        if !has_client {
            return Err(PromoError::NeedsClient);
        }
        if usage.by_client >= i64::from(m) {
            return Err(PromoError::PerClient);
        }
    }
    let total: i64 = eligible.iter().map(|e| e.0.max(0)).sum();
    if total < p.min_order_cents {
        return Err(PromoError::MinOrder(crate::catalog::brl(p.min_order_cents)));
    }
    let weights: Vec<i64> = eligible
        .iter()
        .map(|(net, ok)| if *ok { (*net).max(0) } else { 0 })
        .collect();
    let base: i64 = weights.iter().sum();
    if base == 0 {
        return Err(PromoError::NoEligible);
    }
    let value = p.discount.on(base);
    Ok((value, allocate(value, &weights)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn promo(d: Discount) -> Promo {
        Promo {
            active: true,
            discount: d,
            starts_on: Some(date!(2026 - 12 - 01)),
            ends_on: Some(date!(2026 - 12 - 31)),
            weekdays: day_bit(Weekday::Tuesday) | day_bit(Weekday::Wednesday),
            max_uses: Some(2),
            max_per_client: None,
            min_order_cents: 0,
        }
    }

    #[test]
    fn desconto_percentual_e_fixo_com_teto() {
        assert_eq!(Discount::Percent { bp: 1_500 }.on(10_000), 1_500);
        assert_eq!(Discount::Percent { bp: 3_333 }.on(100), 33);
        assert_eq!(Discount::Fixed { cents: 2_000 }.on(1_500), 1_500);
        assert_eq!(Discount::Fixed { cents: 500 }.on(1_500), 500);
    }

    #[test]
    fn periodo_e_dia_da_semana() {
        let p = promo(Discount::Percent { bp: 1000 });
        // 08/12/2026 é terça; 10/12 quinta; 06/01/2027 quarta (fora do período).
        assert!(p.valid_on(date!(2026 - 12 - 08)));
        assert!(!p.valid_on(date!(2026 - 12 - 10)));
        assert!(!p.valid_on(date!(2027 - 01 - 06)));
        let off = Promo {
            active: false,
            ..p.clone()
        };
        assert!(!off.valid_on(date!(2026 - 12 - 08)));
    }

    #[test]
    fn cupom_confere_limites_e_reparte() {
        let p = promo(Discount::Percent { bp: 1000 });
        let tue = date!(2026 - 12 - 08);
        // 10% sobre os itens alcançados (100 + 50), o de 30 fica de fora.
        let (v, parts) = coupon_value(
            &p,
            tue,
            Usage::default(),
            false,
            &[(10_000, true), (5_000, true), (3_000, false)],
        )
        .unwrap();
        assert_eq!(v, 1_500);
        assert_eq!(parts, vec![1_000, 500, 0]);
        assert_eq!(
            coupon_value(
                &p,
                date!(2026 - 12 - 10),
                Usage::default(),
                false,
                &[(100, true)]
            ),
            Err(PromoError::Weekday)
        );
        assert_eq!(
            coupon_value(
                &p,
                tue,
                Usage {
                    total: 2,
                    by_client: 0
                },
                false,
                &[(100, true)]
            ),
            Err(PromoError::Exhausted)
        );
        assert_eq!(
            coupon_value(&p, tue, Usage::default(), false, &[(100, false)]),
            Err(PromoError::NoEligible)
        );
        let per = Promo {
            max_per_client: Some(1),
            min_order_cents: 5_000,
            ..p
        };
        assert_eq!(
            coupon_value(&per, tue, Usage::default(), false, &[(9_000, true)]),
            Err(PromoError::NeedsClient)
        );
        assert_eq!(
            coupon_value(
                &per,
                tue,
                Usage {
                    total: 0,
                    by_client: 1
                },
                true,
                &[(9_000, true)]
            ),
            Err(PromoError::PerClient)
        );
        assert!(matches!(
            coupon_value(&per, tue, Usage::default(), true, &[(4_000, true)]),
            Err(PromoError::MinOrder(_))
        ));
    }

    #[test]
    fn cadastro_valido() {
        let p = promo(Discount::Percent { bp: 1000 });
        assert_eq!(validate("Terça", Some("TERCA10"), &p, true, 0), Ok(()));
        assert_eq!(validate(" ", None, &p, true, 0), Err(PromoError::Name));
        assert_eq!(
            validate("x", Some("a b"), &p, true, 0),
            Err(PromoError::Code)
        );
        assert_eq!(validate("x", None, &p, false, 0), Err(PromoError::Targets));
        let bad = Promo {
            weekdays: 0,
            ..p.clone()
        };
        assert_eq!(
            validate("x", None, &bad, true, 0),
            Err(PromoError::Weekdays)
        );
        let inv = Promo {
            ends_on: Some(date!(2026 - 11 - 01)),
            ..p.clone()
        };
        assert_eq!(validate("x", None, &inv, true, 0), Err(PromoError::Period));
        let pc = Promo {
            discount: Discount::Percent { bp: 0 },
            ..p
        };
        assert_eq!(validate("x", None, &pc, true, 0), Err(PromoError::Percent));
        assert_eq!(normalize_code(" terca 10 "), "TERCA10");
    }
}
