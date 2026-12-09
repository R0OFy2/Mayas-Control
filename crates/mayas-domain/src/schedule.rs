//! Expediente semanal do profissional (CO-01) e aritmética de intervalos
//! usada pela disponibilidade da agenda (AG-06).
//!
//! Horários do expediente são minutos desde a meia-noite no fuso da unidade.
//! Um dia pode ter vários turnos; o intervalo de almoço é o espaço entre
//! dois turnos.

use serde::{Deserialize, Serialize};

/// Intervalo semiaberto `[start, end)`. A unidade (minuto do dia, segundo
/// Unix...) depende do uso; as operações só exigem ordem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Interval {
    pub start: i64,
    pub end: i64,
}

impl Interval {
    #[must_use]
    pub const fn new(start: i64, end: i64) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub const fn len(self) -> i64 {
        self.end - self.start
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.end <= self.start
    }

    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// Ordena e junta intervalos que se tocam ou se sobrepõem.
#[must_use]
pub fn merge(mut items: Vec<Interval>) -> Vec<Interval> {
    items.retain(|i| !i.is_empty());
    items.sort();
    let mut out: Vec<Interval> = Vec::with_capacity(items.len());
    for i in items {
        match out.last_mut() {
            Some(last) if i.start <= last.end => last.end = last.end.max(i.end),
            _ => out.push(i),
        }
    }
    out
}

/// `base − cortes`: o que sobra de `base` depois de retirar os cortes.
#[must_use]
pub fn subtract(base: &[Interval], cuts: &[Interval]) -> Vec<Interval> {
    let cuts = merge(cuts.to_vec());
    let mut out = Vec::new();
    for b in merge(base.to_vec()) {
        let mut cursor = b.start;
        for c in cuts.iter().filter(|c| c.overlaps(b)) {
            if c.start > cursor {
                out.push(Interval::new(cursor, c.start));
            }
            cursor = cursor.max(c.end);
        }
        if cursor < b.end {
            out.push(Interval::new(cursor, b.end));
        }
    }
    out
}

pub const MINUTES_PER_DAY: i64 = 24 * 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    #[error("horário fora do dia (00:00 a 24:00)")]
    OutOfDay,
    #[error("o fim do turno precisa ser depois do início")]
    Inverted,
    #[error("turnos do mesmo dia não podem se sobrepor")]
    Overlap,
}

/// Expediente semanal: índice 0 = domingo ... 6 = sábado.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekSchedule {
    pub days: [Vec<Interval>; 7],
}

impl WeekSchedule {
    /// Segunda a sábado das 9h às 19h com almoço das 12h às 13h; domingo
    /// fechado. Usado no cadastro rápido e nos dados de exemplo.
    #[must_use]
    pub fn standard() -> Self {
        let day = vec![
            Interval::new(9 * 60, 12 * 60),
            Interval::new(13 * 60, 19 * 60),
        ];
        Self {
            days: [
                vec![],
                day.clone(),
                day.clone(),
                day.clone(),
                day.clone(),
                day.clone(),
                vec![Interval::new(9 * 60, 14 * 60)],
            ],
        }
    }

    pub fn validate(&self) -> Result<(), ScheduleError> {
        for day in &self.days {
            let mut sorted = day.clone();
            sorted.sort();
            for (i, s) in sorted.iter().enumerate() {
                if s.start < 0 || s.end > MINUTES_PER_DAY {
                    return Err(ScheduleError::OutOfDay);
                }
                if s.is_empty() {
                    return Err(ScheduleError::Inverted);
                }
                if i > 0 && sorted[i - 1].end > s.start {
                    return Err(ScheduleError::Overlap);
                }
            }
        }
        Ok(())
    }

    /// Turnos do dia da semana (0 = domingo), ordenados.
    #[must_use]
    pub fn shifts(&self, weekday_from_sunday: usize) -> Vec<Interval> {
        merge(self.days[weekday_from_sunday % 7].clone())
    }

    /// Minutos trabalhados na semana.
    #[must_use]
    pub fn weekly_minutes(&self) -> i64 {
        (0..7)
            .map(|d| self.shifts(d).iter().map(|i| i.len()).sum::<i64>())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iv(a: i64, b: i64) -> Interval {
        Interval::new(a, b)
    }

    #[test]
    fn junta_intervalos_que_se_tocam() {
        assert_eq!(
            merge(vec![iv(5, 8), iv(1, 3), iv(3, 4), iv(7, 9)]),
            vec![iv(1, 4), iv(5, 9)]
        );
    }

    #[test]
    fn subtrai_cortes_do_meio_e_das_pontas() {
        let base = [iv(0, 100)];
        let cuts = [iv(-5, 10), iv(40, 50), iv(45, 60), iv(95, 200)];
        assert_eq!(subtract(&base, &cuts), vec![iv(10, 40), iv(60, 95)]);
    }

    #[test]
    fn subtrair_tudo_nao_sobra_nada() {
        assert!(subtract(&[iv(10, 20)], &[iv(0, 30)]).is_empty());
        assert_eq!(subtract(&[iv(10, 20)], &[]), vec![iv(10, 20)]);
    }

    #[test]
    fn expediente_padrao_e_valido() {
        let s = WeekSchedule::standard();
        s.validate().unwrap();
        assert!(s.shifts(0).is_empty());
        // 5 dias x 9 h + sábado 5 h
        assert_eq!(s.weekly_minutes(), (5 * 9 + 5) * 60);
    }

    #[test]
    fn expediente_invalido() {
        let mut s = WeekSchedule::default();
        s.days[1] = vec![iv(600, 500)];
        assert_eq!(s.validate(), Err(ScheduleError::Inverted));
        s.days[1] = vec![iv(500, 700), iv(600, 800)];
        assert_eq!(s.validate(), Err(ScheduleError::Overlap));
        s.days[1] = vec![iv(1000, 1500)];
        assert_eq!(s.validate(), Err(ScheduleError::OutOfDay));
    }
}
