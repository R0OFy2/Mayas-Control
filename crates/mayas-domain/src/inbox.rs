//! Caixa de entrada compartilhada do WhatsApp (MK-07): conversas por
//! telefone, janela de 24 horas para responder e respostas rápidas.

use std::collections::BTreeMap;

use serde::Serialize;
use thiserror::Error;

/// O WhatsApp só aceita texto livre até 24 horas depois da última
/// mensagem da cliente; depois, só modelo aprovado.
pub const REPLY_WINDOW_SECS: i64 = 24 * 3600;

/// Tamanho máximo de uma resposta.
pub const MAX_REPLY: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InboxError {
    #[error("Escreva a mensagem.")]
    Empty,
    #[error("A mensagem passa de 4000 letras.")]
    TooLong,
    #[error(
        "A cliente ainda não mandou mensagem por aqui. O WhatsApp só deixa responder depois que ela escrever."
    )]
    NoInbound,
    #[error(
        "Passaram 24 horas desde a última mensagem da cliente. O WhatsApp só aceita resposta livre dentro desse prazo; use um lembrete ou automação."
    )]
    WindowClosed,
}

/// Segundos que ainda restam para responder com texto livre.
#[must_use]
pub fn window_left(last_inbound: Option<i64>, now: i64) -> i64 {
    last_inbound.map_or(0, |t| (t + REPLY_WINDOW_SECS - now).max(0))
}

/// Confere a resposta antes de enfileirar.
///
/// # Errors
/// Texto vazio, longo demais ou fora da janela de 24 horas.
pub fn check_reply(body: &str, last_inbound: Option<i64>, now: i64) -> Result<String, InboxError> {
    let body = body.trim().replace("\r\n", "\n");
    if body.is_empty() {
        return Err(InboxError::Empty);
    }
    if body.chars().count() > MAX_REPLY {
        return Err(InboxError::TooLong);
    }
    match last_inbound {
        None => Err(InboxError::NoInbound),
        Some(_) if window_left(last_inbound, now) == 0 => Err(InboxError::WindowClosed),
        Some(_) => Ok(body),
    }
}

/// Texto curto para a lista de conversas.
#[must_use]
pub fn preview(body: &str) -> String {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 90 {
        return flat;
    }
    let mut s: String = flat.chars().take(89).collect();
    s.push('…');
    s
}

/// Rótulo de mensagens que não são texto.
#[must_use]
pub fn media_label(kind: &str) -> &'static str {
    match kind {
        "image" => "📷 Foto",
        "audio" | "voice" => "🎤 Áudio",
        "video" => "🎬 Vídeo",
        "document" => "📄 Documento",
        "sticker" => "Figurinha",
        "location" => "📍 Localização",
        "contacts" => "Contato",
        _ => "Mensagem sem texto",
    }
}

// ---- Respostas rápidas ----

/// Variáveis aceitas nas respostas rápidas.
pub const VARIABLES: [(&str, &str); 6] = [
    ("primeiro_nome", "Primeiro nome da cliente"),
    ("cliente", "Nome completo da cliente"),
    ("salao", "Nome do salão"),
    ("endereco_salao", "Endereço do salão"),
    ("link_agendar", "Link da página de agendamento"),
    ("atendente", "Primeiro nome de quem responde"),
];

#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize)]
#[error("{message}")]
pub struct QuickError {
    pub field: &'static str,
    pub message: String,
}

fn qerr(field: &'static str, message: impl Into<String>) -> QuickError {
    QuickError {
        field,
        message: message.into(),
    }
}

/// Resposta rápida já conferida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quick {
    pub shortcut: String,
    pub title: String,
    pub body: String,
}

/// Confere e normaliza uma resposta rápida.
///
/// # Errors
/// Atalho, título ou texto inválidos, ou variável desconhecida.
pub fn check_quick(shortcut: &str, title: &str, body: &str) -> Result<Quick, QuickError> {
    let shortcut = shortcut.trim().trim_start_matches('/').to_lowercase();
    if shortcut.len() < 2
        || shortcut.len() > 24
        || !shortcut
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(qerr(
            "shortcut",
            "Use de 2 a 24 letras sem acento, números ou hífen.",
        ));
    }
    let title = title.trim().to_owned();
    if title.chars().count() < 2 || title.chars().count() > 60 {
        return Err(qerr("title", "Dê um título de 2 a 60 letras."));
    }
    let body = body.trim().replace("\r\n", "\n");
    if body.chars().count() < 2 {
        return Err(qerr("body", "Escreva o texto da resposta."));
    }
    if body.chars().count() > 1000 {
        return Err(qerr("body", "O texto passa de 1000 letras."));
    }
    for (_, _, name) in crate::forms::variables_in(&body) {
        if !VARIABLES.iter().any(|(v, _)| *v == name) {
            return Err(qerr("body", format!("Variável desconhecida: {{{name}}}.")));
        }
    }
    Ok(Quick {
        shortcut,
        title,
        body,
    })
}

/// Valores das variáveis para uma conversa.
pub type Vars = BTreeMap<&'static str, String>;

/// Preenche as variáveis. As sem valor somem (a atendente revisa antes de enviar).
#[must_use]
pub fn render(body: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(body.len() + 64);
    let mut last = 0;
    for (start, end, name) in crate::forms::variables_in(body) {
        out.push_str(&body[last..start]);
        match VARIABLES.iter().find(|(v, _)| *v == name) {
            Some((key, _)) => out.push_str(vars.get(key).map_or("", |s| s.trim())),
            None => out.push_str(&body[start..end]),
        }
        last = end;
    }
    out.push_str(&body[last..]);
    // Tira espaço duplo e espaço antes de pontuação deixados por variável vazia.
    let mut s = out.replace("  ", " ");
    for p in [" ,", " !", " ."] {
        s = s.replace(p, &p[1..]);
    }
    s
}

/// Respostas que já vêm cadastradas no primeiro acesso.
#[must_use]
pub fn starters() -> Vec<Quick> {
    [
        (
            "ola",
            "Saudação",
            "Olá, {primeiro_nome}! Aqui é {atendente}, do {salao}. Como posso ajudar?",
        ),
        (
            "agendar",
            "Link para agendar",
            "Você pode escolher o melhor horário por aqui: {link_agendar}",
        ),
        (
            "endereco",
            "Endereço",
            "Estamos em {endereco_salao}. Te esperamos!",
        ),
        (
            "precos",
            "Preços",
            "Os valores variam conforme o comprimento e o serviço. Posso te passar um orçamento se me contar o que deseja fazer.",
        ),
        (
            "obrigada",
            "Agradecimento",
            "Obrigada pela mensagem, {primeiro_nome}! Qualquer coisa, é só chamar.",
        ),
    ]
    .into_iter()
    .map(|(s, t, b)| Quick {
        shortcut: s.into(),
        title: t.into(),
        body: b.into(),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn janela_de_24_horas() {
        let now = 1_000_000;
        assert_eq!(window_left(None, now), 0);
        assert_eq!(window_left(Some(now - 3600), now), 23 * 3600);
        assert_eq!(window_left(Some(now - REPLY_WINDOW_SECS - 1), now), 0);
        assert_eq!(check_reply(" oi ", Some(now - 60), now).unwrap(), "oi");
        assert_eq!(check_reply("oi", None, now), Err(InboxError::NoInbound));
        assert_eq!(
            check_reply("oi", Some(now - REPLY_WINDOW_SECS), now),
            Err(InboxError::WindowClosed)
        );
        assert_eq!(check_reply("  ", Some(now), now), Err(InboxError::Empty));
        assert_eq!(
            check_reply(&"a".repeat(4001), Some(now), now),
            Err(InboxError::TooLong)
        );
    }

    #[test]
    fn resposta_rapida_confere_atalho_e_variaveis() {
        let q = check_quick("/Agendar", " Link ", "Agende: {link_agendar}").unwrap();
        assert_eq!(q.shortcut, "agendar");
        assert_eq!(q.title, "Link");
        assert_eq!(
            check_quick("a", "Link", "texto").unwrap_err().field,
            "shortcut"
        );
        assert_eq!(
            check_quick("com espaço", "Link", "texto")
                .unwrap_err()
                .field,
            "shortcut"
        );
        assert_eq!(check_quick("ok", "L", "texto").unwrap_err().field, "title");
        let e = check_quick("ok", "Link", "Oi {apelido}").unwrap_err();
        assert_eq!(e.field, "body");
        assert!(e.message.contains("{apelido}"));
        for s in starters() {
            assert!(
                check_quick(&s.shortcut, &s.title, &s.body).is_ok(),
                "{}",
                s.shortcut
            );
        }
    }

    #[test]
    fn preenche_variaveis_e_some_com_as_vazias() {
        let mut v = Vars::new();
        v.insert("primeiro_nome", "Bia".into());
        v.insert("salao", "Salão Ipê".into());
        assert_eq!(
            render("Olá, {primeiro_nome}! Aqui é {atendente}, do {salao}.", &v),
            "Olá, Bia! Aqui é, do Salão Ipê."
        );
        v.insert("atendente", "Ana".into());
        assert_eq!(
            render("Olá, {primeiro_nome}! Aqui é {atendente}, do {salao}.", &v),
            "Olá, Bia! Aqui é Ana, do Salão Ipê."
        );
        assert_eq!(render("Oi {nao_existe}", &v), "Oi {nao_existe}");
    }

    #[test]
    fn previa_corta_e_junta_linhas() {
        assert_eq!(preview("oi\n\ntudo  bem?"), "oi tudo bem?");
        let p = preview(&"x".repeat(200));
        assert_eq!(p.chars().count(), 90);
        assert!(p.ends_with('…'));
        assert_eq!(media_label("image"), "📷 Foto");
    }
}
