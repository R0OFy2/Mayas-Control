//! Anamneses e documentos (AN-01 a AN-03).
//!
//! Um modelo de anamnese é uma lista de perguntas (texto, sim/não, múltipla
//! escolha, data) que a cliente responde e assina pelo celular. Um modelo de
//! documento é um texto com variáveis (`{cliente}`, `{cpf}`, `{data}`...)
//! preenchidas na hora de gerar, que a cliente lê e assina. As respostas são
//! dados de saúde: quem guarda cuida da criptografia; aqui ficam só as regras.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use time::Date;

use crate::br;

pub const MAX_FIELDS: usize = 60;
pub const MAX_LABEL: usize = 200;
pub const MAX_HELP: usize = 300;
pub const MAX_OPTIONS: usize = 20;
pub const MAX_TEXT_ANSWER: usize = 2_000;
pub const MAX_BODY: usize = 20_000;
pub const MAX_NAME: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Anamnesis,
    Document,
}

impl Kind {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "anamnesis" => Some(Self::Anamnesis),
            "document" => Some(Self::Document),
            _ => None,
        }
    }
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Anamnesis => "anamnesis",
            Self::Document => "document",
        }
    }
}

/// Tipo de pergunta. `Section` é só um título com texto de apoio, sem resposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Section,
    Text,
    LongText,
    YesNo,
    Choice,
    Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    /// Identificador estável dentro do modelo (gerado pela tela).
    pub id: String,
    pub kind: FieldKind,
    pub label: String,
    pub help: String,
    pub required: bool,
    /// Múltipla escolha: as opções.
    pub options: Vec<String>,
    /// Múltipla escolha: aceita mais de uma.
    pub multiple: bool,
    /// Sim/não: pede detalhe quando a resposta é "sim" (ex.: "Qual alergia?").
    pub detail_on_yes: bool,
    /// Resposta "sim" (ou qualquer opção marcada) vira alerta para a profissional.
    pub alert: bool,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: FieldKind::Text,
            label: String::new(),
            help: String::new(),
            required: false,
            options: Vec::new(),
            multiple: false,
            detail_on_yes: false,
            alert: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FieldError {
    /// Pergunta com problema (vazio = o modelo todo).
    pub field: String,
    pub message: String,
}

fn err(field: &str, message: impl Into<String>) -> FieldError {
    FieldError {
        field: field.to_owned(),
        message: message.into(),
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Confere e arruma as perguntas de um modelo de anamnese.
///
/// # Errors
/// Primeira pergunta com problema.
pub fn normalize_fields(fields: &[Field]) -> Result<Vec<Field>, FieldError> {
    let answerable = fields
        .iter()
        .filter(|f| f.kind != FieldKind::Section)
        .count();
    if answerable == 0 {
        return Err(err("", "Inclua pelo menos uma pergunta."));
    }
    if fields.len() > MAX_FIELDS {
        return Err(err("", format!("No máximo {MAX_FIELDS} itens por modelo.")));
    }
    let mut ids = HashSet::new();
    let mut out = Vec::with_capacity(fields.len());
    for f in fields {
        let id = f.id.trim();
        if id.is_empty()
            || id.len() > 40
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(err(&f.id, "Identificador de pergunta inválido."));
        }
        if !ids.insert(id.to_owned()) {
            return Err(err(id, "Pergunta repetida."));
        }
        let label = clean(&f.label);
        if label.is_empty() {
            return Err(err(id, "Escreva o texto da pergunta."));
        }
        if label.chars().count() > MAX_LABEL {
            return Err(err(id, format!("A pergunta passa de {MAX_LABEL} letras.")));
        }
        let help = f.help.trim().to_owned();
        if help.chars().count() > MAX_HELP {
            return Err(err(
                id,
                format!("O texto de apoio passa de {MAX_HELP} letras."),
            ));
        }
        let mut n = Field {
            id: id.to_owned(),
            kind: f.kind,
            label,
            help,
            required: f.required && f.kind != FieldKind::Section,
            options: Vec::new(),
            multiple: false,
            detail_on_yes: false,
            alert: false,
        };
        match f.kind {
            FieldKind::Choice => {
                let mut seen = HashSet::new();
                for o in &f.options {
                    let o = clean(o);
                    if o.is_empty() {
                        continue;
                    }
                    if o.chars().count() > 100 {
                        return Err(err(id, "Opção com mais de 100 letras."));
                    }
                    if seen.insert(o.to_lowercase()) {
                        n.options.push(o);
                    }
                }
                if n.options.len() < 2 {
                    return Err(err(
                        id,
                        "A múltipla escolha precisa de pelo menos 2 opções.",
                    ));
                }
                if n.options.len() > MAX_OPTIONS {
                    return Err(err(id, format!("No máximo {MAX_OPTIONS} opções.")));
                }
                n.multiple = f.multiple;
                n.alert = f.alert;
            }
            FieldKind::YesNo => {
                n.detail_on_yes = f.detail_on_yes;
                n.alert = f.alert;
            }
            _ => {}
        }
        out.push(n);
    }
    Ok(out)
}

/// Resposta de uma pergunta. Só o campo do tipo da pergunta é usado.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub text: Option<String>,
    pub yes: Option<bool>,
    pub detail: Option<String>,
    pub choices: Vec<String>,
    #[serde(with = "crate::forms::iso_opt")]
    pub date: Option<Date>,
}

pub type Answers = BTreeMap<String, Answer>;

/// Confere as respostas contra as perguntas e devolve só o que vale guardar.
///
/// # Errors
/// Primeira pergunta obrigatória sem resposta ou resposta inválida.
pub fn check_answers(
    fields: &[Field],
    answers: &Answers,
    today: Date,
) -> Result<Answers, FieldError> {
    let mut out = Answers::new();
    for f in fields {
        let a = answers.get(&f.id).cloned().unwrap_or_default();
        let missing = || err(&f.id, format!("Responda: {}", f.label));
        let kept = match f.kind {
            FieldKind::Section => None,
            FieldKind::Text | FieldKind::LongText => {
                let t = a.text.as_deref().map(str::trim).unwrap_or("");
                let max = if f.kind == FieldKind::Text {
                    300
                } else {
                    MAX_TEXT_ANSWER
                };
                if t.chars().count() > max {
                    return Err(err(&f.id, format!("Resposta com mais de {max} letras.")));
                }
                (!t.is_empty()).then(|| Answer {
                    text: Some(t.to_owned()),
                    ..Answer::default()
                })
            }
            FieldKind::YesNo => a.yes.map(|yes| {
                let detail = a
                    .detail
                    .as_deref()
                    .map(str::trim)
                    .filter(|d| yes && f.detail_on_yes && !d.is_empty())
                    .map(|d| d.chars().take(MAX_TEXT_ANSWER).collect());
                Answer {
                    yes: Some(yes),
                    detail,
                    ..Answer::default()
                }
            }),
            FieldKind::Choice => {
                let mut picked: Vec<String> = Vec::new();
                for c in &a.choices {
                    let Some(opt) = f.options.iter().find(|o| *o == c) else {
                        return Err(err(&f.id, format!("Opção inválida em: {}", f.label)));
                    };
                    if !picked.contains(opt) {
                        picked.push(opt.clone());
                    }
                }
                if picked.len() > 1 && !f.multiple {
                    return Err(err(&f.id, format!("Escolha só uma opção em: {}", f.label)));
                }
                (!picked.is_empty()).then(|| Answer {
                    choices: picked,
                    ..Answer::default()
                })
            }
            FieldKind::Date => match a.date {
                Some(d)
                    if d.year() < 1900
                        || d > today.replace_year(today.year() + 5).unwrap_or(today) =>
                {
                    return Err(err(&f.id, format!("Data fora do esperado em: {}", f.label)));
                }
                Some(d) => Some(Answer {
                    date: Some(d),
                    ..Answer::default()
                }),
                None => None,
            },
        };
        match kept {
            Some(k) => {
                out.insert(f.id.clone(), k);
            }
            None if f.required => return Err(missing()),
            None => {}
        }
    }
    Ok(out)
}

/// Respostas que pedem atenção da profissional (perguntas marcadas como alerta).
#[must_use]
pub fn alerts(fields: &[Field], answers: &Answers) -> Vec<String> {
    let mut out = Vec::new();
    for f in fields.iter().filter(|f| f.alert) {
        let Some(a) = answers.get(&f.id) else {
            continue;
        };
        match f.kind {
            // "Tem alergia?" + "amônia" vira "Tem alergia: amônia".
            FieldKind::YesNo if a.yes == Some(true) => out.push(match a.detail.as_deref() {
                Some(d) => format!("{}: {d}", f.label.trim_end_matches('?')),
                None => f.label.clone(),
            }),
            FieldKind::Choice if !a.choices.is_empty() => {
                out.push(format!(
                    "{}: {}",
                    f.label.trim_end_matches('?'),
                    a.choices.join(", ")
                ));
            }
            _ => {}
        }
    }
    out
}

/// Resposta em texto, para o PDF e a tela de leitura.
#[must_use]
pub fn answer_text(f: &Field, a: Option<&Answer>) -> String {
    let Some(a) = a else {
        return "Sem resposta".into();
    };
    match f.kind {
        FieldKind::Section => String::new(),
        FieldKind::Text | FieldKind::LongText => a.text.clone().unwrap_or_default(),
        FieldKind::YesNo => match (a.yes, a.detail.as_deref()) {
            (Some(true), Some(d)) => format!("Sim. {d}"),
            (Some(true), None) => "Sim".into(),
            (Some(false), _) => "Não".into(),
            (None, _) => "Sem resposta".into(),
        },
        FieldKind::Choice => a.choices.join(", "),
        FieldKind::Date => a
            .date
            .map(|d| format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year()))
            .unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------
// Documentos com variáveis (AN-03)
// ---------------------------------------------------------------------------

/// Variáveis aceitas nos modelos de documento, com a descrição para a tela.
pub const VARIABLES: [(&str, &str); 14] = [
    ("cliente", "Nome completo da cliente"),
    ("primeiro_nome", "Primeiro nome da cliente"),
    ("cpf", "CPF da cliente"),
    ("nascimento", "Data de nascimento da cliente"),
    ("telefone", "Celular da cliente"),
    ("endereco", "Endereço da cliente"),
    ("salao", "Nome (razão social) do salão"),
    ("cnpj", "CNPJ ou CPF do salão"),
    ("endereco_salao", "Endereço do salão"),
    ("cidade", "Cidade do salão"),
    ("data", "Data de hoje, por extenso"),
    ("servico", "Serviço do atendimento escolhido"),
    ("profissional", "Profissional do atendimento escolhido"),
    ("valor", "Valor do serviço do atendimento escolhido"),
];

pub(crate) fn variables_in(body: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{'
            && let Some(end) = body[i + 1..].find('}')
        {
            let name = &body[i + 1..i + 1 + end];
            if !name.is_empty()
                && name.len() <= 30
                && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            {
                out.push((i, i + end + 2, name));
                i += end + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Confere o texto do modelo de documento.
///
/// # Errors
/// Texto vazio, longo demais ou com variável desconhecida.
pub fn check_body(body: &str) -> Result<String, FieldError> {
    let body = body.trim().replace("\r\n", "\n");
    if body.chars().count() < 20 {
        return Err(err("body", "Escreva o texto do documento."));
    }
    if body.chars().count() > MAX_BODY {
        return Err(err("body", format!("O texto passa de {MAX_BODY} letras.")));
    }
    for (_, _, name) in variables_in(&body) {
        if !VARIABLES.iter().any(|(v, _)| *v == name) {
            return Err(err("body", format!("Variável desconhecida: {{{name}}}.")));
        }
    }
    Ok(body)
}

/// Valores para as variáveis; o que faltar vira uma linha para preencher à mão.
pub type Vars = BTreeMap<&'static str, String>;

/// Troca as variáveis pelos valores. Vazias viram "________".
#[must_use]
pub fn render(body: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(body.len() + 256);
    let mut last = 0;
    for (start, end, name) in variables_in(body) {
        out.push_str(&body[last..start]);
        match VARIABLES.iter().find(|(v, _)| *v == name) {
            Some((key, _)) => match vars.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                Some(v) => out.push_str(v),
                None => out.push_str("________________"),
            },
            None => out.push_str(&body[start..end]),
        }
        last = end;
    }
    out.push_str(&body[last..]);
    out
}

/// Variáveis usadas no texto que ficaram sem valor (para avisar antes de enviar).
#[must_use]
pub fn missing_vars(body: &str, vars: &Vars) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (_, _, name) in variables_in(body) {
        if let Some((key, _)) = VARIABLES.iter().find(|(v, _)| *v == name)
            && vars.get(key).is_none_or(|s| s.trim().is_empty())
            && !out.contains(key)
        {
            out.push(*key);
        }
    }
    out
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

/// "10 de dezembro de 2026".
#[must_use]
pub fn long_date(d: Date) -> String {
    format!(
        "{} de {} de {}",
        d.day(),
        MONTHS[usize::from(u8::from(d.month())) - 1],
        d.year()
    )
}

/// CPF/CNPJ com pontuação (ou o texto como veio).
#[must_use]
pub fn fmt_doc(s: &str) -> String {
    let d = br::only_digits(s);
    match d.len() {
        11 | 14 => crate::partnership::fmt_document(&d),
        _ => s.trim().to_owned(),
    }
}

/// Nome do modelo.
///
/// # Errors
/// Vazio ou longo demais.
pub fn check_name(name: &str) -> Result<String, FieldError> {
    let n = clean(name);
    if n.is_empty() {
        return Err(err("name", "Dê um nome ao modelo."));
    }
    if n.chars().count() > MAX_NAME {
        return Err(err("name", format!("Nome com mais de {MAX_NAME} letras.")));
    }
    Ok(n)
}

pub(crate) mod iso_opt {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::{Date, format_description::well_known::Iso8601};

    pub fn serialize<S: Serializer>(d: &Option<Date>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => s.serialize_str(&format!(
                "{:04}-{:02}-{:02}",
                d.year(),
                u8::from(d.month()),
                d.day()
            )),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Date>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        match s.as_deref().map(str::trim) {
            None | Some("") => Ok(None),
            Some(s) => Date::parse(s, &Iso8601::DATE)
                .map(Some)
                .map_err(serde::de::Error::custom),
        }
    }
}

// ---------------------------------------------------------------------------
// Modelos prontos (criados na primeira vez que o salão abre a tela)
// ---------------------------------------------------------------------------

fn q(id: &str, kind: FieldKind, label: &str) -> Field {
    Field {
        id: id.into(),
        kind,
        label: label.into(),
        required: kind != FieldKind::Section,
        ..Field::default()
    }
}

fn yes(id: &str, label: &str, detail: bool, alert: bool) -> Field {
    Field {
        detail_on_yes: detail,
        alert,
        ..q(id, FieldKind::YesNo, label)
    }
}

/// Anamnese capilar, anamnese de unhas e estética, e termo para química.
#[must_use]
pub fn starter_templates() -> Vec<(Kind, &'static str, &'static str, Vec<Field>, &'static str)> {
    let capilar = vec![
        Field {
            help: "Suas respostas ajudam a escolher produtos e técnicas seguros para você. Só a equipe do salão vê.".into(),
            ..q("s1", FieldKind::Section, "Sobre você")
        },
        q("nasc", FieldKind::Date, "Data de nascimento"),
        yes("gest", "Está grávida ou amamentando?", false, true),
        yes("alerg", "Tem alergia a algum produto, medicamento ou cosmético?", true, true),
        yes("med", "Usa algum medicamento contínuo?", true, true),
        yes("couro", "Tem alguma condição no couro cabeludo (dermatite, psoríase, feridas)?", true, true),
        Field {
            help: "Química recente pode reagir com o próximo procedimento.".into(),
            ..q("s2", FieldKind::Section, "Seu cabelo")
        },
        Field {
            options: vec![
                "Coloração".into(),
                "Descoloração / mechas".into(),
                "Alisamento ou progressiva".into(),
                "Relaxamento".into(),
                "Henna".into(),
                "Nenhuma".into(),
            ],
            multiple: true,
            ..q("quim", FieldKind::Choice, "Fez alguma química nos últimos 6 meses?")
        },
        Field {
            options: vec!["Liso".into(), "Ondulado".into(), "Cacheado".into(), "Crespo".into()],
            ..q("tipo", FieldKind::Choice, "Tipo de cabelo")
        },
        Field {
            required: false,
            ..q("obs", FieldKind::LongText, "Algo mais que devemos saber?")
        },
    ];
    let unhas = vec![
        Field {
            help: "Responda com calma. Em caso de dúvida, pergunte à profissional.".into(),
            ..q("s1", FieldKind::Section, "Saúde")
        },
        yes("diab", "Tem diabetes?", false, true),
        yes(
            "circ",
            "Tem problema de circulação ou varizes?",
            false,
            true,
        ),
        yes(
            "alerg",
            "Tem alergia a esmalte, acetona, cera ou cosméticos?",
            true,
            true,
        ),
        yes(
            "micose",
            "Tem micose ou unha encravada no momento?",
            false,
            true,
        ),
        yes("anticoag", "Usa anticoagulante?", false, true),
        Field {
            options: vec![
                "Unhas fracas".into(),
                "Cutícula sensível".into(),
                "Pele sensível".into(),
                "Nada disso".into(),
            ],
            multiple: true,
            required: false,
            ..q("pele", FieldKind::Choice, "Marque o que se aplica")
        },
        Field {
            required: false,
            ..q("obs", FieldKind::LongText, "Observações")
        },
    ];
    let termo = "TERMO DE CIÊNCIA E RESPONSABILIDADE PARA PROCEDIMENTO QUÍMICO\n\n\
Eu, {cliente}, CPF {cpf}, declaro que fui informada pelo {salao}, CNPJ {cnpj}, sobre o procedimento {servico}, \
realizado por {profissional}, incluindo seus cuidados, riscos e resultados esperados.\n\n\
Declaro que respondi com verdade à anamnese, que informei alergias, uso de medicamentos e químicas anteriores, \
e que fui orientada a fazer o teste de mecha e de sensibilidade antes da aplicação.\n\n\
Estou ciente de que o resultado pode variar conforme o histórico e a condição dos fios, e de que devo seguir as \
orientações de manutenção em casa.\n\n\
Valor combinado: {valor}.\n\n\
{cidade}, {data}.";
    vec![
        (
            Kind::Anamnesis,
            "Anamnese capilar",
            "Para coloração, química e tratamentos de cabelo.",
            capilar,
            "",
        ),
        (
            Kind::Anamnesis,
            "Anamnese de unhas e estética",
            "Para manicure, pedicure, depilação e estética.",
            unhas,
            "",
        ),
        (
            Kind::Document,
            "Termo para procedimento químico",
            "Ciência dos riscos antes de química e coloração.",
            Vec::new(),
            termo,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn f(id: &str, kind: FieldKind) -> Field {
        Field {
            id: id.into(),
            kind,
            label: format!("Pergunta {id}"),
            required: true,
            ..Field::default()
        }
    }

    #[test]
    fn modelo_precisa_de_pergunta_e_opcoes() {
        assert!(normalize_fields(&[f("s", FieldKind::Section)]).is_err());
        let mut c = f("c", FieldKind::Choice);
        c.options = vec!["A".into(), " a ".into()];
        assert_eq!(normalize_fields(&[c.clone()]).unwrap_err().field, "c");
        c.options.push("B".into());
        let n = normalize_fields(&[c]).unwrap();
        assert_eq!(n[0].options, vec!["A", "B"]);
        assert!(normalize_fields(&[f("x", FieldKind::Text), f("x", FieldKind::Text)]).is_err());
        let mut bad = f("x y", FieldKind::Text);
        assert!(normalize_fields(&[bad.clone()]).is_err());
        bad.id = "ok".into();
        bad.label = "   ".into();
        assert!(normalize_fields(&[bad]).is_err());
        // Seção nunca é obrigatória; alerta só em sim/não e escolha.
        let mut s = f("s", FieldKind::Section);
        s.alert = true;
        let mut t = f("t", FieldKind::Text);
        t.alert = true;
        let n = normalize_fields(&[s, t]).unwrap();
        assert!(!n[0].required && !n[1].alert);
    }

    #[test]
    fn respostas_conferidas_e_alertas() {
        let mut al = yes("al", "Alergia?", true, true);
        al.required = true;
        let mut ch = f("ch", FieldKind::Choice);
        ch.options = vec!["Coloração".into(), "Henna".into()];
        ch.multiple = true;
        ch.alert = true;
        ch.required = false;
        let mut obs = f("obs", FieldKind::LongText);
        obs.required = false;
        let fields = normalize_fields(&[al, ch, obs, f("d", FieldKind::Date)]).unwrap();
        let today = date!(2026 - 12 - 10);
        let mut a = Answers::new();
        assert_eq!(check_answers(&fields, &a, today).unwrap_err().field, "al");
        a.insert(
            "al".into(),
            Answer {
                yes: Some(true),
                detail: Some(" amônia ".into()),
                ..Answer::default()
            },
        );
        a.insert(
            "ch".into(),
            Answer {
                choices: vec!["Henna".into(), "Henna".into()],
                ..Answer::default()
            },
        );
        a.insert(
            "d".into(),
            Answer {
                date: Some(date!(1990 - 05 - 02)),
                ..Answer::default()
            },
        );
        let ok = check_answers(&fields, &a, today).unwrap();
        assert_eq!(ok["al"].detail.as_deref(), Some("amônia"));
        assert_eq!(ok["ch"].choices, vec!["Henna"]);
        assert!(!ok.contains_key("obs"));
        assert_eq!(
            alerts(&fields, &ok),
            vec!["Alergia: amônia", "Pergunta ch: Henna"]
        );
        assert_eq!(answer_text(&fields[3], ok.get("d")), "02/05/1990");
        assert_eq!(answer_text(&fields[2], ok.get("obs")), "Sem resposta");
        // Opção inexistente e data absurda.
        a.insert(
            "ch".into(),
            Answer {
                choices: vec!["Botox".into()],
                ..Answer::default()
            },
        );
        assert_eq!(check_answers(&fields, &a, today).unwrap_err().field, "ch");
        a.insert("ch".into(), Answer::default());
        a.insert(
            "d".into(),
            Answer {
                date: Some(date!(1800 - 01 - 01)),
                ..Answer::default()
            },
        );
        assert_eq!(check_answers(&fields, &a, today).unwrap_err().field, "d");
        // "Não" não gera alerta e descarta o detalhe.
        a.insert(
            "d".into(),
            Answer {
                date: Some(date!(1990 - 05 - 02)),
                ..Answer::default()
            },
        );
        a.insert(
            "al".into(),
            Answer {
                yes: Some(false),
                detail: Some("x".into()),
                ..Answer::default()
            },
        );
        let ok = check_answers(&fields, &a, today).unwrap();
        assert_eq!(ok["al"].detail, None);
        assert!(alerts(&fields, &ok).is_empty());
    }

    #[test]
    fn documento_com_variaveis() {
        assert!(check_body("curto").is_err());
        assert_eq!(
            check_body("Eu, {cliente}, autorizo o {nada} a fazer isso.")
                .unwrap_err()
                .message,
            "Variável desconhecida: {nada}."
        );
        let body = check_body(
            "Eu, {cliente}, CPF {cpf}, autorizo o {salao}. Chaves {soltas e {Maiúsculas}.",
        )
        .unwrap();
        let mut v = Vars::new();
        v.insert("cliente", "Mariana Costa".into());
        v.insert("salao", "Studio Lírio".into());
        assert_eq!(missing_vars(&body, &v), vec!["cpf"]);
        assert_eq!(
            render(&body, &v),
            "Eu, Mariana Costa, CPF ________________, autorizo o Studio Lírio. Chaves {soltas e {Maiúsculas}."
        );
        assert_eq!(long_date(date!(2026 - 12 - 10)), "10 de dezembro de 2026");
        assert_eq!(fmt_doc("52998224725"), "529.982.247-25");
    }

    #[test]
    fn modelos_prontos_sao_validos() {
        for (kind, name, _, fields, body) in starter_templates() {
            check_name(name).unwrap();
            match kind {
                Kind::Anamnesis => {
                    assert_eq!(normalize_fields(&fields).unwrap().len(), fields.len())
                }
                Kind::Document => {
                    check_body(body).unwrap();
                }
            }
        }
    }

    #[test]
    fn resposta_serializa_data_iso() {
        let a = Answer {
            date: Some(date!(2026 - 01 - 05)),
            ..Answer::default()
        };
        let s = serde_json::to_string(&a).unwrap();
        assert!(s.contains("\"2026-01-05\""));
        let b: Answer = serde_json::from_str(r#"{"date":"","yes":true}"#).unwrap();
        assert_eq!(b.date, None);
        assert_eq!(b.yes, Some(true));
    }
}
