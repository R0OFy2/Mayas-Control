//! Fidelidade por pontos e níveis e indicação premiada (MK-11).
//!
//! - A cliente ganha pontos pelo valor pago na comanda (sem a parte paga com
//!   cashback), com bônus do nível dela.
//! - O nível vem dos pontos ganhos nos últimos 12 meses, não do saldo: trocar
//!   pontos não derruba o nível.
//! - Cada lote de pontos vence em `validity_days`; trocas e estornos consomem
//!   os lotes mais antigos primeiro.
//! - Indicação: quando a indicada fecha a primeira comanda, as duas ganham.

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier {
    pub name: String,
    /// Pontos ganhos em 12 meses para entrar no nível.
    pub min_points: u32,
    /// Bônus sobre os pontos ganhos (pontos-base; 1000 = +10%).
    pub bonus_bp: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Pontos por R$ 1,00 pago.
    pub points_per_real: u32,
    pub validity_days: u32,
    pub tiers: Vec<Tier>,
    pub referral_enabled: bool,
    /// Pontos para quem indicou e para a indicada, na 1ª comanda dela.
    pub referrer_points: u32,
    pub referred_points: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            points_per_real: 1,
            validity_days: 365,
            tiers: vec![
                Tier {
                    name: "Bronze".into(),
                    min_points: 0,
                    bonus_bp: 0,
                },
                Tier {
                    name: "Prata".into(),
                    min_points: 1000,
                    bonus_bp: 1000,
                },
                Tier {
                    name: "Ouro".into(),
                    min_points: 3000,
                    bonus_bp: 2500,
                },
            ],
            referral_enabled: true,
            referrer_points: 200,
            referred_points: 100,
        }
    }
}

impl Settings {
    /// # Errors
    /// Campo fora da faixa, com a mensagem para a tela.
    pub fn validate(&self) -> Result<(), (&'static str, &'static str)> {
        if !(1..=100).contains(&self.points_per_real) {
            return Err(("points_per_real", "Use de 1 a 100 pontos por real."));
        }
        if !(30..=1095).contains(&self.validity_days) {
            return Err(("validity_days", "Os pontos valem de 30 a 1095 dias."));
        }
        if self.tiers.is_empty() || self.tiers.len() > 5 {
            return Err(("tiers", "Use de 1 a 5 níveis."));
        }
        if self.tiers[0].min_points != 0 {
            return Err(("tiers", "O primeiro nível começa em 0 ponto."));
        }
        for (i, t) in self.tiers.iter().enumerate() {
            let n = t.name.trim().chars().count();
            if n == 0 || n > 20 {
                return Err(("tiers", "Dê um nome de até 20 letras a cada nível."));
            }
            if t.bonus_bp > 10_000 {
                return Err(("tiers", "O bônus de nível vai até 100%."));
            }
            if i > 0 && t.min_points <= self.tiers[i - 1].min_points {
                return Err(("tiers", "Cada nível precisa de mais pontos que o anterior."));
            }
        }
        if self.referrer_points > 100_000 || self.referred_points > 100_000 {
            return Err(("referrer_points", "Até 100.000 pontos por indicação."));
        }
        Ok(())
    }

    /// Nível pelos pontos ganhos em 12 meses e quanto falta para o próximo.
    #[must_use]
    pub fn tier(&self, earned_12m: i64) -> (usize, Option<i64>) {
        let i = self
            .tiers
            .iter()
            .rposition(|t| i64::from(t.min_points) <= earned_12m)
            .unwrap_or(0);
        let next = self
            .tiers
            .get(i + 1)
            .map(|t| i64::from(t.min_points) - earned_12m);
        (i, next)
    }

    /// Pontos de uma comanda paga com `paid_cents` (sem cashback).
    #[must_use]
    pub fn earn(&self, paid_cents: i64, bonus_bp: u32) -> i64 {
        if paid_cents <= 0 {
            return 0;
        }
        let base = paid_cents * i64::from(self.points_per_real) / 100;
        base * (10_000 + i64::from(bonus_bp)) / 10_000
    }

    #[must_use]
    pub fn expiry(&self, from: Date) -> Date {
        from.checked_add(Duration::days(i64::from(self.validity_days)))
            .unwrap_or(from)
    }
}

/// Lançamento do extrato, como está no banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub on: Date,
    pub points: i64,
    pub expires_on: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Balance {
    pub available: i64,
    /// Pontos que vencem nos próximos 30 dias e a data do primeiro vencimento.
    pub expiring: i64,
    #[serde(skip)]
    pub expiring_on: Option<Date>,
    /// Pontos já vencidos (para o extrato).
    pub expired: i64,
}

/// Saldo por lotes: o que entra vira um lote com validade; o que sai consome
/// os lotes mais antigos ainda válidos naquela data.
#[must_use]
pub fn balance(entries: &[Entry], today: Date) -> Balance {
    let mut es = entries.to_vec();
    es.sort_by_key(|e| e.on);
    let mut lots: Vec<(i64, Option<Date>)> = Vec::new();
    let mut debt = 0_i64;
    let mut expired = 0_i64;
    let drop_expired = |lots: &mut Vec<(i64, Option<Date>)>, at: Date, expired: &mut i64| {
        lots.retain(|(p, x)| {
            let gone = x.is_some_and(|x| x < at);
            if gone {
                *expired += p;
            }
            !gone
        });
    };
    for e in es {
        drop_expired(&mut lots, e.on, &mut expired);
        if e.points > 0 {
            let mut p = e.points;
            let pay = p.min(debt);
            debt -= pay;
            p -= pay;
            if p > 0 {
                lots.push((p, e.expires_on));
            }
        } else {
            let mut need = -e.points;
            for l in &mut lots {
                let take = l.0.min(need);
                l.0 -= take;
                need -= take;
                if need == 0 {
                    break;
                }
            }
            lots.retain(|l| l.0 > 0);
            debt += need;
        }
    }
    drop_expired(&mut lots, today, &mut expired);
    let soon = today + Duration::days(30);
    let expiring_lots: Vec<&(i64, Option<Date>)> = lots
        .iter()
        .filter(|(_, x)| x.is_some_and(|x| x <= soon))
        .collect();
    Balance {
        available: lots.iter().map(|l| l.0).sum::<i64>() - debt,
        expiring: expiring_lots.iter().map(|l| l.0).sum(),
        expiring_on: expiring_lots.iter().filter_map(|l| l.1).min(),
        expired,
    }
}

/// Código do link de indicação (sem letras que confundem: O/0, I/1).
#[must_use]
pub fn referral_code(seed: u128) -> String {
    const ABC: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut s = seed;
    (0..7)
        .map(|_| {
            let c = ABC[(s % 32) as usize] as char;
            s /= 32;
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn pontos_e_niveis() {
        let s = Settings::default();
        assert!(s.validate().is_ok());
        assert_eq!(s.earn(15_050, 0), 150);
        assert_eq!(s.earn(15_000, 1000), 165);
        assert_eq!(s.earn(-10, 0), 0);
        assert_eq!(s.tier(0), (0, Some(1000)));
        assert_eq!(s.tier(1200), (1, Some(1800)));
        assert_eq!(s.tier(5000), (2, None));
        let mut bad = s.clone();
        bad.tiers[1].min_points = 0;
        assert!(bad.validate().is_err());
        bad = s.clone();
        bad.tiers[0].min_points = 10;
        assert!(bad.validate().is_err());
        assert_eq!(referral_code(0).len(), 7);
        assert_ne!(referral_code(1), referral_code(2));
    }

    #[test]
    fn saldo_por_lotes() {
        let e = |on, points, x| Entry {
            on,
            points,
            expires_on: x,
        };
        let es = [
            e(date!(2026 - 01 - 10), 100, Some(date!(2026 - 06 - 10))),
            e(date!(2026 - 03 - 01), 200, Some(date!(2027 - 03 - 01))),
            // Troca consome o lote mais antigo primeiro.
            e(date!(2026 - 04 - 01), -150, None),
        ];
        let b = balance(&es, date!(2026 - 05 - 01));
        assert_eq!(b.available, 150);
        assert_eq!(b.expired, 0);
        // Depois de 10/06 o primeiro lote já tinha sido usado: nada vence.
        let b = balance(&es, date!(2026 - 07 - 01));
        assert_eq!(b.available, 150);
        // Sem a troca, os 100 vencem.
        let b = balance(&es[..2], date!(2026 - 07 - 01));
        assert_eq!(b.available, 200);
        assert_eq!(b.expired, 100);
        // Vencendo em 30 dias.
        let b = balance(&es[..2], date!(2026 - 05 - 20));
        assert_eq!(b.expiring, 100);
        assert_eq!(b.expiring_on, Some(date!(2026 - 06 - 10)));
        // Estorno maior que o saldo vira dívida e come o próximo lote.
        let es2 = [
            e(date!(2026 - 01 - 01), 50, None),
            e(date!(2026 - 01 - 02), -80, None),
            e(date!(2026 - 01 - 03), 100, None),
        ];
        assert_eq!(balance(&es2, date!(2026 - 02 - 01)).available, 70);
    }
}
