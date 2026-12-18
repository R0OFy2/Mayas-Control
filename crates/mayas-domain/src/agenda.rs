//! Agenda (AG-01 a AG-12): status, disponibilidade, conflitos, pausa de
//! química, recorrência e lista de espera.
//!
//! Horários do dia são minutos desde a meia-noite no fuso do salão; a
//! conversão para `timestamptz` fica no banco.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month};

use crate::schedule::{Interval, merge, subtract};

/// Status do agendamento (AG-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Não confirmado.
    Unconfirmed,
    Confirmed,
    /// Cliente chegou, aguardando atendimento (ou comanda aberta).
    Waiting,
    InService,
    /// Faturado: a comanda foi fechada.
    Billed,
    Cancelled,
    NoShow,
}

impl Status {
    pub const ALL: [Self; 7] = [
        Self::Unconfirmed,
        Self::Confirmed,
        Self::Waiting,
        Self::InService,
        Self::Billed,
        Self::Cancelled,
        Self::NoShow,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unconfirmed => "unconfirmed",
            Self::Confirmed => "confirmed",
            Self::Waiting => "waiting",
            Self::InService => "in_service",
            Self::Billed => "billed",
            Self::Cancelled => "cancelled",
            Self::NoShow => "no_show",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.as_str() == s)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unconfirmed => "Não confirmado",
            Self::Confirmed => "Confirmado",
            Self::Waiting => "Aguardando",
            Self::InService => "Em atendimento",
            Self::Billed => "Faturado",
            Self::Cancelled => "Cancelado",
            Self::NoShow => "Falta",
        }
    }

    /// Ocupa o horário da profissional?
    #[must_use]
    pub const fn occupies(self) -> bool {
        !matches!(self, Self::Cancelled | Self::NoShow)
    }

    /// Pode ser remarcado ou ter os serviços trocados?
    #[must_use]
    pub const fn editable(self) -> bool {
        matches!(
            self,
            Self::Unconfirmed | Self::Confirmed | Self::Waiting | Self::InService
        )
    }

    /// Mudança de status permitida pela tela da agenda. Faturado só vem
    /// da comanda (e só sai dele reabrindo a comanda).
    #[must_use]
    pub const fn can_change_to(self, to: Self) -> bool {
        use Status::{Billed, Cancelled, Confirmed, InService, NoShow, Unconfirmed, Waiting};
        match (self, to) {
            (a, b) if a as u8 == b as u8 => false,
            (_, Billed) | (Billed, _) => false,
            (Unconfirmed | Confirmed | Waiting | InService, _) => true,
            // Desfazer cancelamento ou falta volta para a fila normal.
            (Cancelled | NoShow, Unconfirmed | Confirmed) => true,
            (Cancelled | NoShow, _) => false,
        }
    }
}

/// Intervalos em que a profissional está realmente ocupada num serviço,
/// liberando a pausa de química (AG-11).
#[must_use]
pub fn busy_parts(start: i64, duration: i64, pause_offset: i64, pause: i64) -> Vec<Interval> {
    let end = start + duration;
    if pause <= 0 || pause_offset < 0 || pause_offset + pause > duration {
        return vec![Interval::new(start, end)];
    }
    let a = Interval::new(start, start + pause_offset);
    let b = Interval::new(start + pause_offset + pause, end);
    [a, b].into_iter().filter(|i| !i.is_empty()).collect()
}

/// Disponibilidade = expediente − bloqueios − agendamentos (AG-06).
#[must_use]
pub fn availability(shifts: &[Interval], blocks: &[Interval], busy: &[Interval]) -> Vec<Interval> {
    let cuts: Vec<Interval> = blocks.iter().chain(busy).copied().collect();
    subtract(&merge(shifts.to_vec()), &merge(cuts))
}

/// Inícios possíveis para um serviço de `duration` minutos, de `step` em
/// `step`, dentro dos intervalos livres. `not_before` corta horários que já
/// passaram (ou a antecedência mínima do agendamento online).
#[must_use]
pub fn free_starts(free: &[Interval], duration: i64, step: i64, not_before: i64) -> Vec<i64> {
    let step = step.max(5);
    let mut out = Vec::new();
    for i in free {
        // Alinha à grade (09:00, 09:15...) sem sair do intervalo.
        let mut t = ((i.start.max(not_before) + step - 1) / step) * step;
        while t + duration <= i.end {
            out.push(t);
            t += step;
        }
    }
    out
}

/// Por que um horário não pode ser marcado sem encaixe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clash {
    /// Fora do expediente da profissional.
    OffHours,
    /// Sobre um bloqueio.
    Blocked,
    /// Sobre outro atendimento.
    Overlap,
}

impl Clash {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::OffHours => "Fora do expediente da profissional.",
            Self::Blocked => "O horário está bloqueado.",
            Self::Overlap => "A profissional já tem atendimento nesse horário.",
        }
    }
}

/// Confere um atendimento contra o dia da profissional. Devolve o primeiro
/// problema encontrado; vazio = pode marcar sem encaixe (AG-05).
#[must_use]
pub fn clash(
    parts: &[Interval],
    shifts: &[Interval],
    blocks: &[Interval],
    busy: &[Interval],
) -> Option<Clash> {
    let whole = Interval::new(
        parts.iter().map(|p| p.start).min().unwrap_or(0),
        parts.iter().map(|p| p.end).max().unwrap_or(0),
    );
    if blocks.iter().any(|b| b.overlaps(whole)) {
        return Some(Clash::Blocked);
    }
    if parts.iter().any(|p| busy.iter().any(|b| b.overlaps(*p))) {
        return Some(Clash::Overlap);
    }
    let shifts = merge(shifts.to_vec());
    if !shifts.iter().any(|s| s.contains(whole)) {
        return Some(Clash::OffHours);
    }
    None
}

// ---- Recorrência (AG-05) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    /// A cada `interval` semanas.
    Weekly,
    /// A cada `interval` meses, no mesmo dia do mês (ou último dia).
    Monthly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurrence {
    pub frequency: Frequency,
    /// 1 = toda semana/mês, 2 = quinzenal/bimestral...
    pub interval: u8,
    /// Total de ocorrências, contando a primeira.
    pub count: u8,
}

/// Limite de ocorrências por recorrência.
pub const MAX_OCCURRENCES: u8 = 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecurrenceError {
    #[error("informe de 2 a {MAX_OCCURRENCES} repetições")]
    Count,
    #[error("intervalo entre 1 e 12")]
    Interval,
}

impl Recurrence {
    pub fn validate(&self) -> Result<(), RecurrenceError> {
        if !(2..=MAX_OCCURRENCES).contains(&self.count) {
            return Err(RecurrenceError::Count);
        }
        if !(1..=12).contains(&self.interval) {
            return Err(RecurrenceError::Interval);
        }
        Ok(())
    }

    /// Datas das ocorrências, começando em `first`.
    #[must_use]
    pub fn dates(&self, first: Date) -> Vec<Date> {
        let n = usize::from(self.count.min(MAX_OCCURRENCES));
        let step = i64::from(self.interval.max(1));
        match self.frequency {
            Frequency::Weekly => (0..n)
                .filter_map(|i| first.checked_add(Duration::weeks(step * i as i64)))
                .collect(),
            Frequency::Monthly => (0..n)
                .filter_map(|i| add_months(first, step * i as i64))
                .collect(),
        }
    }
}

/// Soma meses mantendo o dia; se o mês não tem o dia (31/02), usa o último.
#[must_use]
pub fn add_months(d: Date, months: i64) -> Option<Date> {
    let total = i64::from(d.year()) * 12 + i64::from(d.month() as u8 - 1) + months;
    let year = i32::try_from(total.div_euclid(12)).ok()?;
    let month = Month::try_from(u8::try_from(total.rem_euclid(12) + 1).ok()?).ok()?;
    let last = time::util::days_in_month(month, year);
    Date::from_calendar_date(year, month, d.day().min(last)).ok()
}

// ---- Lista de espera (AG-12) ----

/// Período do dia preferido na lista de espera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayPeriod {
    Any,
    /// Até 12:00.
    Morning,
    /// 12:00 às 18:00.
    Afternoon,
    /// Depois das 18:00.
    Evening,
}

impl DayPeriod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Morning => "morning",
            Self::Afternoon => "afternoon",
            Self::Evening => "evening",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Any, Self::Morning, Self::Afternoon, Self::Evening]
            .into_iter()
            .find(|p| p.as_str() == s)
    }
    /// O horário (minuto do dia) cai no período?
    #[must_use]
    pub const fn accepts(self, start_min: i64) -> bool {
        match self {
            Self::Any => true,
            Self::Morning => start_min < 12 * 60,
            Self::Afternoon => start_min >= 12 * 60 && start_min < 18 * 60,
            Self::Evening => start_min >= 18 * 60,
        }
    }
}

/// Pedido na lista de espera, como a regra de oferta enxerga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitRequest {
    pub professional: Option<u128>,
    pub from_day: i64,
    pub to_day: i64,
    pub period: DayPeriod,
    pub duration: i64,
}

/// O horário liberado serve para o pedido?
#[must_use]
pub fn waitlist_matches(req: &WaitRequest, professional: u128, day: i64, free: Interval) -> bool {
    req.professional.is_none_or(|p| p == professional)
        && (req.from_day..=req.to_day).contains(&day)
        && req.period.accepts(free.start)
        && free.len() >= req.duration
}

/// Ocupação em pontos-base (minutos ocupados / minutos de expediente).
#[must_use]
pub fn occupancy_bp(shifts: &[Interval], busy: &[Interval]) -> i64 {
    let total: i64 = merge(shifts.to_vec()).iter().map(|i| i.len()).sum();
    if total == 0 {
        return 0;
    }
    let free: i64 = subtract(&merge(shifts.to_vec()), &merge(busy.to_vec()))
        .iter()
        .map(|i| i.len())
        .sum();
    (total - free) * 10_000 / total
}

// ---- Recepção: fila do dia e check-in (AG-14, AG-16) ----

/// Onde o atendimento aparece na tela da recepção.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueState {
    /// Ainda não chegou e o horário não passou da tolerância.
    Next,
    /// Passou do horário + tolerância e não fez check-in.
    Late,
    /// Chegou, esperando a profissional.
    Waiting,
    InService,
    Done,
}

/// Tolerância antes de contar como atraso, em minutos.
pub const LATE_GRACE_MIN: i64 = 10;

#[must_use]
pub const fn queue_state(status: Status, start_min: i64, now_min: i64) -> Option<QueueState> {
    match status {
        Status::Cancelled | Status::NoShow => None,
        Status::Billed => Some(QueueState::Done),
        Status::InService => Some(QueueState::InService),
        Status::Waiting => Some(QueueState::Waiting),
        Status::Unconfirmed | Status::Confirmed => {
            if now_min > start_min + LATE_GRACE_MIN {
                Some(QueueState::Late)
            } else {
                Some(QueueState::Next)
            }
        }
    }
}

/// Check-in só vale para quem ainda não chegou.
#[must_use]
pub const fn can_check_in(status: Status) -> bool {
    matches!(status, Status::Unconfirmed | Status::Confirmed)
}

/// Nome para tela pública: primeiro nome + inicial do último ("Ana S.").
#[must_use]
pub fn public_name(full: &str) -> String {
    let mut parts = full.split_whitespace();
    let first = parts.next().unwrap_or("");
    match parts.last().and_then(|l| l.chars().next()) {
        Some(c) => format!("{first} {}.", c.to_uppercase()),
        None => first.to_owned(),
    }
}

// ---- Recursos físicos (AG-13) ----

/// Maior número de usos simultâneos de um recurso dentro de `want`.
#[must_use]
pub fn peak_use(used: &[Interval], want: Interval) -> i64 {
    let mut ev: Vec<(i64, i64)> = used
        .iter()
        .filter(|u| u.overlaps(want))
        .flat_map(|u| [(u.start.max(want.start), 1), (u.end.min(want.end), -1)])
        .collect();
    // No mesmo minuto, a saída vem antes da entrada: 10h–11h e 11h–12h não se somam.
    ev.sort_unstable();
    let (mut cur, mut peak) = (0, 0);
    for (_, d) in ev {
        cur += d;
        peak = peak.max(cur);
    }
    peak
}

/// O recurso (com `quantity` unidades, ex.: 2 lavatórios) já está todo
/// tomado em algum momento de `want`?
#[must_use]
pub fn resource_full(quantity: i64, used: &[Interval], want: Interval) -> bool {
    peak_use(used, want) >= quantity.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    const fn iv(a: i64, b: i64) -> Interval {
        Interval::new(a, b)
    }

    #[test]
    fn transicoes_de_status() {
        use Status::*;
        assert!(Unconfirmed.can_change_to(Confirmed));
        assert!(Confirmed.can_change_to(NoShow));
        assert!(Cancelled.can_change_to(Confirmed));
        assert!(!Cancelled.can_change_to(InService));
        assert!(!Waiting.can_change_to(Billed), "faturado só pela comanda");
        assert!(!Billed.can_change_to(Cancelled));
        assert!(!Confirmed.can_change_to(Confirmed));
        assert!(!NoShow.occupies());
        assert!(!Billed.editable());
        assert_eq!(Status::parse("in_service"), Some(InService));
    }

    #[test]
    fn pausa_libera_a_profissional() {
        // Coloração 9:00, 90 min, pausa de 35 min começando aos 20.
        assert_eq!(
            busy_parts(540, 90, 20, 35),
            vec![iv(540, 560), iv(595, 630)]
        );
        assert_eq!(busy_parts(540, 60, 0, 0), vec![iv(540, 600)]);
        // Pausa que não cabe é ignorada.
        assert_eq!(busy_parts(540, 60, 40, 30), vec![iv(540, 600)]);
        // Pausa no fim: só a parte ativa ocupa.
        assert_eq!(busy_parts(540, 60, 30, 30), vec![iv(540, 570)]);
    }

    #[test]
    fn disponibilidade_e_horarios_livres() {
        let shifts = [iv(540, 720), iv(780, 1080)];
        let blocks = [iv(600, 630)];
        let busy = [iv(780, 840), iv(900, 960)];
        let free = availability(&shifts, &blocks, &busy);
        assert_eq!(
            free,
            vec![iv(540, 600), iv(630, 720), iv(840, 900), iv(960, 1080)]
        );
        let starts = free_starts(&free, 60, 30, 0);
        assert_eq!(starts, vec![540, 630, 660, 840, 960, 990, 1020]);
        // Antecedência: nada antes das 16:20 (alinhado para 16:30).
        assert_eq!(free_starts(&free, 60, 30, 980), vec![990, 1020]);
        assert!(free_starts(&free, 200, 15, 0).is_empty());
    }

    #[test]
    fn conflitos_e_encaixe() {
        let shifts = [iv(540, 720), iv(780, 1080)];
        let blocks = [iv(1020, 1080)];
        let busy = [iv(600, 660)];
        assert_eq!(clash(&[iv(540, 600)], &shifts, &blocks, &busy), None);
        assert_eq!(
            clash(&[iv(630, 690)], &shifts, &blocks, &busy),
            Some(Clash::Overlap)
        );
        assert_eq!(
            clash(&[iv(700, 760)], &shifts, &blocks, &busy),
            Some(Clash::OffHours)
        );
        assert_eq!(
            clash(&[iv(1000, 1030)], &shifts, &blocks, &busy),
            Some(Clash::Blocked)
        );
        // A pausa de outro serviço deixa encaixar no meio.
        let busy_with_pause = busy_parts(780, 90, 20, 35);
        assert_eq!(clash(&[iv(805, 830)], &shifts, &[], &busy_with_pause), None);
    }

    #[test]
    fn recorrencia_semanal_e_mensal() {
        let r = Recurrence {
            frequency: Frequency::Weekly,
            interval: 2,
            count: 3,
        };
        assert_eq!(
            r.dates(date!(2026 - 12 - 09)),
            vec![
                date!(2026 - 12 - 09),
                date!(2026 - 12 - 23),
                date!(2027 - 01 - 06)
            ]
        );
        let m = Recurrence {
            frequency: Frequency::Monthly,
            interval: 1,
            count: 3,
        };
        assert_eq!(
            m.dates(date!(2027 - 01 - 31)),
            vec![
                date!(2027 - 01 - 31),
                date!(2027 - 02 - 28),
                date!(2027 - 03 - 31)
            ]
        );
        assert!(Recurrence { count: 1, ..r }.validate().is_err());
        assert!(Recurrence { count: 60, ..r }.validate().is_err());
        assert!(Recurrence { interval: 0, ..r }.validate().is_err());
        assert!(r.validate().is_ok());
    }

    #[test]
    fn lista_de_espera_casa_horario() {
        let req = WaitRequest {
            professional: Some(7),
            from_day: 100,
            to_day: 105,
            period: DayPeriod::Afternoon,
            duration: 60,
        };
        assert!(waitlist_matches(&req, 7, 102, iv(840, 900)));
        assert!(
            !waitlist_matches(&req, 8, 102, iv(840, 900)),
            "outra profissional"
        );
        assert!(
            !waitlist_matches(&req, 7, 106, iv(840, 900)),
            "fora do período de datas"
        );
        assert!(!waitlist_matches(&req, 7, 102, iv(600, 660)), "manhã");
        assert!(
            !waitlist_matches(&req, 7, 102, iv(840, 870)),
            "curto demais"
        );
        let any = WaitRequest {
            professional: None,
            period: DayPeriod::Any,
            ..req
        };
        assert!(waitlist_matches(&any, 9, 100, iv(600, 660)));
    }

    #[test]
    fn ocupacao() {
        assert_eq!(occupancy_bp(&[iv(540, 1080)], &[iv(540, 810)]), 5_000);
        assert_eq!(occupancy_bp(&[], &[iv(540, 600)]), 0);
        // Atendimento fora do expediente não passa de 100%.
        assert_eq!(occupancy_bp(&[iv(540, 600)], &[iv(500, 700)]), 10_000);
    }

    #[test]
    fn recurso_com_quantidade() {
        let h = |a: i64, b: i64| Interval::new(a * 60, b * 60);
        let used = [h(9, 10), h(9, 11)];
        // sala única: qualquer sobreposição bloqueia
        assert!(resource_full(1, &used, h(10, 12)));
        assert!(
            !resource_full(1, &used, h(11, 12)),
            "encostar no fim não conflita"
        );
        // dois lavatórios: às 9h30 os dois estão em uso, às 10h30 só um
        assert!(resource_full(2, &used, Interval::new(570, 600)));
        assert!(!resource_full(2, &used, Interval::new(620, 660)));
        assert_eq!(peak_use(&used, h(8, 12)), 2);
        assert_eq!(peak_use(&[], h(8, 12)), 0);
        assert!(!resource_full(0, &[], h(8, 9)), "quantidade mínima é 1");
    }

    #[test]
    fn fila_da_recepcao() {
        use QueueState as Q;
        assert_eq!(queue_state(Status::Confirmed, 600, 605), Some(Q::Next));
        assert_eq!(queue_state(Status::Confirmed, 600, 611), Some(Q::Late));
        assert_eq!(
            queue_state(Status::Unconfirmed, 600, 610),
            Some(Q::Next),
            "10 min de tolerância"
        );
        assert_eq!(queue_state(Status::Waiting, 600, 700), Some(Q::Waiting));
        assert_eq!(queue_state(Status::InService, 600, 700), Some(Q::InService));
        assert_eq!(queue_state(Status::Billed, 600, 700), Some(Q::Done));
        assert_eq!(queue_state(Status::Cancelled, 600, 500), None);
        assert!(can_check_in(Status::Confirmed) && can_check_in(Status::Unconfirmed));
        assert!(!can_check_in(Status::Waiting) && !can_check_in(Status::Cancelled));
        assert_eq!(public_name("Ana Clara de souza"), "Ana S.");
        assert_eq!(public_name("  Bia "), "Bia");
        assert_eq!(public_name(""), "");
    }
}
