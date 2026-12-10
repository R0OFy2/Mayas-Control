//! Contrato de parceria (CO-09, Lei 13.352/2016, que incluiu o art. 1-A
//! na Lei 12.592/2012). O texto traz as cláusulas que o § 10 do art. 1-A
//! exige; o salão revisa com o advogado ou contador e leva à homologação
//! no sindicato (§ 8). Sem I/O: dados entram, texto e validações saem.

use serde::{Deserialize, Serialize};
use time::Date;

use crate::br;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContractData {
    pub salon_name: String,
    pub salon_document: String,
    pub salon_address: String,
    pub city: String,
    pub professional_name: String,
    pub professional_document: String,
    pub professional_address: String,
    /// Serviços que a parceira presta no salão.
    pub activities: String,
    /// Cota-parte do salão (retenção) em pontos-base: 4.000 = 40%.
    pub salon_share_bp: i32,
    /// Dia do mês do repasse (1 a 28).
    pub payment_day: i32,
    #[serde(default, with = "iso_opt")]
    pub starts_on: Option<Date>,
    /// `None` = prazo indeterminado.
    #[serde(default, with = "iso_opt")]
    pub ends_on: Option<Date>,
    /// Aviso prévio para rescindir (a lei pede no mínimo 30 dias).
    pub notice_days: i32,
    pub extra_clauses: String,
}

/// Datas opcionais como "AAAA-MM-DD" (ou nulo) no JSON.
mod iso_opt {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::format_description::well_known::Iso8601;

    #[allow(clippy::ref_option)]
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
        match Option::<String>::deserialize(d)? {
            Some(s) if !s.trim().is_empty() => Date::parse(s.trim(), &Iso8601::DATE)
                .map(Some)
                .map_err(|_| serde::de::Error::custom("data inválida")),
            _ => Ok(None),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractError {
    pub field: &'static str,
    pub message: String,
}

fn err(field: &'static str, message: &str) -> ContractError {
    ContractError {
        field,
        message: message.to_owned(),
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ContractData {
    /// Limpa espaços e confere o que a lei e o contrato precisam.
    pub fn normalized(mut self) -> Result<Self, ContractError> {
        self.salon_name = clean(&self.salon_name);
        self.salon_address = clean(&self.salon_address);
        self.city = clean(&self.city);
        self.professional_name = clean(&self.professional_name);
        self.professional_address = clean(&self.professional_address);
        self.activities = clean(&self.activities);
        self.extra_clauses = self.extra_clauses.trim().to_owned();
        self.salon_document = br::only_digits(&self.salon_document);
        self.professional_document = br::only_digits(&self.professional_document);
        if self.salon_name.is_empty() {
            return Err(err(
                "salon_name",
                "Preencha a razão social do salão em Dados da empresa.",
            ));
        }
        if !br::valid_cpf_or_cnpj(&self.salon_document) {
            return Err(err(
                "salon_document",
                "CNPJ ou CPF do salão inválido. Corrija em Dados da empresa.",
            ));
        }
        if self.professional_name.chars().count() < 3 {
            return Err(err("professional_name", "Nome completo da profissional."));
        }
        if !br::valid_cpf_or_cnpj(&self.professional_document) {
            return Err(err(
                "professional_document",
                "CPF ou CNPJ (MEI) da profissional inválido.",
            ));
        }
        if self.professional_address.chars().count() < 8 {
            return Err(err("professional_address", "Endereço da profissional."));
        }
        if self.activities.chars().count() < 3 || self.activities.chars().count() > 300 {
            return Err(err(
                "activities",
                "Diga quais serviços ela presta (até 300 letras).",
            ));
        }
        if !(100..=9_900).contains(&self.salon_share_bp) {
            return Err(err(
                "salon_share_bp",
                "A cota-parte do salão fica entre 1% e 99%.",
            ));
        }
        if !(1..=28).contains(&self.payment_day) {
            return Err(err("payment_day", "Dia do repasse entre 1 e 28."));
        }
        if !(30..=180).contains(&self.notice_days) {
            return Err(err(
                "notice_days",
                "Aviso prévio de 30 a 180 dias (a lei pede no mínimo 30).",
            ));
        }
        let Some(start) = self.starts_on else {
            return Err(err("starts_on", "Informe o início da parceria."));
        };
        if let Some(end) = self.ends_on {
            if end <= start {
                return Err(err("ends_on", "O fim precisa ser depois do início."));
            }
            if (end - start).whole_days() > 366 * 5 {
                return Err(err("ends_on", "Vigência de até 5 anos. Depois, renove."));
            }
        }
        if self.extra_clauses.chars().count() > 4_000 {
            return Err(err(
                "extra_clauses",
                "Cláusulas adicionais com até 4.000 letras.",
            ));
        }
        Ok(self)
    }
}

/// CPF `000.000.000-00` ou CNPJ `00.000.000/0000-00`.
#[must_use]
pub fn fmt_document(d: &str) -> String {
    let d = br::only_digits(d);
    match d.len() {
        11 => format!("{}.{}.{}-{}", &d[0..3], &d[3..6], &d[6..9], &d[9..]),
        14 => format!(
            "{}.{}.{}/{}-{}",
            &d[0..2],
            &d[2..5],
            &d[5..8],
            &d[8..12],
            &d[12..]
        ),
        _ => d,
    }
}

fn date_long(d: Date) -> String {
    const M: [&str; 12] = [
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
    format!(
        "{} de {} de {}",
        d.day(),
        M[usize::from(u8::from(d.month())) - 1],
        d.year()
    )
}

fn pct(bp: i32) -> String {
    if bp % 100 == 0 {
        format!("{}%", bp / 100)
    } else {
        format!("{},{:02}%", bp / 100, bp % 100).replace(",0%", "%")
    }
}

fn kind(doc: &str) -> &'static str {
    if br::only_digits(doc).len() == 14 {
        "CNPJ"
    } else {
        "CPF"
    }
}

/// Texto do contrato. Parágrafos separados por linha em branco; títulos
/// de cláusula começam com "CLÁUSULA".
#[must_use]
pub fn render(c: &ContractData, number: i32, issued_on: Date) -> String {
    let start = c.starts_on.unwrap_or(issued_on);
    let prof_share = 10_000 - c.salon_share_bp;
    let term = c.ends_on.map_or_else(
        || {
            format!(
                "O contrato vale por prazo indeterminado a partir de {}.",
                date_long(start)
            )
        },
        |e| {
            format!(
                "O contrato vale de {} a {}, podendo ser renovado por novo instrumento.",
                date_long(start),
                date_long(e)
            )
        },
    );
    let mut s = String::new();
    let mut p = |t: String| {
        s.push_str(&t);
        s.push_str("\n\n");
    };
    p(format!(
        "CONTRATO DE PARCERIA Nº {number} – SALÃO-PARCEIRO E PROFISSIONAL-PARCEIRO"
    ));
    p("Lei nº 12.592/2012, art. 1º-A, incluído pela Lei nº 13.352/2016.".into());
    p(format!(
        "SALÃO-PARCEIRO: {}, inscrito no {} sob o nº {}, com sede em {}.",
        c.salon_name,
        kind(&c.salon_document),
        fmt_document(&c.salon_document),
        if c.salon_address.is_empty() {
            "endereço cadastrado no sistema".into()
        } else {
            c.salon_address.clone()
        }
    ));
    p(format!(
        "PROFISSIONAL-PARCEIRO: {}, inscrito(a) no {} sob o nº {}, residente ou estabelecido(a) em {}.",
        c.professional_name,
        kind(&c.professional_document),
        fmt_document(&c.professional_document),
        c.professional_address
    ));
    p("As partes acima firmam este contrato de parceria, que não gera vínculo de emprego nem sociedade entre elas, nos termos abaixo.".into());
    p("CLÁUSULA 1ª – OBJETO".into());
    p(format!(
        "O PROFISSIONAL-PARCEIRO prestará, nas dependências do SALÃO-PARCEIRO, os seguintes serviços: {}. O SALÃO-PARCEIRO cede o espaço, a estrutura e a agenda para esse atendimento.",
        c.activities
    ));
    p("CLÁUSULA 2ª – COTA-PARTE E RETENÇÃO".into());
    p(format!(
        "O SALÃO-PARCEIRO centraliza os pagamentos dos clientes e retém, a título de cota-parte pelo aluguel de bens móveis e utensílios, pela gestão, pelo apoio administrativo, pela recepção e pela divulgação, {} do valor de cada serviço prestado pelo PROFISSIONAL-PARCEIRO. A cota-parte do PROFISSIONAL-PARCEIRO é de {} do valor de cada serviço, e não integra a receita do SALÃO-PARCEIRO.",
        pct(c.salon_share_bp),
        pct(prof_share)
    ));
    p("Taxas de cartão, descontos concedidos e custos de produtos usados no serviço seguem as regras de comissão registradas no sistema do SALÃO-PARCEIRO, que o PROFISSIONAL-PARCEIRO pode consultar a qualquer tempo, com o cálculo de cada serviço.".into());
    p("CLÁUSULA 3ª – TRIBUTOS".into());
    p("Cabe ao SALÃO-PARCEIRO reter e recolher os tributos e as contribuições sociais e previdenciárias devidos pelo PROFISSIONAL-PARCEIRO em razão da cota-parte que lhe couber na parceria.".into());
    p("CLÁUSULA 4ª – PAGAMENTO".into());
    p(format!(
        "A cota-parte do PROFISSIONAL-PARCEIRO será paga mensalmente até o dia {} de cada mês, referente aos serviços do mês anterior, com recibo detalhado por serviço, que o PROFISSIONAL-PARCEIRO confere e assina.",
        c.payment_day
    ));
    p("CLÁUSULA 5ª – USO DO ESPAÇO E DOS BENS".into());
    p("O PROFISSIONAL-PARCEIRO pode usar os bens materiais necessários ao desempenho das atividades, bem como acessar e circular nas dependências do estabelecimento durante o horário de funcionamento, respeitadas as regras internas e a agenda acordada.".into());
    p("CLÁUSULA 6ª – RESPONSABILIDADES".into());
    p("As partes são responsáveis, cada uma em sua parte, pela manutenção e higiene de materiais e equipamentos, pelas condições de funcionamento do negócio e pelo bom atendimento dos clientes, observadas as normas sanitárias.".into());
    p("CLÁUSULA 7ª – REGULARIDADE".into());
    p("O PROFISSIONAL-PARCEIRO manterá regular a sua inscrição perante as autoridades fazendárias, podendo atuar como microempreendedor individual, microempresa ou pessoa física, conforme a legislação.".into());
    p("CLÁUSULA 8ª – VIGÊNCIA E RESCISÃO".into());
    p(format!(
        "{term} Qualquer das partes pode rescindir o contrato unilateralmente, quando não houver mais interesse na continuidade, mediante aviso prévio de no mínimo {} dias.",
        c.notice_days
    ));
    if !c.extra_clauses.is_empty() {
        p("CLÁUSULA 9ª – DISPOSIÇÕES ADICIONAIS".into());
        p(c.extra_clauses.clone());
    }
    p("HOMOLOGAÇÃO".into());
    p("Este contrato será homologado pelo sindicato da categoria profissional e laboral ou, na sua falta, pelo órgão local competente do Ministério do Trabalho, perante duas testemunhas.".into());
    p(format!(
        "{}, {}.",
        if c.city.is_empty() { "Local" } else { &c.city },
        date_long(issued_on)
    ));
    s.trim_end().to_owned()
}

/// Situação para a tela, a partir do que está gravado e de hoje.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Draft,
    Sent,
    /// Assinado, começa no futuro.
    Scheduled,
    Active,
    /// Ativo e vence em até 30 dias.
    Expiring,
    Expired,
    Terminated,
}

pub const WARN_DAYS: i64 = 30;

#[must_use]
pub fn state(status: &str, starts_on: Date, ends_on: Option<Date>, today: Date) -> State {
    match status {
        "draft" => State::Draft,
        "sent" => State::Sent,
        "terminated" => State::Terminated,
        _ => match ends_on {
            Some(e) if e < today => State::Expired,
            _ if starts_on > today => State::Scheduled,
            Some(e) if (e - today).whole_days() <= WARN_DAYS => State::Expiring,
            _ => State::Active,
        },
    }
}

/// Dois períodos se cruzam (fim aberto = sem fim).
#[must_use]
pub fn overlaps(a: (Date, Option<Date>), b: (Date, Option<Date>)) -> bool {
    let a_end = a.1.unwrap_or(Date::MAX);
    let b_end = b.1.unwrap_or(Date::MAX);
    a.0 <= b_end && b.0 <= a_end
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn ok() -> ContractData {
        ContractData {
            salon_name: "Studio Lírio Ltda".into(),
            salon_document: "11.222.333/0001-81".into(),
            salon_address: "Rua das Flores, 10 – São Paulo/SP".into(),
            city: "São Paulo".into(),
            professional_name: "Ana  Lima".into(),
            professional_document: "529.982.247-25".into(),
            professional_address: "Rua B, 200 – São Paulo/SP".into(),
            activities: "corte, escova e coloração".into(),
            salon_share_bp: 4_000,
            payment_day: 5,
            starts_on: Some(date!(2027 - 01 - 01)),
            ends_on: Some(date!(2027 - 12 - 31)),
            notice_days: 30,
            extra_clauses: String::new(),
        }
    }

    #[test]
    fn valida_o_que_a_lei_pede() {
        let c = ok().normalized().unwrap();
        assert_eq!(c.professional_name, "Ana Lima");
        assert_eq!(c.professional_document, "52998224725");
        let bad = |f: fn(&mut ContractData)| {
            let mut c = ok();
            f(&mut c);
            c.normalized().unwrap_err().field
        };
        assert_eq!(bad(|c| c.notice_days = 15), "notice_days");
        assert_eq!(bad(|c| c.salon_share_bp = 0), "salon_share_bp");
        assert_eq!(bad(|c| c.salon_share_bp = 10_000), "salon_share_bp");
        assert_eq!(
            bad(|c| c.professional_document = "123".into()),
            "professional_document"
        );
        assert_eq!(bad(|c| c.salon_document = String::new()), "salon_document");
        assert_eq!(bad(|c| c.ends_on = Some(date!(2026 - 12 - 01))), "ends_on");
        assert_eq!(bad(|c| c.payment_day = 31), "payment_day");
        assert_eq!(bad(|c| c.starts_on = None), "starts_on");
        let mut indef = ok();
        indef.ends_on = None;
        assert!(indef.normalized().is_ok());
    }

    #[test]
    fn texto_tem_as_clausulas_obrigatorias() {
        let c = ok().normalized().unwrap();
        let t = render(&c, 3, date!(2026 - 12 - 10));
        assert!(t.starts_with("CONTRATO DE PARCERIA Nº 3"));
        assert!(t.contains("retém"));
        assert!(t.contains("40% do valor de cada serviço"));
        assert!(t.contains("cota-parte do PROFISSIONAL-PARCEIRO é de 60%"));
        assert!(t.contains("reter e recolher os tributos"));
        assert!(t.contains("até o dia 5 de cada mês"));
        assert!(t.contains("acessar e circular"));
        assert!(t.contains("manutenção e higiene"));
        assert!(t.contains("autoridades fazendárias"));
        assert!(t.contains("no mínimo 30 dias"));
        assert!(t.contains("homologado pelo sindicato"));
        assert!(t.contains("529.982.247-25"));
        assert!(t.contains("11.222.333/0001-81"));
        assert!(t.contains("1 de janeiro de 2027 a 31 de dezembro de 2027"));
        assert!(t.ends_with("São Paulo, 10 de dezembro de 2026."));
        assert!(!t.contains("CLÁUSULA 9ª"));
        let mut e = c;
        e.extra_clauses = "Uniforme fornecido pelo salão.".into();
        e.ends_on = None;
        let t = render(&e, 4, date!(2026 - 12 - 10));
        assert!(t.contains("CLÁUSULA 9ª"));
        assert!(t.contains("prazo indeterminado"));
    }

    #[test]
    fn porcentagem_quebrada() {
        assert_eq!(pct(4_000), "40%");
        assert_eq!(pct(3_750), "37,50%");
        assert_eq!(pct(3_705), "37,05%");
    }

    #[test]
    fn situacao_e_sobreposicao() {
        let t = date!(2026 - 12 - 10);
        assert_eq!(
            state(
                "signed",
                date!(2026 - 01 - 01),
                Some(date!(2026 - 12 - 31)),
                t
            ),
            State::Expiring
        );
        assert_eq!(
            state(
                "signed",
                date!(2026 - 01 - 01),
                Some(date!(2027 - 06 - 30)),
                t
            ),
            State::Active
        );
        assert_eq!(
            state(
                "signed",
                date!(2026 - 01 - 01),
                Some(date!(2026 - 12 - 01)),
                t
            ),
            State::Expired
        );
        assert_eq!(
            state("signed", date!(2027 - 01 - 01), None, t),
            State::Scheduled
        );
        assert_eq!(
            state("signed", date!(2026 - 01 - 01), None, t),
            State::Active
        );
        assert_eq!(
            state("terminated", date!(2026 - 01 - 01), None, t),
            State::Terminated
        );
        assert_eq!(state("sent", date!(2026 - 01 - 01), None, t), State::Sent);
        let a = (date!(2026 - 01 - 01), Some(date!(2026 - 12 - 31)));
        assert!(overlaps(a, (date!(2026 - 12 - 31), None)));
        assert!(!overlaps(a, (date!(2027 - 01 - 01), None)));
        assert!(overlaps(
            (date!(2026 - 01 - 01), None),
            (date!(2030 - 01 - 01), None)
        ));
    }

    #[test]
    fn json_com_datas_em_texto() {
        let c = ok();
        let j = serde_json::to_value(&c).unwrap();
        assert_eq!(j["starts_on"], "2027-01-01");
        let back: ContractData = serde_json::from_value(j).unwrap();
        assert_eq!(back, c);
        let empty: ContractData = serde_json::from_str(r#"{"ends_on":""}"#).unwrap();
        assert_eq!(empty.ends_on, None);
    }

    #[test]
    fn documento_formatado() {
        assert_eq!(fmt_document("52998224725"), "529.982.247-25");
        assert_eq!(fmt_document("11222333000181"), "11.222.333/0001-81");
    }
}
