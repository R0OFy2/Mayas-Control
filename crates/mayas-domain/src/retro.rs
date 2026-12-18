//! Retrospectiva anual do salão (RL-08): os números do ano viram uma
//! sequência de cartões para ver, compartilhar com a equipe ou postar.

use serde::{Deserialize, Serialize};
use time::{Date, Month, Weekday};

use crate::catalog::brl;

/// Números de um ano (ou do ano até hoje).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Year {
    pub year: i32,
    /// Ano em andamento: números até esta data.
    pub until: Option<Date>,
    pub revenue_cents: i64,
    pub orders: i64,
    pub appointments: i64,
    pub cancelled: i64,
    pub no_shows: i64,
    pub online_appointments: i64,
    pub minutes_served: i64,
    pub clients: i64,
    pub new_clients: i64,
    /// Clientes com 2 comandas ou mais no ano.
    pub returning_clients: i64,
    /// Faturamento por mês (jan = 0).
    pub by_month: Vec<i64>,
    /// Comandas por dia da semana (segunda = 0).
    pub by_weekday: Vec<i64>,
    pub top_services: Vec<Ranked>,
    pub top_professionals: Vec<Ranked>,
    pub top_products: Vec<Ranked>,
    pub best_day: Option<(Date, i64)>,
    pub reviews: i64,
    /// Média das notas × 10 (ex.: 94 = 9,4).
    pub avg_score_x10: Option<i64>,
    pub promoters: i64,
    pub detractors: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ranked {
    pub name: String,
    pub count: i64,
    pub cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub key: &'static str,
    pub title: String,
    pub value: String,
    pub caption: String,
    /// Lista curta (ranking), quando o cartão tem.
    pub items: Vec<String>,
}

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
const WEEKDAYS: [&str; 7] = [
    "segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo",
];

fn n(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

/// Variação em % arredondada (None sem base).
#[must_use]
pub fn growth_pct(now: i64, before: i64) -> Option<i64> {
    if before <= 0 {
        return None;
    }
    let d = (now - before) * 1000 / before;
    Some((d + if d >= 0 { 5 } else { -5 }) / 10)
}

fn pct(part: i64, total: i64) -> i64 {
    if total <= 0 {
        0
    } else {
        (part * 100 + total / 2) / total
    }
}

fn argmax(v: &[i64]) -> Option<usize> {
    v.iter()
        .enumerate()
        .filter(|(_, x)| **x > 0)
        .max_by_key(|(i, x)| (**x, std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
}

#[must_use]
pub fn weekday_index(w: Weekday) -> usize {
    usize::from(w.number_days_from_monday())
}

/// NPS de −100 a 100.
#[must_use]
pub fn nps(y: &Year) -> Option<i64> {
    (y.reviews > 0).then(|| (y.promoters - y.detractors) * 100 / y.reviews)
}

/// Cartões do ano. `money = false` esconde valores em reais (para postar).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn cards(y: &Year, prev: Option<&Year>, salon: &str, money: bool) -> Vec<Card> {
    let mut out = Vec::new();
    let label = if y.until.is_some() {
        format!("{} até agora", y.year)
    } else {
        y.year.to_string()
    };
    out.push(Card {
        key: "intro",
        title: format!("O {label} do {salon}"),
        // Comanda sem agenda (cliente que chegou sem marcar) também é atendimento.
        value: n(y.appointments.max(y.orders)),
        caption: format!(
            "atendimentos para {} {}",
            n(y.clients),
            if y.clients == 1 {
                "cliente"
            } else {
                "clientes"
            }
        ),
        items: vec![],
    });
    if money && y.revenue_cents > 0 {
        let cap = match prev.and_then(|p| growth_pct(y.revenue_cents, p.revenue_cents)) {
            Some(g) if g > 0 => format!("faturados, {g}% a mais que em {}", y.year - 1),
            Some(g) if g < 0 => format!("faturados, {}% a menos que em {}", -g, y.year - 1),
            Some(_) => format!("faturados, o mesmo que em {}", y.year - 1),
            None => "faturados no ano".into(),
        };
        out.push(Card {
            key: "revenue",
            title: "Faturamento".into(),
            value: brl(y.revenue_cents),
            caption: cap,
            items: vec![],
        });
    }
    if y.minutes_served >= 60 {
        out.push(Card {
            key: "hours",
            title: "Tempo de cuidado".into(),
            value: n(y.minutes_served / 60),
            caption: "horas de atendimento na agenda".into(),
            items: vec![],
        });
    }
    if y.clients > 0 {
        out.push(Card {
            key: "clients",
            title: "Clientes".into(),
            value: n(y.new_clients),
            caption: format!(
                "{} novas · {} voltaram mais de uma vez ({}%)",
                if y.new_clients == 1 {
                    "cliente"
                } else {
                    "clientes"
                },
                n(y.returning_clients),
                pct(y.returning_clients, y.clients)
            ),
            items: vec![],
        });
    }
    if let Some(m) = argmax(&y.by_month) {
        out.push(Card {
            key: "month",
            title: "Mês mais forte".into(),
            value: capitalize(MONTHS[m]),
            caption: if money {
                format!("{} faturados", brl(y.by_month[m]))
            } else {
                "o mês de maior movimento".into()
            },
            items: vec![],
        });
    }
    if let Some(w) = argmax(&y.by_weekday) {
        out.push(Card {
            key: "weekday",
            title: "Dia mais cheio".into(),
            value: capitalize(WEEKDAYS[w]),
            caption: format!(
                "{}% das comandas do ano",
                pct(y.by_weekday[w], y.by_weekday.iter().sum())
            ),
            items: vec![],
        });
    }
    if let Some(s) = y.top_services.first() {
        out.push(Card {
            key: "service",
            title: "Serviço do ano".into(),
            value: s.name.clone(),
            caption: format!(
                "feito {} {}",
                n(s.count),
                if s.count == 1 { "vez" } else { "vezes" }
            ),
            items: y
                .top_services
                .iter()
                .skip(1)
                .take(4)
                .map(|r| format!("{} · {}", r.name, n(r.count)))
                .collect(),
        });
    }
    if let Some(p) = y.top_professionals.first() {
        out.push(Card {
            key: "professional",
            title: "Destaque da equipe".into(),
            value: p.name.clone(),
            caption: format!("{} serviços no ano", n(p.count)),
            items: y
                .top_professionals
                .iter()
                .skip(1)
                .take(4)
                .map(|r| format!("{} · {} serviços", r.name, n(r.count)))
                .collect(),
        });
    }
    if let Some(p) = y.top_products.first() {
        out.push(Card {
            key: "product",
            title: "Produto mais vendido".into(),
            value: p.name.clone(),
            caption: format!(
                "{} {}",
                n(p.count),
                if p.count == 1 { "unidade" } else { "unidades" }
            ),
            items: vec![],
        });
    }
    if let Some((d, cents)) = y.best_day {
        out.push(Card {
            key: "best_day",
            title: "Melhor dia".into(),
            value: format!(
                "{} de {}",
                d.day(),
                MONTHS[usize::from(u8::from(d.month())) - 1]
            ),
            caption: if money {
                format!("{} em um dia só", brl(cents))
            } else {
                "o dia de maior movimento".into()
            },
            items: vec![],
        });
    }
    if let Some(avg) = y.avg_score_x10 {
        let score = format!("{},{}", avg / 10, avg % 10);
        out.push(Card {
            key: "reviews",
            title: "Nota das clientes".into(),
            value: score,
            caption: format!(
                "média de {} {}{}",
                n(y.reviews),
                if y.reviews == 1 {
                    "avaliação"
                } else {
                    "avaliações"
                },
                nps(y).map(|v| format!(" · NPS {v}")).unwrap_or_default()
            ),
            items: vec![],
        });
    }
    if y.online_appointments > 0 {
        out.push(Card {
            key: "online",
            title: "Agenda online".into(),
            value: format!("{}%", pct(y.online_appointments, y.appointments)),
            caption: format!(
                "dos horários foram marcados pela própria cliente ({})",
                n(y.online_appointments)
            ),
            items: vec![],
        });
    }
    let ticket = if y.orders > 0 {
        y.revenue_cents / y.orders
    } else {
        0
    };
    out.push(Card {
        key: "thanks",
        title: if y.until.is_some() {
            "E o ano continua".into()
        } else {
            format!("Obrigado, {}!", y.year)
        },
        value: n(y.orders),
        caption: if money && ticket > 0 {
            format!("comandas fechadas, ticket médio de {}", brl(ticket))
        } else {
            "comandas fechadas".into()
        },
        items: vec![],
    });
    out
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

/// Intervalo do ano até `today` (ano corrente) ou inteiro.
#[must_use]
pub fn range(year: i32, today: Date) -> Option<(Date, Date, bool)> {
    let start = Date::from_calendar_date(year, Month::January, 1).ok()?;
    let end = Date::from_calendar_date(year, Month::December, 31).ok()?;
    if start > today {
        return None;
    }
    Some(if end >= today {
        (start, today, true)
    } else {
        (start, end, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn year() -> Year {
        let mut by_month = vec![0; 12];
        by_month[11] = 5_000_000;
        by_month[2] = 3_000_000;
        Year {
            year: 2025,
            revenue_cents: 12_345_600,
            orders: 1000,
            appointments: 1200,
            online_appointments: 300,
            minutes_served: 90_000,
            clients: 400,
            new_clients: 150,
            returning_clients: 220,
            by_month,
            by_weekday: vec![10, 20, 30, 40, 80, 70, 0],
            top_services: vec![
                Ranked {
                    name: "Corte".into(),
                    count: 600,
                    cents: 0,
                },
                Ranked {
                    name: "Escova".into(),
                    count: 300,
                    cents: 0,
                },
            ],
            top_professionals: vec![Ranked {
                name: "Ana".into(),
                count: 700,
                cents: 0,
            }],
            best_day: Some((
                Date::from_calendar_date(2025, Month::December, 23).unwrap(),
                98_000,
            )),
            reviews: 50,
            avg_score_x10: Some(94),
            promoters: 40,
            detractors: 2,
            ..Year::default()
        }
    }

    #[test]
    fn cartoes_do_ano() {
        let prev = Year {
            revenue_cents: 10_000_000,
            ..Year::default()
        };
        let c = cards(&year(), Some(&prev), "Studio Ipê", true);
        let get = |k: &str| c.iter().find(|x| x.key == k).unwrap().clone();
        assert_eq!(get("intro").title, "O 2025 do Studio Ipê");
        assert_eq!(get("intro").value, "1.200");
        assert_eq!(get("revenue").caption, "faturados, 23% a mais que em 2024");
        assert_eq!(get("hours").value, "1.500");
        assert_eq!(
            get("clients").caption,
            "clientes novas · 220 voltaram mais de uma vez (55%)"
        );
        assert_eq!(get("month").value, "Dezembro");
        assert_eq!(get("weekday").value, "Sexta");
        assert_eq!(get("weekday").caption, "32% das comandas do ano");
        assert_eq!(get("service").items, vec!["Escova · 300"]);
        assert_eq!(get("best_day").value, "23 de dezembro");
        assert_eq!(get("reviews").value, "9,4");
        assert_eq!(get("reviews").caption, "média de 50 avaliações · NPS 76");
        assert_eq!(get("online").value, "25%");
        assert_eq!(get("thanks").title, "Obrigado, 2025!");
        // Sem valores em reais para postar.
        let pub_cards = cards(&year(), Some(&prev), "Studio Ipê", false);
        assert!(
            pub_cards
                .iter()
                .all(|c| !c.caption.contains("R$") && !c.value.contains("R$"))
        );
        assert!(!pub_cards.iter().any(|c| c.key == "revenue"));
    }

    #[test]
    fn ano_em_andamento_e_vazio() {
        let today = Date::from_calendar_date(2026, Month::December, 10).unwrap();
        assert!(range(2026, today).unwrap().2);
        assert_eq!(
            range(2025, today).unwrap().1,
            Date::from_calendar_date(2025, Month::December, 31).unwrap()
        );
        assert!(range(2027, today).is_none());
        let y = Year {
            year: 2026,
            until: Some(today),
            by_month: vec![0; 12],
            by_weekday: vec![0; 7],
            ..Year::default()
        };
        let c = cards(&y, None, "Salão", true);
        assert_eq!(c.first().unwrap().title, "O 2026 até agora do Salão");
        assert_eq!(c.last().unwrap().title, "E o ano continua");
        assert_eq!(c.len(), 2);
        assert_eq!(growth_pct(90, 100), Some(-10));
        assert_eq!(growth_pct(1, 0), None);
    }
}
