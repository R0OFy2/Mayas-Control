//! Regras puras dos relatórios (RL-01 a RL-04): período, comparação com o
//! período anterior, ticket médio e taxa de retorno.

use time::{Date, Duration, PrimitiveDateTime, Time};

/// Maior período aceito num relatório (um ano e um dia, para "ano passado").
pub const MAX_DAYS: i64 = 366;

/// Valida o período (inclusive nas duas pontas).
pub fn check_period(from: Date, to: Date) -> Result<(), (&'static str, String)> {
    if to < from {
        return Err(("to", "A data final vem antes da inicial.".into()));
    }
    if (to - from).whole_days() >= MAX_DAYS {
        return Err(("to", "Escolha um período de até 1 ano.".into()));
    }
    Ok(())
}

/// Período anterior de mesmo tamanho, imediatamente antes de `from`.
/// Um mês inteiro (dia 1 ao último) compara com o mês anterior inteiro.
#[must_use]
pub fn previous(from: Date, to: Date) -> (Date, Date) {
    let whole_month = from.day() == 1
        && to.month() == from.month()
        && to.year() == from.year()
        && to.next_day().is_none_or(|n| n.month() != to.month());
    if whole_month {
        let pto = from.previous_day().unwrap_or(from);
        let pfrom = pto.replace_day(1).unwrap_or(pto);
        return (pfrom, pto);
    }
    let len = (to - from).whole_days() + 1;
    let pto = from - Duration::days(1);
    (pto - Duration::days(len - 1), pto)
}

/// Variação em pontos-base; `None` quando não há base para comparar.
#[must_use]
pub fn delta_bp(current: i64, previous: i64) -> Option<i64> {
    if previous == 0 {
        return None;
    }
    let d = i128::from(current - previous) * 10_000 / i128::from(previous.abs());
    i64::try_from(d).ok()
}

/// Ticket médio arredondado para o centavo mais próximo.
#[must_use]
pub fn ticket(total_cents: i64, orders: i64) -> i64 {
    if orders <= 0 {
        return 0;
    }
    (total_cents + orders / 2) / orders
}

/// Parte em pontos-base (0 quando o total é zero).
#[must_use]
pub fn share_bp(part: i64, total: i64) -> i64 {
    if total <= 0 {
        return 0;
    }
    part * 10_000 / total
}

/// Data do aniversário dentro de um ano (29/02 cai em 28/02 fora do bissexto).
#[must_use]
pub fn birthday_in(year: i32, birthday: Date) -> Option<Date> {
    Date::from_calendar_date(year, birthday.month(), birthday.day())
        .ok()
        .or_else(|| Date::from_calendar_date(year, birthday.month(), 28).ok())
}

// ---- RL-07: favoritos e envio agendado ----

/// Relatórios que podem ser favoritados e enviados: chave e nome.
pub const REPORTS: [(&str, &str); 7] = [
    ("financeiro", "Financeiro"),
    ("agendamentos", "Agendamentos"),
    ("clientes", "Clientes"),
    ("profissionais", "Profissionais"),
    ("vendas", "Vendas e rankings"),
    ("estoque", "Estoque"),
    ("mensagens", "Mensagens"),
];

#[must_use]
pub fn report_name(key: &str) -> Option<&'static str> {
    REPORTS.iter().find(|(k, _)| *k == key).map(|(_, n)| *n)
}

/// Períodos relativos do envio agendado: chave e nome.
pub const PRESETS: [(&str, &str); 5] = [
    ("last_7", "Últimos 7 dias"),
    ("last_week", "Semana passada"),
    ("last_30", "Últimos 30 dias"),
    ("this_month", "Este mês até ontem"),
    ("last_month", "Mês passado"),
];

/// Datas de um período relativo, contado até ontem (o envio sai de manhã).
#[must_use]
pub fn preset_period(preset: &str, today: Date) -> Option<(Date, Date)> {
    let y = today.previous_day()?;
    match preset {
        "last_7" => Some((today - Duration::days(7), y)),
        "last_30" => Some((today - Duration::days(30), y)),
        "last_week" => {
            // Segunda a domingo da semana anterior.
            let back = i64::from(today.weekday().number_days_from_monday()) + 7;
            let mon = today - Duration::days(back);
            Some((mon, mon + Duration::days(6)))
        }
        "this_month" => {
            let first = today.replace_day(1).ok()?;
            Some((
                if first > y {
                    y.replace_day(1).ok()?
                } else {
                    first
                },
                y,
            ))
        }
        "last_month" => {
            let end = today.replace_day(1).ok()?.previous_day()?;
            Some((end.replace_day(1).ok()?, end))
        }
        _ => None,
    }
}

/// Confere a frequência: semanal com dia 0–6 (domingo = 0) ou mensal com dia 1–28.
///
/// # Errors
/// Campo e mensagem do valor inválido.
pub fn check_schedule(
    frequency: &str,
    day: i32,
    hour: i32,
) -> Result<(), (&'static str, &'static str)> {
    match frequency {
        "weekly" if !(0..=6).contains(&day) => Err(("day", "Escolha o dia da semana.")),
        "monthly" if !(1..=28).contains(&day) => Err(("day", "Escolha um dia de 1 a 28.")),
        "weekly" | "monthly" => {
            if (0..=23).contains(&hour) {
                Ok(())
            } else {
                Err(("hour", "Hora de 0 a 23."))
            }
        }
        _ => Err(("frequency", "Escolha semanal ou mensal.")),
    }
}

/// Próximo envio (horário local), estritamente depois de `now`.
#[must_use]
pub fn next_run(frequency: &str, day: i32, hour: i32, now: PrimitiveDateTime) -> PrimitiveDateTime {
    let at = Time::from_hms(u8::try_from(hour.clamp(0, 23)).unwrap_or(7), 0, 0)
        .unwrap_or(Time::MIDNIGHT);
    let mut d = now.date();
    for _ in 0..62 {
        let hit = if frequency == "monthly" {
            i32::from(d.day()) == day
        } else {
            i32::from(d.weekday().number_days_from_sunday()) == day
        };
        let candidate = PrimitiveDateTime::new(d, at);
        if hit && candidate > now {
            return candidate;
        }
        d = d.next_day().unwrap_or(d);
    }
    PrimitiveDateTime::new(now.date() + Duration::days(7), at)
}

/// Nome do dia da semana (0 = domingo).
#[must_use]
pub fn weekday_name(day: i32) -> &'static str {
    match day {
        0 => "domingo",
        1 => "segunda",
        2 => "terça",
        3 => "quarta",
        4 => "quinta",
        5 => "sexta",
        _ => "sábado",
    }
}

/// Texto do e-mail do relatório agendado.
#[must_use]
pub fn email_body(
    salon: &str,
    title: &str,
    period: &str,
    lines: &[(String, String)],
    link: &str,
) -> String {
    let mut s = format!("{salon} · {title}\n{period}\n\n");
    let w = lines
        .iter()
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0);
    for (k, v) in lines {
        if k.is_empty() {
            s.push('\n');
            continue;
        }
        let pad = w.saturating_sub(k.chars().count());
        s.push_str(&format!("{k}{}  {v}\n", " ".repeat(pad)));
    }
    s.push_str(&format!("\nVer o relatório completo: {link}\n\nVocê recebe este resumo porque alguém da equipe agendou o envio no Mayas Control."));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn periodo_anterior() {
        assert_eq!(
            previous(date!(2026 - 12 - 01), date!(2026 - 12 - 31)),
            (date!(2026 - 11 - 01), date!(2026 - 11 - 30))
        );
        assert_eq!(
            previous(date!(2026 - 03 - 01), date!(2026 - 03 - 31)),
            (date!(2026 - 02 - 01), date!(2026 - 02 - 28))
        );
        // Mês em andamento: compara a mesma quantidade de dias.
        assert_eq!(
            previous(date!(2026 - 12 - 01), date!(2026 - 12 - 10)),
            (date!(2026 - 11 - 21), date!(2026 - 11 - 30))
        );
        assert_eq!(
            previous(date!(2026 - 12 - 10), date!(2026 - 12 - 10)),
            (date!(2026 - 12 - 09), date!(2026 - 12 - 09))
        );
        assert!(check_period(date!(2026 - 12 - 10), date!(2026 - 12 - 09)).is_err());
        assert!(check_period(date!(2025 - 12 - 09), date!(2026 - 12 - 10)).is_err());
        assert!(check_period(date!(2025 - 12 - 10), date!(2026 - 12 - 10)).is_ok());
    }

    #[test]
    fn variacao_ticket_e_parte() {
        assert_eq!(delta_bp(150, 100), Some(5_000));
        assert_eq!(delta_bp(50, 100), Some(-5_000));
        assert_eq!(delta_bp(10, 0), None);
        assert_eq!(ticket(10_000, 3), 3_333);
        assert_eq!(ticket(10_001, 2), 5_001);
        assert_eq!(ticket(500, 0), 0);
        assert_eq!(share_bp(1, 4), 2_500);
        assert_eq!(share_bp(1, 0), 0);
    }

    #[test]
    fn periodos_relativos_ate_ontem() {
        let t = date!(2026 - 12 - 10); // quinta
        assert_eq!(
            preset_period("last_7", t),
            Some((date!(2026 - 12 - 03), date!(2026 - 12 - 09)))
        );
        assert_eq!(
            preset_period("last_week", t),
            Some((date!(2026 - 11 - 30), date!(2026 - 12 - 06)))
        );
        assert_eq!(
            preset_period("this_month", t),
            Some((date!(2026 - 12 - 01), date!(2026 - 12 - 09)))
        );
        assert_eq!(
            preset_period("this_month", date!(2026 - 12 - 01)),
            Some((date!(2026 - 11 - 01), date!(2026 - 11 - 30)))
        );
        assert_eq!(
            preset_period("last_month", t),
            Some((date!(2026 - 11 - 01), date!(2026 - 11 - 30)))
        );
        assert_eq!(
            preset_period("last_month", date!(2027 - 01 - 15)),
            Some((date!(2026 - 12 - 01), date!(2026 - 12 - 31)))
        );
        assert_eq!(preset_period("x", t), None);
    }

    #[test]
    fn proximo_envio() {
        use time::macros::datetime;
        // Quinta 10/12 às 9h: semanal de segunda às 8h → 14/12 8h.
        let now = datetime!(2026 - 12 - 10 09:00);
        assert_eq!(
            next_run("weekly", 1, 8, now),
            datetime!(2026 - 12 - 14 08:00)
        );
        // Mesmo dia, hora ainda não passou.
        assert_eq!(
            next_run("weekly", 4, 10, now),
            datetime!(2026 - 12 - 10 10:00)
        );
        // Mesmo dia e hora já passou: semana seguinte.
        assert_eq!(
            next_run("weekly", 4, 9, now),
            datetime!(2026 - 12 - 17 09:00)
        );
        assert_eq!(
            next_run("monthly", 1, 7, now),
            datetime!(2027 - 01 - 01 07:00)
        );
        assert!(check_schedule("weekly", 7, 8).is_err());
        assert!(check_schedule("monthly", 29, 8).is_err());
        assert!(check_schedule("monthly", 5, 24).is_err());
        assert!(check_schedule("daily", 1, 8).is_err());
        assert!(check_schedule("monthly", 5, 8).is_ok());
    }

    #[test]
    fn corpo_do_email_alinha_colunas() {
        let b = email_body(
            "Salão Ipê",
            "Financeiro",
            "01/12 a 09/12",
            &[
                ("Vendas".into(), "R$ 10,00".into()),
                ("Comandas".into(), "3".into()),
            ],
            "https://x/relatorios",
        );
        assert!(b.contains("Vendas    R$ 10,00"));
        assert!(b.contains("Comandas  3"));
        assert!(b.ends_with("Mayas Control."));
    }

    #[test]
    fn aniversario_bissexto() {
        assert_eq!(
            birthday_in(2027, date!(2000 - 02 - 29)),
            Some(date!(2027 - 02 - 28))
        );
        assert_eq!(
            birthday_in(2028, date!(2000 - 02 - 29)),
            Some(date!(2028 - 02 - 29))
        );
    }
}
