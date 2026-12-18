//! Lembretes e automações de mensagens (MK-04, MK-05) e saúde das mensagens
//! (MK-06).
//!
//! Cada automação tem um modelo de texto com campos entre chaves (`{nome}`),
//! um deslocamento (horas ou dias, conforme o tipo) e a hora do dia em que
//! sai. As promocionais só vão para quem deu consentimento de marketing.

use serde::Serialize;
use time::{Date, Month};

/// Tipos de automação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Lembrete do horário com Confirmar, Remarcar e Cancelar (MK-04).
    Reminder,
    Birthday,
    /// Reconquista: cliente sumida há N dias.
    Winback,
    /// Cuidados pós-serviço (texto do serviço).
    Care,
    /// Retorno no prazo do serviço (ex.: retoque de raiz em 30 dias).
    Return,
    /// Boas-vindas depois da primeira visita.
    Welcome,
    /// Convite para agendar pela página do salão.
    OnlineInvite,
    PackageExpiring,
    /// Lembrete de saldo devedor.
    Billing,
    /// Pedido de avaliação quando o recibo não foi enviado.
    Review,
}

/// Unidade do deslocamento de cada automação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OffsetUnit {
    HoursBefore,
    HoursAfter,
    DaysBefore,
    DaysAfter,
    DaysWithout,
    EveryDays,
    /// Sem deslocamento (no dia, ou prazo vem do serviço).
    None,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Reminder,
        Kind::Review,
        Kind::Care,
        Kind::Return,
        Kind::Welcome,
        Kind::PackageExpiring,
        Kind::Billing,
        Kind::Birthday,
        Kind::Winback,
        Kind::OnlineInvite,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Reminder => "reminder",
            Kind::Birthday => "birthday",
            Kind::Winback => "winback",
            Kind::Care => "care",
            Kind::Return => "return",
            Kind::Welcome => "welcome",
            Kind::OnlineInvite => "online_invite",
            Kind::PackageExpiring => "package_expiring",
            Kind::Billing => "billing",
            Kind::Review => "review",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Kind::Reminder => "Lembrete do horário",
            Kind::Birthday => "Aniversário",
            Kind::Winback => "Reconquista",
            Kind::Care => "Cuidados pós-serviço",
            Kind::Return => "Hora de voltar",
            Kind::Welcome => "Boas-vindas",
            Kind::OnlineInvite => "Convite para agendar online",
            Kind::PackageExpiring => "Pacote vencendo",
            Kind::Billing => "Cobrança de saldo em aberto",
            Kind::Review => "Pedido de avaliação",
        }
    }

    #[must_use]
    pub fn help(self) -> &'static str {
        match self {
            Kind::Reminder => {
                "Sai antes do horário com um link para a cliente confirmar, remarcar ou cancelar com 1 toque."
            }
            Kind::Birthday => "No dia do aniversário da cliente.",
            Kind::Winback => {
                "Para quem não volta há algum tempo. Sai uma vez por ausência; se ela voltar e sumir de novo, sai outra."
            }
            Kind::Care => {
                "Depois do atendimento, com o texto de cuidados cadastrado no serviço. Serviço sem texto de cuidados não gera mensagem."
            }
            Kind::Return => {
                "Quando chega o prazo de retorno cadastrado no serviço (ex.: retoque em 30 dias), se ela ainda não agendou."
            }
            Kind::Welcome => "Uma vez, depois da primeira visita.",
            Kind::OnlineInvite => {
                "Para quem nunca agendou pela página do salão, alguns dias depois da visita."
            }
            Kind::PackageExpiring => "Quando um pacote com sessões sobrando está perto de vencer.",
            Kind::Billing => "Para quem tem saldo devedor, a cada intervalo escolhido.",
            Kind::Review => {
                "Depois do atendimento, só quando o recibo com o link de avaliação não foi enviado."
            }
        }
    }

    /// Promocionais exigem consentimento de marketing (LGPD).
    #[must_use]
    pub fn promotional(self) -> bool {
        matches!(self, Kind::Birthday | Kind::Winback | Kind::OnlineInvite)
    }

    #[must_use]
    pub fn unit(self) -> OffsetUnit {
        match self {
            Kind::Reminder => OffsetUnit::HoursBefore,
            Kind::Review => OffsetUnit::HoursAfter,
            Kind::Care | Kind::OnlineInvite => OffsetUnit::DaysAfter,
            Kind::Winback => OffsetUnit::DaysWithout,
            Kind::PackageExpiring => OffsetUnit::DaysBefore,
            Kind::Billing => OffsetUnit::EveryDays,
            Kind::Birthday | Kind::Return | Kind::Welcome => OffsetUnit::None,
        }
    }

    /// Faixa aceita para o deslocamento.
    #[must_use]
    pub fn offset_range(self) -> (i32, i32) {
        match self.unit() {
            OffsetUnit::HoursBefore => (2, 72),
            OffsetUnit::HoursAfter => (1, 48),
            OffsetUnit::DaysAfter => (1, 30),
            OffsetUnit::DaysWithout => (20, 365),
            OffsetUnit::DaysBefore => (1, 60),
            OffsetUnit::EveryDays => (3, 60),
            OffsetUnit::None => (0, 0),
        }
    }

    /// Lembrete e avaliação dependem do horário/atendimento e saem a
    /// qualquer hora comercial; as demais saem na hora escolhida.
    #[must_use]
    pub fn uses_send_hour(self) -> bool {
        !matches!(self, Kind::Reminder | Kind::Review)
    }

    /// Campos que o modelo pode usar.
    #[must_use]
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Kind::Reminder => &[
                "nome",
                "salao",
                "servico",
                "profissional",
                "data",
                "hora",
                "link",
            ],
            Kind::Care => &["nome", "salao", "servico", "cuidados"],
            Kind::Return => &["nome", "salao", "servico", "link"],
            Kind::PackageExpiring => &["nome", "salao", "pacote", "data", "sessoes", "link"],
            Kind::Billing => &["nome", "salao", "valor"],
            Kind::Review => &["nome", "salao", "link"],
            Kind::Birthday | Kind::Winback | Kind::OnlineInvite => &["nome", "salao", "link"],
            Kind::Welcome => &["nome", "salao"],
        }
    }

    /// Campos obrigatórios (sem eles a mensagem perde a função).
    #[must_use]
    pub fn required(self) -> &'static [&'static str] {
        match self {
            Kind::Reminder | Kind::Review => &["link"],
            Kind::Care => &["cuidados"],
            Kind::Billing => &["valor"],
            _ => &[],
        }
    }

    /// Ligada por padrão num salão novo (só as de serviço, nunca as promocionais).
    #[must_use]
    pub fn default_enabled(self) -> bool {
        matches!(
            self,
            Kind::Reminder | Kind::Review | Kind::Care | Kind::PackageExpiring
        )
    }

    #[must_use]
    pub fn default_offset(self) -> i32 {
        match self {
            Kind::Reminder => 24,
            Kind::Review => 2,
            Kind::Care => 1,
            Kind::OnlineInvite => 3,
            Kind::Winback => 60,
            Kind::PackageExpiring => 7,
            Kind::Billing => 7,
            Kind::Birthday | Kind::Return | Kind::Welcome => 0,
        }
    }

    #[must_use]
    pub fn default_template(self) -> &'static str {
        match self {
            Kind::Reminder => {
                "Oi, {nome}! Lembrete do seu horário no {salao}: {servico} com {profissional} em {data} às {hora}. Confirme, remarque ou cancele com 1 toque: {link}"
            }
            Kind::Birthday => {
                "Feliz aniversário, {nome}! Todo o time do {salao} deseja um dia lindo. Venha comemorar com a gente: {link}"
            }
            Kind::Winback => {
                "Oi, {nome}! Faz tempo que você não aparece no {salao} e estamos com saudade. Que tal agendar? {link}"
            }
            Kind::Care => {
                "Oi, {nome}! Alguns cuidados para manter o resultado de {servico}: {cuidados}"
            }
            Kind::Return => {
                "Oi, {nome}! Já está na hora de refazer {servico} no {salao}. Agende aqui: {link}"
            }
            Kind::Welcome => {
                "Oi, {nome}! Obrigado por escolher o {salao}. Salve este número: por aqui você recebe lembretes e pode falar com a gente."
            }
            Kind::OnlineInvite => {
                "Oi, {nome}! Sabia que dá para agendar no {salao} pelo celular, a qualquer hora? {link}"
            }
            Kind::PackageExpiring => {
                "Oi, {nome}! Seu pacote {pacote} no {salao} vence em {data} e ainda tem {sessoes}. Que tal agendar? {link}"
            }
            Kind::Billing => {
                "Oi, {nome}! Consta um saldo em aberto de {valor} no {salao}. Se já acertou, desconsidere. Qualquer dúvida, é só responder."
            }
            Kind::Review => {
                "Oi, {nome}! Conta pra gente como foi seu atendimento no {salao}? Leva 10 segundos: {link}"
            }
        }
    }
}

pub const MAX_TEMPLATE: usize = 700;
/// Mensagens automáticas saem entre a primeira e a última hora (horário do salão).
pub const FIRST_HOUR: i32 = 8;
pub const LAST_HOUR: i32 = 20;

/// Campos `{x}` usados num modelo.
#[must_use]
pub fn placeholders(template: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(a) = rest.find('{') {
        let after = &rest[a + 1..];
        let Some(b) = after.find('}') else { break };
        out.push(&after[..b]);
        rest = &after[b + 1..];
    }
    out
}

/// Confere um modelo: tamanho, campos conhecidos e obrigatórios.
pub fn check_template(kind: Kind, template: &str) -> Result<(), String> {
    let t = template.trim();
    if t.is_empty() {
        return Err("Escreva a mensagem.".into());
    }
    if t.chars().count() > MAX_TEMPLATE {
        return Err(format!("Use até {MAX_TEMPLATE} caracteres."));
    }
    let fields = kind.fields();
    let used = placeholders(t);
    if let Some(bad) = used.iter().find(|p| !fields.contains(p)) {
        return Err(format!(
            "O campo {{{bad}}} não existe aqui. Use: {}.",
            fields
                .iter()
                .map(|f| format!("{{{f}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(miss) = kind.required().iter().find(|r| !used.contains(r)) {
        return Err(format!("A mensagem precisa ter o campo {{{miss}}}."));
    }
    Ok(())
}

/// Confere deslocamento e hora de envio.
pub fn check_timing(kind: Kind, offset: i32, send_hour: i32) -> Result<(), String> {
    let (lo, hi) = kind.offset_range();
    if offset < lo || offset > hi {
        return Err(format!("Use um valor entre {lo} e {hi}."));
    }
    if !(FIRST_HOUR..=LAST_HOUR).contains(&send_hour) {
        return Err(format!(
            "Escolha uma hora entre {FIRST_HOUR}h e {LAST_HOUR}h."
        ));
    }
    Ok(())
}

/// Troca os campos pelos valores. Campo sem valor vira texto vazio.
#[must_use]
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        let Some(b) = after.find('}') else {
            out.push_str(&rest[a..]);
            return out;
        };
        let key = &after[..b];
        match vars.iter().find(|(k, _)| *k == key) {
            Some((_, v)) => out.push_str(v),
            None if key.chars().all(|c| c.is_ascii_lowercase()) => {}
            None => {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
        }
        rest = &after[b + 1..];
    }
    out.push_str(rest);
    out
}

/// Primeiro nome para a saudação.
#[must_use]
pub fn first_name(full: &str) -> &str {
    full.split_whitespace().next().unwrap_or("")
}

/// Aniversário hoje? Quem nasceu em 29/02 recebe em 28/02 nos anos comuns.
#[must_use]
pub fn birthday_today(birthday: Date, today: Date) -> bool {
    if birthday.month() == today.month() && birthday.day() == today.day() {
        return true;
    }
    birthday.month() == Month::February
        && birthday.day() == 29
        && today.month() == Month::February
        && today.day() == 28
        && !time::util::is_leap_year(today.year())
}

/// Dentro da janela de envio de hoje? (`hour` = hora local agora.)
#[must_use]
pub fn in_window(kind: Kind, send_hour: i32, hour: i32) -> bool {
    if !(FIRST_HOUR..=LAST_HOUR).contains(&hour) {
        return false;
    }
    !kind.uses_send_hour() || hour >= send_hour
}

// ---- Saúde das mensagens (MK-06) ----

/// Ordem dos status: um aviso do provedor nunca faz a mensagem voltar
/// (ex.: "entregue" depois de "lida").
#[must_use]
pub fn status_rank(s: &str) -> i32 {
    match s {
        "queued" => 0,
        "sent" | "simulated" => 1,
        "delivered" => 2,
        "read" => 3,
        "failed" => 4,
        _ => -1,
    }
}

/// O status `to` pode substituir `from`? Falha só antes de entregar.
#[must_use]
pub fn status_advances(from: &str, to: &str) -> bool {
    match to {
        "failed" => matches!(from, "queued" | "sent"),
        "delivered" | "read" => {
            matches!(from, "sent" | "delivered") && status_rank(to) > status_rank(from)
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Health {
    pub total: i64,
    pub queued: i64,
    pub sent: i64,
    pub delivered: i64,
    pub read: i64,
    pub failed: i64,
    pub simulated: i64,
    /// Entregues (inclui lidas) sobre as que saíram, em pontos-base.
    pub delivery_bp: i64,
    /// Falhas sobre o total que já teve resultado, em pontos-base.
    pub failure_bp: i64,
}

/// Monta o painel a partir de (status, quantidade).
#[must_use]
pub fn health(counts: &[(String, i64)]) -> Health {
    let mut h = Health::default();
    for (s, n) in counts {
        h.total += n;
        match s.as_str() {
            "queued" => h.queued += n,
            "sent" => h.sent += n,
            "delivered" => h.delivered += n,
            "read" => h.read += n,
            "failed" => h.failed += n,
            "simulated" => h.simulated += n,
            _ => {}
        }
    }
    let out = h.sent + h.delivered + h.read;
    if out > 0 {
        h.delivery_bp = (h.delivered + h.read) * 10_000 / out;
    }
    let done = out + h.failed + h.simulated;
    if done > 0 {
        h.failure_bp = h.failed * 10_000 / done;
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn modelos_padrao_sao_validos_e_tipos_tem_ida_e_volta() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
            check_template(k, k.default_template()).unwrap_or_else(|e| panic!("{k:?}: {e}"));
            let (lo, hi) = k.offset_range();
            assert!((lo..=hi).contains(&k.default_offset()), "{k:?}");
            check_timing(k, k.default_offset(), 10).unwrap();
            assert!(
                !(k.promotional() && k.default_enabled()),
                "{k:?} promocional ligada"
            );
        }
        assert_eq!(Kind::parse("x"), None);
    }

    #[test]
    fn modelo_confere_campos() {
        assert!(check_template(Kind::Welcome, "  ").is_err());
        let e = check_template(Kind::Welcome, "Oi {nome}, {link}").unwrap_err();
        assert!(e.contains("{link}"), "{e}");
        let e = check_template(Kind::Reminder, "Oi {nome}, até {data}").unwrap_err();
        assert!(e.contains("precisa"), "{e}");
        assert!(check_template(Kind::Reminder, &"a{link}".repeat(200)).is_err());
        assert!(check_timing(Kind::Reminder, 1, 10).is_err());
        assert!(check_timing(Kind::Winback, 60, 22).is_err());
        assert!(check_timing(Kind::Birthday, 0, 8).is_ok());
    }

    #[test]
    fn render_troca_campos() {
        let s = render(
            "Oi, {nome}! {servico} em {data}. {x} {Chave} {",
            &[("nome", "Bia"), ("servico", "Corte"), ("data", "10/12")],
        );
        assert_eq!(s, "Oi, Bia! Corte em 10/12.  {Chave} {");
        assert_eq!(first_name("  Beatriz  Souza "), "Beatriz");
        assert_eq!(placeholders("{a} e {b}"), vec!["a", "b"]);
    }

    #[test]
    fn aniversario_e_janela() {
        assert!(birthday_today(date!(1990 - 12 - 10), date!(2026 - 12 - 10)));
        assert!(!birthday_today(
            date!(1990 - 12 - 10),
            date!(2026 - 12 - 11)
        ));
        assert!(birthday_today(date!(1992 - 02 - 29), date!(2027 - 02 - 28)));
        assert!(!birthday_today(
            date!(1992 - 02 - 29),
            date!(2028 - 02 - 28)
        ));
        assert!(birthday_today(date!(1992 - 02 - 29), date!(2028 - 02 - 29)));
        assert!(!in_window(Kind::Birthday, 10, 9));
        assert!(in_window(Kind::Birthday, 10, 15));
        assert!(!in_window(Kind::Birthday, 10, 22));
        assert!(in_window(Kind::Reminder, 18, 8));
        assert!(!in_window(Kind::Reminder, 10, 6));
    }

    #[test]
    fn status_so_avanca_e_painel() {
        assert!(status_advances("sent", "delivered"));
        assert!(status_advances("delivered", "read"));
        assert!(!status_advances("read", "delivered"));
        assert!(status_advances("sent", "failed"));
        assert!(!status_advances("read", "failed"));
        assert!(!status_advances("simulated", "delivered"));
        let h = health(&[
            ("sent".into(), 2),
            ("delivered".into(), 3),
            ("read".into(), 5),
            ("failed".into(), 1),
            ("queued".into(), 4),
        ]);
        assert_eq!(h.total, 15);
        assert_eq!(h.delivery_bp, 8000);
        assert_eq!(h.failure_bp, 909);
        assert_eq!(health(&[]).delivery_bp, 0);
    }
}
