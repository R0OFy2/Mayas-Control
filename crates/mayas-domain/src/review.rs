//! Avaliações pós-atendimento e NPS (MK-09).

use serde::Serialize;

/// Nota de 0 a 10 ("de 0 a 10, quanto você recomendaria o salão?").
pub const MAX_SCORE: i32 = 10;
/// Nota até aqui gera tarefa para o gerente (detratores do NPS).
pub const LOW_SCORE: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct Nps {
    pub answers: i64,
    pub promoters: i64,
    pub passives: i64,
    pub detractors: i64,
    /// % promotores − % detratores, de −100 a 100.
    pub score: i64,
    /// Média das notas × 10 (ex.: 87 = 8,7).
    pub average_x10: i64,
}

/// NPS de um conjunto de notas.
#[must_use]
pub fn nps(scores: &[i32]) -> Nps {
    let answers = scores.len() as i64;
    if answers == 0 {
        return Nps::default();
    }
    let promoters = scores.iter().filter(|s| **s >= 9).count() as i64;
    let detractors = scores.iter().filter(|s| **s <= LOW_SCORE).count() as i64;
    let sum: i64 = scores.iter().map(|s| i64::from(*s)).sum();
    Nps {
        answers,
        promoters,
        passives: answers - promoters - detractors,
        detractors,
        score: signed_round((promoters - detractors) * 100, answers),
        average_x10: signed_round(sum * 10, answers),
    }
}

/// Divisão arredondada para o inteiro mais próximo (metade se afasta do zero).
const fn signed_round(num: i64, den: i64) -> i64 {
    let q = (num.abs() * 2 + den) / (2 * den);
    if num < 0 { -q } else { q }
}

/// Nota válida?
#[must_use]
pub fn valid(score: i32) -> bool {
    (0..=MAX_SCORE).contains(&score)
}

/// Nota baixa vira tarefa para o gerente.
#[must_use]
pub fn needs_followup(score: i32) -> bool {
    score <= LOW_SCORE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nps_classico() {
        // 5 promotores, 3 neutros, 2 detratores: (50% − 20%) = 30.
        let n = nps(&[10, 9, 9, 10, 9, 8, 7, 8, 3, 6]);
        assert_eq!(n.promoters, 5);
        assert_eq!(n.passives, 3);
        assert_eq!(n.detractors, 2);
        assert_eq!(n.score, 30);
        assert_eq!(n.average_x10, 79);
        assert_eq!(nps(&[]), Nps::default());
        assert_eq!(nps(&[0]).score, -100);
    }

    #[test]
    fn nota_baixa_e_validade() {
        assert!(needs_followup(6));
        assert!(!needs_followup(7));
        assert!(valid(0) && valid(10) && !valid(11) && !valid(-1));
    }
}
