//! Assistente de agendamento no WhatsApp (MK-12): entende o pedido da
//! cliente (preços, marcar, remarcar, cancelar, ver horários, falar com
//! alguém) e guarda o passo da conversa. Quem decide horários, preços e
//! regras é a agenda real; aqui só há texto e estado.
//!
//! `understand` é a leitura simulada (palavras-chave em português). Um
//! provedor de IA real devolve o mesmo `Understanding`.

use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month, Weekday};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Nome que o assistente usa ao se apresentar.
    pub name: String,
    pub can_book: bool,
    pub can_reschedule: bool,
    pub can_cancel: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            name: "Assistente".into(),
            can_book: true,
            can_reschedule: true,
            can_cancel: true,
        }
    }
}

impl Settings {
    /// # Errors
    /// Nome vazio ou longo.
    pub fn validate(&self) -> Result<(), (&'static str, &'static str)> {
        let n = self.name.trim().chars().count();
        if n == 0 || n > 30 {
            return Err(("name", "Dê um nome de até 30 letras ao assistente."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Prices,
    Book,
    Reschedule,
    Cancel,
    Mine,
    Human,
    Yes,
    No,
    Choice(u8),
    Greeting,
    Thanks,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Morning,
    Afternoon,
    Evening,
}

impl Period {
    #[must_use]
    pub const fn contains(self, start_min: i64) -> bool {
        match self {
            Self::Morning => start_min < 12 * 60,
            Self::Afternoon => start_min >= 12 * 60 && start_min < 18 * 60,
            Self::Evening => start_min >= 18 * 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Understanding {
    pub kind: Kind,
    pub services: Vec<Uuid>,
    pub professional: Option<Uuid>,
    pub date: Option<Date>,
    pub period: Option<Period>,
    pub time_min: Option<i64>,
}

/// Minúsculas, sem acento e com espaços simples.
#[must_use]
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() || c == ':' || c == '/' => c,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has(t: &str, words: &[&str]) -> bool {
    let padded = format!(" {t} ");
    words.iter().any(|w| padded.contains(&format!(" {w} ")))
}

const STOP: &[&str] = &[
    "com", "para", "pra", "dos", "das", "de", "da", "do", "e", "o", "a", "os", "as", "em", "um",
    "uma",
];

/// Serviços citados: os de maior número de palavras em comum (empate = todos).
#[must_use]
pub fn match_named(t: &str, items: &[(Uuid, String)]) -> Vec<Uuid> {
    let words: Vec<&str> = t.split(' ').collect();
    let mut best = 0;
    let mut out = Vec::new();
    for (id, name) in items {
        let n = norm(name);
        let score = n
            .split(' ')
            .filter(|w| w.len() >= 3 && !STOP.contains(w))
            .filter(|w| {
                words
                    .iter()
                    .any(|x| x == w || (w.len() >= 5 && x.starts_with(&w[..w.len() - 1])))
            })
            .count();
        if score == 0 {
            continue;
        }
        if score > best {
            best = score;
            out.clear();
        }
        if score == best {
            out.push(*id);
        }
    }
    out
}

fn weekday(w: &str) -> Option<Weekday> {
    Some(match w {
        "domingo" | "dom" => Weekday::Sunday,
        "segunda" | "seg" => Weekday::Monday,
        "terca" | "ter" => Weekday::Tuesday,
        "quarta" | "qua" => Weekday::Wednesday,
        "quinta" | "qui" => Weekday::Thursday,
        "sexta" | "sex" => Weekday::Friday,
        "sabado" | "sab" => Weekday::Saturday,
        _ => return None,
    })
}

fn parse_date(t: &str, today: Date) -> Option<Date> {
    if t.contains("depois de amanha") {
        return Some(today + Duration::days(2));
    }
    if has(t, &["amanha"]) {
        return Some(today + Duration::days(1));
    }
    if has(t, &["hoje"]) {
        return Some(today);
    }
    for w in t.split(' ') {
        let w = w.split('-').next().unwrap_or(w);
        if let Some(wd) = weekday(w) {
            let mut d = today + Duration::days(1);
            while d.weekday() != wd {
                d += Duration::days(1);
            }
            return Some(d);
        }
        // dd/mm
        if let Some((a, b)) = w.split_once('/') {
            let (Ok(day), Ok(m)) = (
                a.parse::<u8>(),
                b.split('/').next().unwrap_or("").parse::<u8>(),
            ) else {
                continue;
            };
            let Ok(month) = Month::try_from(m) else {
                continue;
            };
            let mut y = today.year();
            let Ok(mut d) = Date::from_calendar_date(y, month, day) else {
                continue;
            };
            if d < today {
                y += 1;
                d = Date::from_calendar_date(y, month, day).ok()?;
            }
            return Some(d);
        }
    }
    // "dia 15"
    let ws: Vec<&str> = t.split(' ').collect();
    for p in ws.windows(2) {
        if p[0] == "dia"
            && let Ok(day) = p[1].parse::<u8>()
        {
            let mut d = Date::from_calendar_date(today.year(), today.month(), day).ok();
            if d.is_none_or(|x| x < today) {
                let next = today.month().next();
                let y = if next == Month::January {
                    today.year() + 1
                } else {
                    today.year()
                };
                d = Date::from_calendar_date(y, next, day).ok();
            }
            return d;
        }
    }
    None
}

fn parse_time(t: &str) -> Option<i64> {
    let ws: Vec<&str> = t.split(' ').collect();
    for (i, w) in ws.iter().enumerate() {
        // 15h, 15h30, 15:30
        let (h, m) = if let Some((h, m)) = w.split_once('h') {
            (h, if m.is_empty() { "0" } else { m })
        } else if let Some((h, m)) = w.split_once(':') {
            (*w, m).0.split_once(':').map_or((h, m), |x| x)
        } else if i > 0 && (ws[i - 1] == "as" || ws[i - 1] == "a") {
            (*w, "0")
        } else {
            continue;
        };
        let (Ok(h), Ok(m)) = (h.parse::<i64>(), m.parse::<i64>()) else {
            continue;
        };
        if (0..24).contains(&h) && (0..60).contains(&m) {
            // "às 3" à tarde/noite costuma ser 15h; só ajusta horários de 1 a 7.
            let h = if (1..=7).contains(&h) && !t.contains("manha") {
                h + 12
            } else {
                h
            };
            return Some(h * 60 + m);
        }
    }
    None
}

/// Leitura simulada do pedido.
#[must_use]
pub fn understand(
    text: &str,
    today: Date,
    services: &[(Uuid, String)],
    pros: &[(Uuid, String)],
) -> Understanding {
    let t = norm(text);
    let svc = match_named(&t, services);
    let pro = match_named(&t, pros);
    let date = parse_date(&t, today);
    let time_min = parse_time(&t);
    let period = if has(&t, &["manha"]) {
        Some(Period::Morning)
    } else if has(&t, &["tarde"]) && !t.starts_with("boa tarde") {
        Some(Period::Afternoon)
    } else if has(&t, &["noite"]) && !t.starts_with("boa noite") {
        Some(Period::Evening)
    } else {
        None
    };
    let only_digit = t.trim_start_matches("opcao ").trim_start_matches("numero ");
    let kind = if has(
        &t,
        &[
            "atendente",
            "humano",
            "humana",
            "pessoa",
            "gerente",
            "recepcao",
        ],
    ) || t.contains("falar com")
    {
        Kind::Human
    } else if has(
        &t,
        &[
            "cancelar",
            "cancela",
            "desmarcar",
            "desmarca",
            "cancelamento",
        ],
    ) {
        Kind::Cancel
    } else if has(
        &t,
        &[
            "remarcar",
            "remarca",
            "reagendar",
            "adiar",
            "mudar",
            "trocar",
            "transferir",
        ],
    ) {
        Kind::Reschedule
    } else if t.contains("meu horario")
        || t.contains("meus horarios")
        || t.contains("tenho horario")
        || t.contains("minha reserva")
        || t.contains("que horas e meu")
    {
        Kind::Mine
    } else if has(
        &t,
        &[
            "preco", "precos", "valor", "valores", "custa", "tabela", "quanto",
        ],
    ) {
        Kind::Prices
    } else if has(
        &t,
        &[
            "marcar",
            "agendar",
            "agenda",
            "horario",
            "horarios",
            "vaga",
            "vagas",
            "reservar",
            "disponivel",
        ],
    ) || (!svc.is_empty() && (date.is_some() || time_min.is_some() || period.is_some()))
    {
        Kind::Book
    } else if only_digit.len() == 1
        && only_digit.chars().all(|c| c.is_ascii_digit())
        && only_digit != "0"
    {
        Kind::Choice(only_digit.parse().unwrap_or(1))
    } else if has(
        &t,
        &[
            "sim",
            "confirmo",
            "confirma",
            "confirmar",
            "pode",
            "isso",
            "ok",
            "fechado",
            "certo",
            "quero",
        ],
    ) && !has(&t, &["nao"])
    {
        Kind::Yes
    } else if has(&t, &["nao", "nenhum", "nenhuma", "outro", "outra"]) {
        Kind::No
    } else if !svc.is_empty() {
        Kind::Prices
    } else if has(&t, &["obrigada", "obrigado", "valeu", "brigada"]) {
        Kind::Thanks
    } else if has(
        &t,
        &[
            "oi",
            "ola",
            "bom dia",
            "boa tarde",
            "boa noite",
            "eai",
            "opa",
        ],
    ) || t.starts_with("bom dia")
        || t.starts_with("boa ")
    {
        Kind::Greeting
    } else if date.is_some() || time_min.is_some() || period.is_some() {
        // Só o quando ("sexta às 15h") vale como pedido de horário.
        Kind::Book
    } else {
        Kind::Unknown
    };
    Understanding {
        kind,
        services: svc,
        professional: pro.first().copied().filter(|_| pro.len() == 1),
        date,
        period,
        time_min,
    }
}

/// Horário oferecido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub date: Date,
    pub start_min: i64,
    pub professional_id: Uuid,
    pub professional_name: String,
}

/// Passo da conversa (guardado em `assistant_sessions.state`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    #[default]
    Idle,
    /// Esperando a cliente dizer qual serviço.
    PickService {
        options: Vec<Uuid>,
        replace: Option<Uuid>,
    },
    /// Esperando o dia/período (serviço já escolhido).
    AskWhen {
        services: Vec<Uuid>,
        professional: Option<Uuid>,
        replace: Option<Uuid>,
    },
    PickSlot {
        services: Vec<Uuid>,
        options: Vec<Slot>,
        replace: Option<Uuid>,
    },
    Confirm {
        services: Vec<Uuid>,
        slot: Slot,
        replace: Option<Uuid>,
    },
    /// Qual horário cancelar/remarcar.
    PickAppointment {
        action: String,
        options: Vec<Uuid>,
    },
    ConfirmCancel {
        appointment: Uuid,
    },
}

const WD: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];

#[must_use]
pub fn when(d: Date, start_min: i64, today: Date) -> String {
    let day = if d == today {
        "hoje".to_owned()
    } else if d == today + Duration::days(1) {
        "amanhã".to_owned()
    } else {
        format!(
            "{} {:02}/{:02}",
            WD[d.weekday().number_days_from_monday() as usize],
            d.day(),
            u8::from(d.month())
        )
    };
    format!("{day} às {:02}:{:02}", start_min / 60, start_min % 60)
}

/// Escolhe até `n` horários, espalhados: um por profissional por hora.
#[must_use]
pub fn pick_slots(
    all: &[Slot],
    period: Option<Period>,
    time_min: Option<i64>,
    n: usize,
) -> Vec<Slot> {
    let mut v: Vec<&Slot> = all
        .iter()
        .filter(|s| period.is_none_or(|p| p.contains(s.start_min)))
        .collect();
    if let Some(t) = time_min {
        let exact: Vec<&Slot> = v.iter().copied().filter(|s| s.start_min == t).collect();
        if !exact.is_empty() {
            return exact.into_iter().take(n).cloned().collect();
        }
        v.sort_by_key(|s| (s.date, (s.start_min - t).abs()));
        v.retain(|s| (s.start_min - t).abs() <= 120);
    } else {
        v.sort_by_key(|s| (s.date, s.start_min));
    }
    let mut out: Vec<Slot> = Vec::new();
    for s in v {
        if out
            .iter()
            .any(|o| o.date == s.date && o.start_min / 60 == s.start_min / 60)
        {
            continue;
        }
        out.push(s.clone());
        if out.len() == n {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    type Named = Vec<(Uuid, String)>;

    fn ids() -> (Named, Named) {
        (
            vec![
                (Uuid::from_u128(1), "Corte feminino".into()),
                (Uuid::from_u128(2), "Corte masculino".into()),
                (Uuid::from_u128(3), "Escova".into()),
                (Uuid::from_u128(4), "Coloração".into()),
            ],
            vec![
                (Uuid::from_u128(10), "Ana Ribeiro".into()),
                (Uuid::from_u128(11), "Bia Costa".into()),
            ],
        )
    }

    #[test]
    fn entende_pedidos() {
        let (s, p) = ids();
        let today = date!(2026 - 12 - 10); // quinta
        let u = understand(
            "Oi! Quero marcar uma escova sexta à tarde com a Bia",
            today,
            &s,
            &p,
        );
        assert_eq!(u.kind, Kind::Book);
        assert_eq!(u.services, vec![Uuid::from_u128(3)]);
        assert_eq!(u.professional, Some(Uuid::from_u128(11)));
        assert_eq!(u.date, Some(date!(2026 - 12 - 11)));
        assert_eq!(u.period, Some(Period::Afternoon));
        let u = understand("quanto custa a coloracao?", today, &s, &p);
        assert_eq!(u.kind, Kind::Prices);
        assert_eq!(u.services, vec![Uuid::from_u128(4)]);
        // "corte" é ambíguo: os dois.
        assert_eq!(
            understand("tem horario pra corte amanha 15h", today, &s, &p)
                .services
                .len(),
            2
        );
        let u = understand("tem horario pra corte amanha 15h", today, &s, &p);
        assert_eq!(u.date, Some(date!(2026 - 12 - 11)));
        assert_eq!(u.time_min, Some(900));
        assert_eq!(understand("às 3", today, &s, &p).time_min, Some(900));
        assert_eq!(
            understand("dia 20/12 as 9:30 de manha", today, &s, &p).time_min,
            Some(570)
        );
        assert_eq!(
            understand("dia 20/12", today, &s, &p).date,
            Some(date!(2026 - 12 - 20))
        );
        assert_eq!(
            understand("dia 5", today, &s, &p).date,
            Some(date!(2027 - 01 - 05))
        );
        assert_eq!(understand("2", today, &s, &p).kind, Kind::Choice(2));
        assert_eq!(
            understand("Sim, pode marcar", today, &s, &p).kind,
            Kind::Book
        );
        assert_eq!(understand("sim pode", today, &s, &p).kind, Kind::Yes);
        assert_eq!(understand("não", today, &s, &p).kind, Kind::No);
        assert_eq!(
            understand("preciso cancelar meu horário", today, &s, &p).kind,
            Kind::Cancel
        );
        assert_eq!(
            understand("dá pra remarcar?", today, &s, &p).kind,
            Kind::Reschedule
        );
        assert_eq!(
            understand("quero falar com uma pessoa", today, &s, &p).kind,
            Kind::Human
        );
        assert_eq!(understand("Boa tarde!", today, &s, &p).kind, Kind::Greeting);
        assert_eq!(understand("Boa tarde!", today, &s, &p).period, None);
        assert_eq!(understand("obrigada", today, &s, &p).kind, Kind::Thanks);
        assert_eq!(understand("asdf qwer", today, &s, &p).kind, Kind::Unknown);
    }

    #[test]
    fn escolhe_horarios_e_textos() {
        let pro = Uuid::from_u128(10);
        let mk = |d, m| Slot {
            date: d,
            start_min: m,
            professional_id: pro,
            professional_name: "Ana".into(),
        };
        let d = date!(2026 - 12 - 11);
        let all = vec![
            mk(d, 540),
            mk(d, 570),
            mk(d, 600),
            mk(d, 840),
            mk(d, 870),
            mk(d, 960),
            mk(d, 1140),
        ];
        let p = pick_slots(&all, Some(Period::Afternoon), None, 5);
        assert_eq!(
            p.iter().map(|s| s.start_min).collect::<Vec<_>>(),
            vec![840, 960]
        );
        assert_eq!(pick_slots(&all, None, Some(870), 3).len(), 1);
        let near = pick_slots(&all, None, Some(900), 3);
        assert_eq!(near[0].start_min, 870);
        assert_eq!(pick_slots(&all, None, None, 3).len(), 3);
        assert_eq!(when(d, 900, date!(2026 - 12 - 10)), "amanhã às 15:00");
        assert_eq!(
            when(date!(2026 - 12 - 14), 570, date!(2026 - 12 - 10)),
            "seg 14/12 às 09:30"
        );
        let s = Step::PickSlot {
            services: vec![],
            options: all[..1].to_vec(),
            replace: None,
        };
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["step"], "pick_slot");
        assert_eq!(serde_json::from_value::<Step>(j).unwrap(), s);
        assert!(
            Settings {
                name: String::new(),
                ..Settings::default()
            }
            .validate()
            .is_err()
        );
    }
}
