//! Métricas do negócio para o backoffice (seção 4.5, V1.5): NPS dos donos,
//! churn, ativação e uso por módulo. Sem I/O.

use serde::Serialize;
use time::{Duration, OffsetDateTime};

/// Dias de casa antes da primeira pergunta de NPS.
pub const NPS_AFTER_DAYS: i64 = 14;
/// Intervalo entre respostas.
pub const NPS_EVERY_DAYS: i64 = 90;
/// Depois de "agora não", pergunta de novo em...
pub const NPS_SNOOZE_DAYS: i64 = 14;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Nps {
    pub answers: i64,
    pub promoters: i64,
    pub passives: i64,
    pub detractors: i64,
    /// De -100 a 100. `None` sem respostas.
    pub score: Option<i64>,
}

/// NPS clássico: % de promotores (9 e 10) menos % de detratores (0 a 6).
pub fn nps(scores: &[i32]) -> Nps {
    let mut n = Nps::default();
    for &s in scores {
        n.answers += 1;
        match s {
            9.. => n.promoters += 1,
            7 | 8 => n.passives += 1,
            _ => n.detractors += 1,
        }
    }
    if n.answers > 0 {
        let v = (n.promoters - n.detractors) * 100;
        // Arredonda para o inteiro mais próximo (meio para longe do zero).
        n.score = Some((2 * v + v.signum() * n.answers) / (2 * n.answers));
    }
    n
}

/// Mostra a pesquisa ao dono? Só depois de 14 dias de casa, uma vez a cada
/// 90 dias, e respeitando o "agora não" por 14 dias.
pub fn should_ask_nps(
    signup: OffsetDateTime,
    last_answer: Option<OffsetDateTime>,
    last_dismiss: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> bool {
    if now - signup < Duration::days(NPS_AFTER_DAYS) {
        return false;
    }
    if last_answer.is_some_and(|a| now - a < Duration::days(NPS_EVERY_DAYS)) {
        return false;
    }
    !last_dismiss.is_some_and(|d| now - d < Duration::days(NPS_SNOOZE_DAYS))
}

/// Comentário da pesquisa: até 1000 caracteres, sem espaços nas pontas.
pub fn check_nps(
    score: Option<i32>,
    comment: &str,
) -> Result<String, (&'static str, &'static str)> {
    if score.is_some_and(|s| !(0..=10).contains(&s)) {
        return Err(("score", "A nota vai de 0 a 10."));
    }
    let c = comment.trim();
    if c.chars().count() > 1000 {
        return Err(("comment", "Escreva no máximo 1000 caracteres."));
    }
    Ok(c.to_owned())
}

/// a / b em pontos-base (0 quando b = 0).
pub fn ratio_bp(a: i64, b: i64) -> i64 {
    if b <= 0 { 0 } else { (a * 10_000 + b / 2) / b }
}

/// Módulos acompanhados no uso por módulo: [chave, nome].
pub const MODULES: &[(&str, &str)] = &[
    ("agenda", "Agenda"),
    ("online", "Reserva online"),
    ("orders", "Comandas"),
    ("clients", "Clientes"),
    ("finance", "Financeiro"),
    ("cash", "Caixa"),
    ("stock", "Estoque"),
    ("packages", "Pacotes"),
    ("commissions", "Comissões"),
    ("messages", "Mensagens automáticas"),
    ("inbox", "Conversas"),
    ("forms", "Anamnese"),
    ("reports", "Relatórios"),
];

pub fn module_name(key: &str) -> &'static str {
    MODULES
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("Outro", |(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn nps_classico() {
        assert_eq!(nps(&[]).score, None);
        let n = nps(&[10, 9, 8, 7, 6, 0]);
        assert_eq!((n.promoters, n.passives, n.detractors), (2, 2, 2));
        assert_eq!(n.score, Some(0));
        assert_eq!(nps(&[10, 10, 10]).score, Some(100));
        assert_eq!(nps(&[3]).score, Some(-100));
        // 2 promotores, 1 detrator em 3 = 33,3 → 33
        assert_eq!(nps(&[9, 10, 5]).score, Some(33));
        // 1 promotor, 2 detratores em 3 = -33,3 → -33
        assert_eq!(nps(&[9, 1, 2]).score, Some(-33));
        // 1 de 8 = 12,5 → 13
        assert_eq!(nps(&[9, 7, 7, 7, 7, 7, 7, 7]).score, Some(13));
    }

    #[test]
    fn quando_perguntar() {
        let signup = datetime!(2026-11-01 12:00 UTC);
        let now = datetime!(2026-11-10 12:00 UTC);
        assert!(!should_ask_nps(signup, None, None, now));
        let now = datetime!(2026-11-20 12:00 UTC);
        assert!(should_ask_nps(signup, None, None, now));
        assert!(!should_ask_nps(
            signup,
            Some(datetime!(2026-11-19 12:00 UTC)),
            None,
            now
        ));
        assert!(should_ask_nps(
            signup,
            Some(datetime!(2026-08-01 12:00 UTC)),
            None,
            now
        ));
        assert!(!should_ask_nps(
            signup,
            None,
            Some(datetime!(2026-11-15 12:00 UTC)),
            now
        ));
        assert!(should_ask_nps(
            signup,
            None,
            Some(datetime!(2026-11-01 12:00 UTC)),
            now
        ));
    }

    #[test]
    fn validacao_e_razao() {
        assert!(check_nps(Some(11), "").is_err());
        assert!(check_nps(Some(-1), "").is_err());
        assert_eq!(check_nps(None, "  ok ").unwrap(), "ok");
        assert!(check_nps(Some(5), &"a".repeat(1001)).is_err());
        assert_eq!(ratio_bp(1, 3), 3333);
        assert_eq!(ratio_bp(1, 0), 0);
        assert_eq!(module_name("orders"), "Comandas");
        assert_eq!(module_name("x"), "Outro");
    }
}
