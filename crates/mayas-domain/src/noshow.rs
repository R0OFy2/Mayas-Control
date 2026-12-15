//! Previsão de falta por cliente e exigência de sinal (AG-15).
//!
//! A conta é simples e explicável: taxa de faltas da cliente suavizada pela
//! taxa do salão (quem tem pouco histórico fica perto da média) e ajustada por
//! sinais do horário (marcado com muita antecedência, primeira vez online,
//! muito tempo sem vir). O resultado vem com os motivos, para a recepção saber
//! por que o sistema está pedindo sinal.

use serde::{Deserialize, Serialize};

/// Regras do salão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Liga a previsão na agenda e a exigência de sinal.
    pub enabled: bool,
    /// A partir de qual risco (em centésimos de %) o sinal é exigido.
    pub threshold_bp: i32,
    /// Sinal exigido (em centésimos de % do total).
    pub deposit_bp: i32,
    /// Atendimentos mínimos no histórico para exigir (evita punir quem é novo).
    pub min_visits: i32,
    /// Ao marcar pela recepção, já envia a cobrança do sinal pelo WhatsApp.
    pub auto_request: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_bp: 3_000,
            deposit_bp: 3_000,
            min_visits: 2,
            auto_request: false,
        }
    }
}

/// Valida as regras; erro = (campo, mensagem).
pub fn validate(s: &Settings) -> Result<(), (&'static str, &'static str)> {
    if !(1_000..=9_000).contains(&s.threshold_bp) || s.threshold_bp % 500 != 0 {
        return Err(("threshold_bp", "Limite de 10% a 90%, de 5 em 5."));
    }
    if !(500..=10_000).contains(&s.deposit_bp) || s.deposit_bp % 500 != 0 {
        return Err(("deposit_bp", "Sinal de 5% a 100%, de 5 em 5."));
    }
    if !(0..=20).contains(&s.min_visits) {
        return Err(("min_visits", "Histórico mínimo de 0 a 20 atendimentos."));
    }
    Ok(())
}

/// Histórico da cliente nos últimos 2 anos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct History {
    /// Atendimentos concluídos (faturados).
    pub attended: i64,
    /// Faltas.
    pub no_show: i64,
    /// Cancelamentos com menos de 24 h.
    pub late_cancel: i64,
    /// Dias desde o último atendimento concluído.
    pub days_since_last: Option<i64>,
}

impl History {
    /// Agendamentos que contam para a taxa.
    #[must_use]
    pub fn total(&self) -> i64 {
        self.attended + self.no_show + self.late_cancel
    }
}

/// O horário que está sendo marcado (ou já marcado).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Slot {
    /// Horas entre a marcação e o início.
    pub lead_hours: i64,
    /// Veio pela página do salão.
    pub online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Risk {
    /// Probabilidade estimada de falta, em centésimos de %.
    pub bp: i32,
    pub band: Band,
    /// Frases curtas que explicam o número.
    pub reasons: Vec<String>,
}

/// Peso da média do salão (equivale a N agendamentos "médios").
const PRIOR_WEIGHT: i64 = 4;
/// Taxa usada quando o salão ainda não tem histórico.
pub const DEFAULT_BASE_BP: i32 = 800;

/// Taxa de faltas do salão, limitada a 2%–30%.
#[must_use]
pub fn base_bp(no_show: i64, total: i64) -> i32 {
    if total < 30 {
        return DEFAULT_BASE_BP;
    }
    let bp = no_show * 10_000 / total;
    i32::try_from(bp.clamp(200, 3_000)).unwrap_or(DEFAULT_BASE_BP)
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// Estima o risco de falta.
#[must_use]
pub fn risk(h: &History, base_bp: i32, slot: &Slot) -> Risk {
    let mut reasons = Vec::new();
    // Falta pesa 1; cancelamento em cima da hora pesa meio.
    let bad_x2 = h.no_show * 2 + h.late_cancel;
    let total = h.total();
    // p = (faltas + média × peso) / (total + peso), em bp.
    let mut bp =
        (bad_x2 * 5_000 + i64::from(base_bp) * PRIOR_WEIGHT) / (total + PRIOR_WEIGHT).max(1);
    if h.no_show > 0 {
        reasons.push(format!(
            "{} em {}",
            plural(h.no_show, "falta", "faltas"),
            plural(total, "agendamento", "agendamentos")
        ));
    }
    if h.late_cancel > 0 {
        reasons.push(format!(
            "{} com menos de 24 h",
            plural(h.late_cancel, "cancelamento", "cancelamentos")
        ));
    }
    if total == 0 {
        reasons.push("Primeira vez: usa a média do salão".to_owned());
    } else if h.no_show == 0 && h.late_cancel == 0 && h.attended >= 3 {
        reasons.push(format!("Veio nas últimas {} vezes", h.attended));
    }
    // Ajustes do horário (multiplicadores em %).
    let mut mult = 100;
    if slot.lead_hours > 24 * 14 {
        mult += 25;
        reasons.push("Marcado com mais de 2 semanas de antecedência".to_owned());
    }
    if slot.online && total == 0 {
        mult += 30;
        reasons.push("Primeira reserva, feita online".to_owned());
    }
    if h.days_since_last.is_some_and(|d| d > 180) {
        mult += 15;
        reasons.push("Mais de 6 meses sem vir".to_owned());
    }
    bp = bp * mult / 100;
    let bp = i32::try_from(bp.clamp(100, 9_500)).unwrap_or(9_500);
    let band = if bp >= 3_000 {
        Band::High
    } else if bp >= 1_500 {
        Band::Medium
    } else {
        Band::Low
    };
    Risk { bp, band, reasons }
}

/// O sinal é obrigatório para esta cliente neste horário?
#[must_use]
pub fn requires_deposit(s: &Settings, h: &History, r: &Risk) -> bool {
    s.enabled && h.total() >= i64::from(s.min_visits) && r.bp >= s.threshold_bp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(attended: i64, no_show: i64, late: i64) -> History {
        History {
            attended,
            no_show,
            late_cancel: late,
            days_since_last: Some(30),
        }
    }

    #[test]
    fn sem_historico_fica_na_media() {
        let r = risk(&History::default(), 800, &Slot::default());
        assert_eq!(r.bp, 800);
        assert_eq!(r.band, Band::Low);
        assert!(r.reasons[0].contains("média"));
    }

    #[test]
    fn faltas_sobem_o_risco_e_explicam() {
        let r = risk(&h(2, 2, 0), 800, &Slot::default());
        // (2×10000 + 800×4) / (4+4) = 2900
        assert_eq!(r.bp, 2_900);
        assert_eq!(r.band, Band::Medium);
        assert_eq!(r.reasons[0], "2 faltas em 4 agendamentos");
        let r = risk(&h(1, 3, 1), 800, &Slot::default());
        assert_eq!(r.band, Band::High);
        assert!(
            r.reasons
                .iter()
                .any(|x| x == "1 cancelamento com menos de 24 h")
        );
    }

    #[test]
    fn cliente_assidua_fica_abaixo_da_media() {
        let r = risk(&h(10, 0, 0), 800, &Slot::default());
        assert!(r.bp < 800, "{}", r.bp);
        assert_eq!(r.reasons[0], "Veio nas últimas 10 vezes");
    }

    #[test]
    fn ajustes_do_horario() {
        let base = risk(&h(2, 1, 0), 800, &Slot::default()).bp;
        let far = risk(
            &h(2, 1, 0),
            800,
            &Slot {
                lead_hours: 24 * 20,
                online: false,
            },
        );
        assert_eq!(far.bp, base * 125 / 100);
        let online_new = risk(
            &History::default(),
            800,
            &Slot {
                lead_hours: 2,
                online: true,
            },
        );
        assert_eq!(online_new.bp, 1_040);
        let mut old = h(3, 0, 0);
        old.days_since_last = Some(400);
        assert!(
            risk(&old, 800, &Slot::default())
                .reasons
                .iter()
                .any(|x| x.contains("6 meses"))
        );
    }

    #[test]
    fn limites_e_exigencia() {
        assert_eq!(base_bp(1, 10), DEFAULT_BASE_BP);
        assert_eq!(base_bp(0, 100), 200);
        assert_eq!(base_bp(50, 100), 3_000);
        assert_eq!(base_bp(10, 100), 1_000);
        let s = Settings {
            enabled: true,
            ..Settings::default()
        };
        let bad = h(1, 3, 0);
        let r = risk(&bad, 800, &Slot::default());
        assert!(requires_deposit(&s, &bad, &r));
        // Desligado ou histórico curto: não exige.
        assert!(!requires_deposit(&Settings::default(), &bad, &r));
        let short = h(0, 1, 0);
        let r2 = risk(&short, 800, &Slot::default());
        assert!(!requires_deposit(&s, &short, &r2));
        assert!(validate(&s).is_ok());
        assert_eq!(
            validate(&Settings {
                threshold_bp: 3_300,
                ..s
            })
            .unwrap_err()
            .0,
            "threshold_bp"
        );
    }
}
