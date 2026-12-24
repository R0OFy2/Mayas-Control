//! Ranking da equipe (CO-10): ocupação, ticket médio, retorno de clientes e
//! avaliação, com pesos do salão. Cada métrica vira uma nota de 0 a 1 e a
//! pontuação é a média ponderada (0 a 1000) só das métricas que a
//! profissional tem: sem avaliações no período, a avaliação não pesa contra.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weights {
    pub occupancy: u8,
    pub ticket: u8,
    pub retention: u8,
    pub rating: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub weights: Weights,
    /// Comandas mínimas no período para entrar no ranking.
    pub min_orders: u32,
    /// Avaliações mínimas para a nota contar.
    pub min_reviews: u32,
    /// A equipe vê o ranking completo (sem valores das outras).
    pub show_team: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            weights: Weights {
                occupancy: 25,
                ticket: 25,
                retention: 25,
                rating: 25,
            },
            min_orders: 5,
            min_reviews: 3,
            show_team: false,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), (&'static str, &'static str)> {
        let w = self.weights;
        if [w.occupancy, w.ticket, w.retention, w.rating]
            .iter()
            .any(|x| *x > 100)
        {
            return Err(("weights", "Cada peso vai de 0 a 100."));
        }
        if u32::from(w.occupancy)
            + u32::from(w.ticket)
            + u32::from(w.retention)
            + u32::from(w.rating)
            == 0
        {
            return Err(("weights", "Dê peso a pelo menos uma métrica."));
        }
        if self.min_orders > 500 {
            return Err(("min_orders", "Use até 500 comandas."));
        }
        if self.min_reviews > 100 {
            return Err(("min_reviews", "Use até 100 avaliações."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub id: uuid::Uuid,
    pub name: String,
    pub orders: i64,
    /// Ocupação da agenda em pontos-base (0 a 10.000). `None` = não atende pela agenda.
    pub occupancy_bp: Option<i64>,
    pub ticket_cents: i64,
    /// Clientes que voltaram, em pontos-base.
    pub retention_bp: i64,
    /// Média das notas (0 a 10) ×100 e quantas avaliações.
    pub rating_x100: i64,
    pub reviews: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Occupancy,
    Ticket,
    Retention,
    Rating,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub id: uuid::Uuid,
    /// 1 = primeira. `None` = fora do ranking (poucas comandas).
    pub position: Option<u32>,
    /// 0 a 1000.
    pub score: i64,
    /// Métricas em que ela é a melhor entre as ranqueadas.
    pub leads: Vec<Metric>,
}

type Getter<'a> = Box<dyn Fn(&Input) -> Option<i64> + 'a>;

fn part(w: u8, v: Option<f64>) -> (f64, f64) {
    match v {
        Some(x) if w > 0 => (f64::from(w) * x.clamp(0.0, 1.0), f64::from(w)),
        _ => (0.0, 0.0),
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
#[must_use]
pub fn rank(rows: &[Input], s: &Settings) -> Vec<Ranked> {
    let eligible = |r: &Input| r.orders >= i64::from(s.min_orders) && r.orders > 0;
    let rated = |r: &Input| r.reviews >= i64::from(s.min_reviews.max(1));
    let max_ticket = rows
        .iter()
        .filter(|r| eligible(r))
        .map(|r| r.ticket_cents)
        .max()
        .unwrap_or(0);
    let mut out: Vec<Ranked> = rows
        .iter()
        .map(|r| {
            if !eligible(r) {
                return Ranked {
                    id: r.id,
                    position: None,
                    score: 0,
                    leads: Vec::new(),
                };
            }
            let w = s.weights;
            let parts = [
                part(w.occupancy, r.occupancy_bp.map(|b| b as f64 / 10_000.0)),
                part(
                    w.ticket,
                    (max_ticket > 0).then_some(r.ticket_cents as f64 / max_ticket as f64),
                ),
                part(w.retention, Some(r.retention_bp as f64 / 10_000.0)),
                part(w.rating, rated(r).then_some(r.rating_x100 as f64 / 1000.0)),
            ];
            let (num, den) = parts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
            let score = if den > 0.0 {
                (num / den * 1000.0).round() as i64
            } else {
                0
            };
            Ranked {
                id: r.id,
                position: Some(0),
                score,
                leads: Vec::new(),
            }
        })
        .collect();
    // Posição: maior pontuação primeiro; empate fica com quem atendeu mais e depois pelo nome.
    let mut order: Vec<usize> = (0..rows.len())
        .filter(|i| out[*i].position.is_some())
        .collect();
    order.sort_by(|a, b| {
        out[*b]
            .score
            .cmp(&out[*a].score)
            .then(rows[*b].orders.cmp(&rows[*a].orders))
            .then(rows[*a].name.cmp(&rows[*b].name))
    });
    for (k, i) in order.iter().enumerate() {
        out[*i].position = Some(u32::try_from(k + 1).unwrap_or(u32::MAX));
    }
    // Quem lidera cada métrica (só se tiver mais de uma ranqueada).
    if order.len() > 1 {
        let best = |f: &dyn Fn(&Input) -> Option<i64>| -> Option<i64> {
            order
                .iter()
                .filter_map(|i| f(&rows[*i]))
                .max()
                .filter(|v| *v > 0)
        };
        let metrics: [(Metric, Getter<'_>); 4] = [
            (Metric::Occupancy, Box::new(|r: &Input| r.occupancy_bp)),
            (Metric::Ticket, Box::new(|r: &Input| Some(r.ticket_cents))),
            (
                Metric::Retention,
                Box::new(|r: &Input| Some(r.retention_bp)),
            ),
            (
                Metric::Rating,
                Box::new(move |r: &Input| rated(r).then_some(r.rating_x100)),
            ),
        ];
        for (m, f) in &metrics {
            if let Some(b) = best(f.as_ref()) {
                let holders: Vec<usize> = order
                    .iter()
                    .copied()
                    .filter(|i| f(&rows[*i]) == Some(b))
                    .collect();
                // Empate de todas não destaca ninguém.
                if holders.len() < order.len() {
                    for i in holders {
                        out[i].leads.push(*m);
                    }
                }
            }
        }
    }
    out
}

/// Subiu (positivo) ou desceu (negativo) em relação ao período anterior.
#[must_use]
pub fn movement(now: Option<u32>, before: Option<u32>) -> Option<i64> {
    match (now, before) {
        (Some(n), Some(b)) => Some(i64::from(b) - i64::from(n)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn row(
        name: &str,
        orders: i64,
        occ: i64,
        ticket: i64,
        ret: i64,
        rating: i64,
        reviews: i64,
    ) -> Input {
        Input {
            id: Uuid::now_v7(),
            name: name.to_owned(),
            orders,
            occupancy_bp: Some(occ),
            ticket_cents: ticket,
            retention_bp: ret,
            rating_x100: rating,
            reviews,
        }
    }

    #[test]
    fn pontua_e_ordena() {
        let s = Settings::default();
        let rows = vec![
            row("Ana", 20, 8000, 15000, 6000, 950, 5),
            row("Bia", 12, 6000, 10000, 4000, 800, 4),
            row("Carla", 2, 9000, 30000, 9000, 1000, 9),
        ];
        let r = rank(&rows, &s);
        assert_eq!(r[0].position, Some(1));
        assert_eq!(r[1].position, Some(2));
        assert_eq!(r[2].position, None, "poucas comandas");
        // Ana: (0,80 + 1,00 + 0,60 + 0,95) / 4 = 0,8375
        assert_eq!(r[0].score, 838);
        assert_eq!(r[0].leads.len(), 4);
        assert!(r[1].leads.is_empty());
    }

    #[test]
    fn sem_avaliacoes_nao_pesa_contra() {
        let s = Settings::default();
        let rows = vec![
            row("Ana", 10, 5000, 10000, 5000, 0, 0),
            row("Bia", 10, 5000, 10000, 5000, 1000, 1),
        ];
        let r = rank(&rows, &s);
        // Ana sem avaliação: média das outras três = (0,5 + 1 + 0,5)/3.
        assert_eq!(r[0].score, 667);
        // Bia tem 1 avaliação só (mínimo 3): também não conta.
        assert_eq!(r[1].score, 667);
        // Empate: mesmo número de comandas, vence pelo nome.
        assert_eq!(r[0].position, Some(1));
        // Tudo empatado: ninguém lidera nada.
        assert!(r.iter().all(|x| x.leads.is_empty()));
    }

    #[test]
    fn pesos_e_validacao() {
        let mut s = Settings {
            weights: Weights {
                occupancy: 0,
                ticket: 100,
                retention: 0,
                rating: 0,
            },
            ..Settings::default()
        };
        let rows = vec![
            row("Ana", 10, 9000, 5000, 9000, 1000, 9),
            row("Bia", 10, 1000, 10000, 1000, 100, 9),
        ];
        let r = rank(&rows, &s);
        assert_eq!(r[1].position, Some(1));
        assert_eq!(r[1].score, 1000);
        assert_eq!(r[0].score, 500);
        s.weights.ticket = 0;
        assert!(s.validate().is_err());
        s.weights.ticket = 101;
        assert!(s.validate().is_err());
        assert_eq!(movement(Some(1), Some(3)), Some(2));
        assert_eq!(movement(Some(2), None), None);
    }
}
