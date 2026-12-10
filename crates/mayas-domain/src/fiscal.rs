//! Notas fiscais (FN-11) e resultado gerencial (FN-09): regras puras, sem
//! provedor. A emissão real fica atrás de `FiscalProvider` na API (padrão
//! nacional da NFS-e primeiro, provedor intermediário para os demais
//! municípios, seção 10.3).

use serde::{Deserialize, Serialize};

use crate::br;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Regime {
    #[default]
    Simples,
    Mei,
    Presumido,
    Real,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    #[default]
    Homologation,
    Production,
}

impl Environment {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Homologation => "homologation",
            Self::Production => "production",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    /// Serviços (prefeitura / padrão nacional).
    Nfse,
    /// Produtos vendidos ao consumidor no balcão.
    Nfce,
    /// Produtos com destinatário identificado (ex.: venda a outra empresa).
    Nfe,
}

impl DocKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nfse => "nfse",
            Self::Nfce => "nfce",
            Self::Nfe => "nfe",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "nfse" => Some(Self::Nfse),
            "nfce" => Some(Self::Nfce),
            "nfe" => Some(Self::Nfe),
            _ => None,
        }
    }
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Nfse => "NFS-e",
            Self::Nfce => "NFC-e",
            Self::Nfe => "NF-e",
        }
    }
    /// Modelo no documento (55 NF-e, 65 NFC-e).
    #[must_use]
    pub const fn model(self) -> &'static str {
        match self {
            Self::Nfse => "00",
            Self::Nfce => "65",
            Self::Nfe => "55",
        }
    }
}

/// Dados fiscais do salão, em `tenants.fiscal_settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FiscalSettings {
    pub cnpj: String,
    /// Inscrição municipal (NFS-e).
    pub im: String,
    /// Inscrição estadual (NFC-e/NF-e).
    pub ie: String,
    pub regime: Regime,
    /// Alíquota do ISS em pontos-base (2% a 5%).
    pub iss_bp: i32,
    /// Item da lista de serviços (LC 116), ex.: `06.01`.
    pub service_code: String,
    /// Código IBGE do município (7 dígitos).
    pub city_code: String,
    pub nfse_series: String,
    pub nfce_series: String,
    /// Código de segurança do contribuinte da NFC-e (CSC) e seu id.
    pub csc_id: String,
    pub csc: String,
    /// Emitir sozinho ao faturar a comanda.
    pub auto_issue: bool,
    pub environment: Environment,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{1}")]
pub struct FiscalError(pub &'static str, pub String);

fn err(field: &'static str, msg: &str) -> FiscalError {
    FiscalError(field, msg.to_owned())
}

impl FiscalSettings {
    /// Normaliza e valida o que foi preenchido (campos vazios são aceitos
    /// aqui; `missing` diz o que falta para cada tipo de nota).
    pub fn normalized(mut self) -> Result<Self, FiscalError> {
        self.cnpj = br::only_digits(&self.cnpj);
        self.city_code = br::only_digits(&self.city_code);
        self.im = self.im.trim().to_owned();
        self.ie = self.ie.trim().to_owned();
        self.service_code = self.service_code.trim().to_owned();
        self.nfse_series = self.nfse_series.trim().to_owned();
        self.nfce_series = self.nfce_series.trim().to_owned();
        self.csc_id = self.csc_id.trim().to_owned();
        self.csc = self.csc.trim().to_owned();
        if !self.cnpj.is_empty() && !br::valid_cnpj(&self.cnpj) {
            return Err(err("cnpj", "CNPJ inválido."));
        }
        if !self.city_code.is_empty() && self.city_code.len() != 7 {
            return Err(err(
                "city_code",
                "Código do município tem 7 dígitos (IBGE).",
            ));
        }
        if self.iss_bp != 0 && !(200..=500).contains(&self.iss_bp) {
            return Err(err("iss_bp", "Alíquota do ISS fica entre 2% e 5%."));
        }
        if !self.service_code.is_empty()
            && !(self.service_code.len() == 5
                && self.service_code.as_bytes()[2] == b'.'
                && self.service_code.bytes().filter(u8::is_ascii_digit).count() == 4)
        {
            return Err(err(
                "service_code",
                "Item da lista de serviços no formato 06.01.",
            ));
        }
        for (f, s) in [
            ("nfse_series", &self.nfse_series),
            ("nfce_series", &self.nfce_series),
        ] {
            if !s.is_empty() && (s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit())) {
                return Err(err(f, "Série com até 3 dígitos."));
            }
        }
        Ok(self)
    }

    /// O que falta preencher para emitir este tipo de nota.
    #[must_use]
    pub fn missing(&self, kind: DocKind) -> Vec<&'static str> {
        let mut m = Vec::new();
        if self.cnpj.is_empty() {
            m.push("CNPJ");
        }
        if self.city_code.is_empty() {
            m.push("código do município");
        }
        match kind {
            DocKind::Nfse => {
                if self.im.is_empty() {
                    m.push("inscrição municipal");
                }
                if self.service_code.is_empty() {
                    m.push("item da lista de serviços");
                }
                if self.iss_bp == 0 && self.regime != Regime::Mei {
                    m.push("alíquota do ISS");
                }
            }
            DocKind::Nfce | DocKind::Nfe => {
                if self.ie.is_empty() {
                    m.push("inscrição estadual");
                }
                if kind == DocKind::Nfce && (self.csc.is_empty() || self.csc_id.is_empty()) {
                    m.push("CSC da NFC-e");
                }
            }
        }
        m
    }

    #[must_use]
    pub fn series(&self, kind: DocKind) -> String {
        let s = match kind {
            DocKind::Nfse => &self.nfse_series,
            DocKind::Nfce | DocKind::Nfe => &self.nfce_series,
        };
        if s.is_empty() { "1".into() } else { s.clone() }
    }
}

/// ISS da nota (arredonda meio centavo para cima). MEI não destaca.
#[must_use]
pub fn iss(amount_cents: i64, s: &FiscalSettings) -> i64 {
    if s.regime == Regime::Mei {
        return 0;
    }
    (amount_cents * i64::from(s.iss_bp) + 5000) / 10_000
}

/// Tomador: CPF/CNPJ é opcional na NFS-e e na NFC-e, obrigatório na NF-e.
pub fn check_taker(kind: DocKind, document: Option<&str>) -> Result<Option<String>, FiscalError> {
    let d = document.map(br::only_digits).filter(|d| !d.is_empty());
    match &d {
        Some(x) if !br::valid_cpf_or_cnpj(x) => {
            Err(err("document", "CPF ou CNPJ do cliente inválido."))
        }
        None if kind == DocKind::Nfe => Err(err(
            "document",
            "NF-e exige o CPF ou CNPJ do destinatário. Para o consumidor no balcão, use NFC-e.",
        )),
        _ => Ok(d),
    }
}

/// Chave de acesso de 44 dígitos (NF-e/NFC-e) com dígito verificador
/// módulo 11. `uf` = código IBGE do estado (2 primeiros do município).
#[must_use]
pub fn access_key(
    uf: &str,
    yymm: &str,
    cnpj: &str,
    kind: DocKind,
    series: &str,
    number: i32,
    code: u32,
) -> String {
    let body = format!(
        "{uf:0>2}{yymm:0>4}{cnpj:0>14}{}{series:0>3}{number:09}1{code:08}",
        kind.model()
    );
    format!("{body}{}", mod11(&body))
}

fn mod11(digits: &str) -> u32 {
    let mut w = 2;
    let mut sum = 0;
    for c in digits.bytes().rev() {
        sum += u32::from(c - b'0') * w;
        w = if w == 9 { 2 } else { w + 1 };
    }
    let r = sum % 11;
    if r < 2 { 0 } else { 11 - r }
}

/// Motivo do cancelamento: a SEFAZ e as prefeituras pedem 15 a 255 letras.
pub fn check_cancel_reason(reason: &str) -> Result<String, FiscalError> {
    let r = reason.trim();
    let n = r.chars().count();
    if !(15..=255).contains(&n) {
        return Err(err(
            "reason",
            "Motivo do cancelamento com 15 a 255 caracteres.",
        ));
    }
    Ok(r.to_owned())
}

// ---- DRE gerencial e ponto de equilíbrio (FN-09) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreGroup {
    Revenue,
    Deduction,
    Cost,
    Expense,
    OtherIn,
    OtherOut,
    None,
}

impl DreGroup {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "revenue" => Self::Revenue,
            "deduction" => Self::Deduction,
            "cost" => Self::Cost,
            "expense" => Self::Expense,
            "other_in" => Self::OtherIn,
            "other_out" => Self::OtherOut,
            "none" => Self::None,
            _ => return None,
        })
    }
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Revenue => "revenue",
            Self::Deduction => "deduction",
            Self::Cost => "cost",
            Self::Expense => "expense",
            Self::OtherIn => "other_in",
            Self::OtherOut => "other_out",
            Self::None => "none",
        }
    }
}

/// Soma de uma categoria no período (sempre positiva; entradas e saídas
/// vêm pela direção da categoria).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DreInput {
    pub group: DreGroup,
    pub fixed: bool,
    pub cents: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Dre {
    pub revenue_cents: i64,
    /// Taxas de cartão e outras deduções da receita.
    pub deductions_cents: i64,
    pub net_revenue_cents: i64,
    pub costs_cents: i64,
    pub gross_profit_cents: i64,
    pub fixed_expenses_cents: i64,
    pub variable_expenses_cents: i64,
    pub operating_cents: i64,
    pub other_in_cents: i64,
    pub other_out_cents: i64,
    pub result_cents: i64,
    /// Margem de contribuição sobre a receita, em pontos-base.
    pub contribution_bp: Option<i64>,
    /// Receita que paga as despesas fixas com a margem atual.
    pub breakeven_cents: Option<i64>,
    pub margin_bp: Option<i64>,
}

/// `card_fees` são as taxas de cartão das vendas, somadas às deduções.
#[must_use]
pub fn dre(rows: &[DreInput], card_fees: i64) -> Dre {
    let mut d = Dre {
        deductions_cents: card_fees,
        ..Dre::default()
    };
    for r in rows {
        match r.group {
            DreGroup::Revenue => d.revenue_cents += r.cents,
            DreGroup::Deduction => d.deductions_cents += r.cents,
            DreGroup::Cost => d.costs_cents += r.cents,
            DreGroup::Expense if r.fixed => d.fixed_expenses_cents += r.cents,
            DreGroup::Expense => d.variable_expenses_cents += r.cents,
            DreGroup::OtherIn => d.other_in_cents += r.cents,
            DreGroup::OtherOut => d.other_out_cents += r.cents,
            DreGroup::None => {}
        }
    }
    d.net_revenue_cents = d.revenue_cents - d.deductions_cents;
    d.gross_profit_cents = d.net_revenue_cents - d.costs_cents;
    d.operating_cents = d.gross_profit_cents - d.fixed_expenses_cents - d.variable_expenses_cents;
    d.result_cents = d.operating_cents + d.other_in_cents - d.other_out_cents;
    if d.revenue_cents > 0 {
        let contribution = d.net_revenue_cents - d.costs_cents - d.variable_expenses_cents;
        let bp = contribution * 10_000 / d.revenue_cents;
        d.contribution_bp = Some(bp);
        d.margin_bp = Some(d.result_cents * 10_000 / d.revenue_cents);
        if contribution > 0 {
            // Arredonda para cima: abaixo disso ainda dá prejuízo.
            let fixed = d.fixed_expenses_cents;
            d.breakeven_cents = Some((fixed * d.revenue_cents + contribution - 1) / contribution);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> FiscalSettings {
        FiscalSettings {
            cnpj: "11.222.333/0001-81".into(),
            im: "12345".into(),
            ie: "110042490114".into(),
            iss_bp: 500,
            service_code: "06.01".into(),
            city_code: "3550308".into(),
            csc_id: "1".into(),
            csc: "ABC".into(),
            ..FiscalSettings::default()
        }
        .normalized()
        .unwrap()
    }

    #[test]
    fn valida_cadastro_fiscal() {
        let s = ok();
        assert_eq!(s.cnpj, "11222333000181");
        assert!(s.missing(DocKind::Nfse).is_empty());
        assert!(s.missing(DocKind::Nfce).is_empty());
        assert_eq!(s.series(DocKind::Nfse), "1");
        let empty = FiscalSettings::default();
        assert_eq!(
            empty.missing(DocKind::Nfse),
            vec![
                "CNPJ",
                "código do município",
                "inscrição municipal",
                "item da lista de serviços",
                "alíquota do ISS"
            ]
        );
        assert!(empty.missing(DocKind::Nfce).contains(&"CSC da NFC-e"));
        let bad = |f: fn(&mut FiscalSettings)| {
            let mut s = ok();
            f(&mut s);
            s.normalized().unwrap_err().0
        };
        assert_eq!(bad(|s| s.cnpj = "11222333000180".into()), "cnpj");
        assert_eq!(bad(|s| s.iss_bp = 600), "iss_bp");
        assert_eq!(bad(|s| s.service_code = "601".into()), "service_code");
        assert_eq!(bad(|s| s.city_code = "355".into()), "city_code");
        assert_eq!(bad(|s| s.nfse_series = "A".into()), "nfse_series");
    }

    #[test]
    fn iss_e_tomador() {
        let s = ok();
        assert_eq!(iss(12_345, &s), 617);
        let mei = FiscalSettings {
            regime: Regime::Mei,
            ..s.clone()
        };
        assert_eq!(iss(12_345, &mei), 0);
        assert_eq!(check_taker(DocKind::Nfse, None), Ok(None));
        assert_eq!(
            check_taker(DocKind::Nfce, Some("529.982.247-25")),
            Ok(Some("52998224725".into()))
        );
        assert_eq!(
            check_taker(DocKind::Nfse, Some("123")).unwrap_err().0,
            "document"
        );
        assert_eq!(check_taker(DocKind::Nfe, None).unwrap_err().0, "document");
    }

    #[test]
    fn chave_de_acesso_com_digito() {
        let k = access_key(
            "35",
            "2612",
            "11222333000181",
            DocKind::Nfce,
            "1",
            42,
            12_345_678,
        );
        assert_eq!(k.len(), 44);
        assert!(k.starts_with("35261211222333000181650010000000421"));
        assert_eq!(
            k.chars().last().unwrap().to_digit(10).unwrap(),
            mod11(&k[..43])
        );
        // Pesos 2..9 da direita para a esquerda; resto 0 ou 1 dá dígito 0.
        assert_eq!(mod11("0000000000000000000000000000000000000000001"), 9);
        assert_eq!(mod11("0"), 0);
    }

    #[test]
    fn motivo_do_cancelamento() {
        assert!(check_cancel_reason("curto").is_err());
        assert_eq!(
            check_cancel_reason("  Valor lançado errado na nota  ").unwrap(),
            "Valor lançado errado na nota"
        );
    }

    #[test]
    fn dre_e_ponto_de_equilibrio() {
        let rows = vec![
            DreInput {
                group: DreGroup::Revenue,
                fixed: false,
                cents: 10_000_000,
            },
            DreInput {
                group: DreGroup::Cost,
                fixed: false,
                cents: 4_000_000,
            },
            DreInput {
                group: DreGroup::Expense,
                fixed: true,
                cents: 3_000_000,
            },
            DreInput {
                group: DreGroup::Expense,
                fixed: false,
                cents: 500_000,
            },
            DreInput {
                group: DreGroup::OtherIn,
                fixed: false,
                cents: 100_000,
            },
            DreInput {
                group: DreGroup::None,
                fixed: false,
                cents: 999_900,
            },
        ];
        let d = dre(&rows, 500_000);
        assert_eq!(d.net_revenue_cents, 9_500_000);
        assert_eq!(d.gross_profit_cents, 5_500_000);
        assert_eq!(d.operating_cents, 2_000_000);
        assert_eq!(d.result_cents, 2_100_000);
        // Margem de contribuição: (95k - 40k - 5k) / 100k = 50%.
        assert_eq!(d.contribution_bp, Some(5000));
        assert_eq!(d.breakeven_cents, Some(6_000_000));
        assert_eq!(d.margin_bp, Some(2100));
        let none = dre(&[], 0);
        assert_eq!(none.breakeven_cents, None);
        assert_eq!(none.contribution_bp, None);
    }
}
