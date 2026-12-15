//! Catálogo: serviços e produtos (SV-01 a SV-08).
//!
//! Quantidades fracionadas (g, ml) são inteiros em milésimos da unidade de
//! consumo (`qty_milli`): 30 g = 30 000; 1 frasco de 1 litro = 1 000 000 ml‰.
//! Nada de ponto flutuante em quantidade ou dinheiro.

use serde::{Deserialize, Serialize};

/// Como o preço do serviço aparece para o cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceType {
    /// Preço fechado.
    Fixed,
    /// "A partir de": o valor final é definido na comanda, nunca abaixo do base.
    From,
    /// "Sob consulta": sem preço público; valor definido na comanda.
    OnRequest,
}

impl PriceType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::From => "from",
            Self::OnRequest => "on_request",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Fixed, Self::From, Self::OnRequest]
            .into_iter()
            .find(|p| p.as_str() == s)
    }
    /// Texto do preço na página pública e no agendamento online.
    #[must_use]
    pub fn public_label(self, price_cents: i64) -> String {
        match self {
            Self::Fixed => brl(price_cents),
            Self::From => format!("a partir de {}", brl(price_cents)),
            Self::OnRequest => "sob consulta".into(),
        }
    }
    /// Valor cobrado na comanda é aceitável para este tipo de preço?
    #[must_use]
    pub const fn accepts_charge(self, base_cents: i64, charged_cents: i64) -> bool {
        match self {
            Self::Fixed => true, // desconto é outra coisa, tratado na comanda
            Self::From => charged_cents >= base_cents,
            Self::OnRequest => charged_cents >= 0,
        }
    }
}

/// Formata centavos como "R$ 1.234,56".
#[must_use]
pub fn brl(cents: i64) -> String {
    let neg = cents < 0;
    let c = cents.unsigned_abs();
    let (int, frac) = (c / 100, c % 100);
    let digits = int.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    format!("{}R$ {grouped},{frac:02}", if neg { "-" } else { "" })
}

/// Unidade de consumo do produto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// Gramas.
    G,
    /// Mililitros.
    Ml,
    /// Unidades inteiras (luva, lâmina, ampola).
    Un,
}

impl Measure {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::G => "g",
            Self::Ml => "ml",
            Self::Un => "un",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::G, Self::Ml, Self::Un]
            .into_iter()
            .find(|m| m.as_str() == s.trim().to_lowercase())
    }
}

/// Regra de comissão do serviço ou produto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Commission {
    /// Pontos-base sobre a base (10 000 = 100%).
    Percent { bp: i32 },
    /// Valor fixo por execução.
    Fixed { cents: i64 },
}

impl Commission {
    /// Valor da comissão sobre `base_cents` (arredondamento meio para cima).
    #[must_use]
    pub fn amount(self, base_cents: i64) -> i64 {
        match self {
            Self::Percent { bp } => round_div(base_cents.max(0) * i64::from(bp), 10_000),
            Self::Fixed { cents } => cents,
        }
    }
}

/// Divisão inteira com arredondamento meio para cima (valores não negativos).
#[must_use]
pub const fn round_div(num: i64, den: i64) -> i64 {
    if den == 0 {
        return 0;
    }
    (num + den / 2) / den
}

/// Custo, em centavos, de consumir `qty_milli` de um produto cuja embalagem
/// custa `package_cost_cents` e contém `content_milli`.
#[must_use]
pub fn consumption_cost_cents(package_cost_cents: i64, content_milli: i64, qty_milli: i64) -> i64 {
    if content_milli <= 0 {
        return 0;
    }
    // i128 evita estouro com embalagens grandes.
    let num = i128::from(package_cost_cents) * i128::from(qty_milli);
    let den = i128::from(content_milli);
    i64::try_from((num + den / 2) / den).unwrap_or(i64::MAX)
}

/// Converte embalagens em unidade de consumo (milésimos).
#[must_use]
pub const fn packages_to_milli(packages_milli: i64, content_milli: i64) -> i64 {
    // packages_milli: 1 000 = uma embalagem.
    packages_milli.saturating_mul(content_milli) / 1000
}

/// Lê "30", "30,5", "0.75" como milésimos (30 000, 30 500, 750).
#[must_use]
pub fn parse_qty_milli(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    if s.is_empty() {
        return None;
    }
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    if frac.len() > 3
        || !int.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let int: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    let frac: i64 = format!("{frac:0<3}").parse().ok()?;
    int.checked_mul(1000)?.checked_add(frac)
}

/// Personalização do serviço por profissional (SV-02). `None` herda do serviço.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfessionalOverride {
    pub price_cents: Option<i64>,
    pub duration_min: Option<i32>,
    pub additional_cost_cents: Option<i64>,
    pub bookable_online: Option<bool>,
}

/// Valores do serviço como a agenda e a comanda usam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effective {
    pub price_cents: i64,
    pub duration_min: i32,
    pub additional_cost_cents: i64,
    pub bookable_online: bool,
}

impl Effective {
    /// Aplica a personalização. Agenda online exige o serviço e a
    /// profissional liberados.
    #[must_use]
    pub fn with(self, o: Option<&ProfessionalOverride>) -> Self {
        let Some(o) = o else { return self };
        Self {
            price_cents: o.price_cents.unwrap_or(self.price_cents),
            duration_min: o.duration_min.unwrap_or(self.duration_min),
            additional_cost_cents: o
                .additional_cost_cents
                .unwrap_or(self.additional_cost_cents),
            bookable_online: self.bookable_online && o.bookable_online.unwrap_or(true),
        }
    }
}

/// Margem de um serviço (SV-07): preço − produtos − custo adicional −
/// comissão − taxa do meio de pagamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Margin {
    pub price_cents: i64,
    pub products_cents: i64,
    pub additional_cost_cents: i64,
    pub commission_cents: i64,
    pub fee_cents: i64,
    pub margin_cents: i64,
    /// Margem sobre o preço, em pontos-base.
    pub margin_bp: i64,
}

/// Calcula a margem. `deduct_costs`: comissão incide sobre o preço menos
/// produtos e custo adicional (prática comum em química).
#[must_use]
pub fn margin(
    price_cents: i64,
    products_cents: i64,
    additional_cost_cents: i64,
    commission: Commission,
    deduct_costs: bool,
    fee_bp: i32,
) -> Margin {
    let base = if deduct_costs {
        (price_cents - products_cents - additional_cost_cents).max(0)
    } else {
        price_cents
    };
    let commission_cents = commission.amount(base);
    let fee_cents = round_div(price_cents.max(0) * i64::from(fee_bp), 10_000);
    let margin_cents =
        price_cents - products_cents - additional_cost_cents - commission_cents - fee_cents;
    let margin_bp = if price_cents > 0 {
        margin_cents * 10_000 / price_cents
    } else {
        0
    };
    Margin {
        price_cents,
        products_cents,
        additional_cost_cents,
        commission_cents,
        fee_cents,
        margin_cents,
        margin_bp,
    }
}

/// Preço mínimo para atingir `target_bp` de margem, com comissão percentual
/// sobre o preço cheio (SV-07). `None` se a meta for inalcançável.
#[must_use]
pub fn min_price_for_margin(
    costs_cents: i64,
    commission_bp: i32,
    fee_bp: i32,
    target_bp: i32,
) -> Option<i64> {
    let free = 10_000 - i64::from(commission_bp) - i64::from(fee_bp) - i64::from(target_bp);
    if free <= 0 {
        return None;
    }
    // Arredonda para cima: o preço sugerido nunca fica abaixo da meta.
    Some((costs_cents * 10_000 + free - 1) / free)
}

/// Preço mínimo sugerido (SV-07) para o serviço deixar `target_bp` de
/// margem, considerando o jeito como a comissão dele é calculada:
/// percentual sobre o preço cheio, percentual sobre o preço menos custos,
/// ou valor fixo. `None` se a meta for inalcançável.
#[must_use]
pub fn suggested_min_price(
    costs_cents: i64,
    commission: Commission,
    deducts_costs: bool,
    fee_bp: i32,
    target_bp: i32,
) -> Option<i64> {
    let start = match commission {
        Commission::Fixed { cents } => {
            min_price_for_margin(costs_cents + cents, 0, fee_bp, target_bp)
        }
        Commission::Percent { bp } if !deducts_costs => {
            min_price_for_margin(costs_cents, bp, fee_bp, target_bp)
        }
        Commission::Percent { bp } => {
            // P − C − bp·(P − C) − f·P ≥ t·P  ⇒  P ≥ C·(1 − bp) / (1 − bp − f − t)
            let keep = 10_000 - i64::from(bp);
            let free = keep - i64::from(fee_bp) - i64::from(target_bp);
            if free <= 0 || keep <= 0 {
                return None;
            }
            Some((costs_cents * keep + free - 1) / free)
        }
    }?;
    // Os arredondamentos de comissão e taxa podem tirar 1 centavo: sobe até bater.
    let meets = |p: i64| {
        let m = margin(p, costs_cents, 0, commission, deducts_costs, fee_bp);
        m.margin_cents * 10_000 >= i64::from(target_bp) * p
    };
    (start..start + 100).find(|&p| meets(p))
}

/// Ajuste de preço em massa (SV-08): percentual em pontos-base, arredondado
/// para o múltiplo de `round_to_cents` mais próximo (ex.: 100 = real cheio).
#[must_use]
pub fn adjust_price(price_cents: i64, change_bp: i32, round_to_cents: i64) -> i64 {
    let raw = round_div(price_cents * (10_000 + i64::from(change_bp)), 10_000).max(0);
    if round_to_cents <= 1 {
        return raw;
    }
    round_div(raw, round_to_cents) * round_to_cents
}

// ---- Dados fiscais (SV-06) ----

/// Erro de validação de campo fiscal, com o nome do campo.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field}: {message}")]
pub struct FiscalError {
    pub field: &'static str,
    pub message: &'static str,
}

fn digits_exact(s: &str, n: usize) -> bool {
    let d: String = s.chars().filter(char::is_ascii_digit).collect();
    d.len() == n
        && s.chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '/')
}

/// Campos fiscais do item. Todos opcionais; validados quando preenchidos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fiscal {
    /// Item da lista de serviços (LC 116), ex.: "06.01".
    pub service_code: Option<String>,
    /// Código de tributação municipal (formato livre por prefeitura).
    pub municipal_code: Option<String>,
    pub cnae: Option<String>,
    pub nbs: Option<String>,
    pub ncm: Option<String>,
    pub cest: Option<String>,
    pub cfop: Option<String>,
    /// Tributos aproximados (Lei 12.741/2012), em pontos-base.
    pub approx_tax_bp: Option<i32>,
}

impl Fiscal {
    /// Valida formatos conhecidos.
    pub fn validate(&self) -> Result<(), FiscalError> {
        let check =
            |v: &Option<String>, n: usize, field: &'static str, message: &'static str| match v {
                Some(s) if !digits_exact(s, n) => Err(FiscalError { field, message }),
                _ => Ok(()),
            };
        if let Some(s) = &self.service_code {
            let ok = s.split_once('.').is_some_and(|(a, b)| {
                (1..=2).contains(&a.len())
                    && b.len() == 2
                    && a.chars().all(|c| c.is_ascii_digit())
                    && b.chars().all(|c| c.is_ascii_digit())
            });
            if !ok {
                return Err(FiscalError {
                    field: "service_code",
                    message: "Use o item da LC 116, ex.: 06.01",
                });
            }
        }
        check(&self.cnae, 7, "cnae", "CNAE tem 7 dígitos")?;
        check(&self.nbs, 9, "nbs", "NBS tem 9 dígitos")?;
        check(&self.ncm, 8, "ncm", "NCM tem 8 dígitos")?;
        check(&self.cest, 7, "cest", "CEST tem 7 dígitos")?;
        check(&self.cfop, 4, "cfop", "CFOP tem 4 dígitos")?;
        if let Some(bp) = self.approx_tax_bp
            && !(0..=10_000).contains(&bp)
        {
            return Err(FiscalError {
                field: "approx_tax_bp",
                message: "Percentual entre 0% e 100%",
            });
        }
        Ok(())
    }

    /// Remove espaços e transforma vazio em `None`.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for v in [
            &mut self.service_code,
            &mut self.municipal_code,
            &mut self.cnae,
            &mut self.nbs,
            &mut self.ncm,
            &mut self.cest,
            &mut self.cfop,
        ] {
            *v = v
                .take()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
        }
        self
    }
}

/// Código de barras EAN-8, EAN-13 (GTIN) ou UPC-A com dígito verificador válido.
#[must_use]
pub fn valid_gtin(code: &str) -> bool {
    let d: Vec<u32> = code.chars().filter_map(|c| c.to_digit(10)).collect();
    if d.len() != code.len() || ![8, 12, 13, 14].contains(&d.len()) {
        return false;
    }
    let (body, check) = d.split_at(d.len() - 1);
    let sum: u32 = body
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &x)| if i % 2 == 0 { x * 3 } else { x })
        .sum();
    (10 - sum % 10) % 10 == check[0]
}

/// Duração válida: múltiplo de 5 minutos, de 5 min a 12 h.
#[must_use]
pub const fn valid_duration(min: i32) -> bool {
    min >= 5 && min <= 720 && min % 5 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotulo_de_preco_publico() {
        assert_eq!(PriceType::Fixed.public_label(12_000), "R$ 120,00");
        assert_eq!(
            PriceType::From.public_label(123_456),
            "a partir de R$ 1.234,56"
        );
        assert_eq!(PriceType::OnRequest.public_label(0), "sob consulta");
        assert!(!PriceType::From.accepts_charge(10_000, 9_000));
        assert!(PriceType::From.accepts_charge(10_000, 15_000));
    }

    #[test]
    fn comissao_percentual_arredonda_meio_para_cima() {
        assert_eq!(Commission::Percent { bp: 4_000 }.amount(12_345), 4_938);
        assert_eq!(Commission::Percent { bp: 3_333 }.amount(100), 33);
        assert_eq!(Commission::Fixed { cents: 2_000 }.amount(99_999), 2_000);
        assert_eq!(Commission::Percent { bp: 5_000 }.amount(-100), 0);
    }

    #[test]
    fn custo_fracionado_de_produto() {
        // Tinta de 60 g por R$ 30,00; usar 45 g custa R$ 22,50.
        assert_eq!(consumption_cost_cents(3_000, 60_000, 45_000), 2_250);
        // Oxidante de 900 ml por R$ 25,90; 90 ml = R$ 2,59.
        assert_eq!(consumption_cost_cents(2_590, 900_000, 90_000), 259);
        assert_eq!(consumption_cost_cents(1_000, 0, 10), 0);
        // 2,5 embalagens de 900 ml = 2 250 ml.
        assert_eq!(packages_to_milli(2_500, 900_000), 2_250_000);
    }

    #[test]
    fn le_quantidade_fracionada() {
        assert_eq!(parse_qty_milli("30"), Some(30_000));
        assert_eq!(parse_qty_milli("30,5"), Some(30_500));
        assert_eq!(parse_qty_milli("0.075"), Some(75));
        assert_eq!(parse_qty_milli(",5"), Some(500));
        assert_eq!(parse_qty_milli("1.0001"), None);
        assert_eq!(parse_qty_milli("-3"), None);
        assert_eq!(parse_qty_milli("abc"), None);
    }

    #[test]
    fn personalizacao_por_profissional() {
        let base = Effective {
            price_cents: 10_000,
            duration_min: 60,
            additional_cost_cents: 500,
            bookable_online: true,
        };
        let o = ProfessionalOverride {
            price_cents: Some(15_000),
            duration_min: None,
            additional_cost_cents: None,
            bookable_online: Some(false),
        };
        let e = base.with(Some(&o));
        assert_eq!(
            (e.price_cents, e.duration_min, e.bookable_online),
            (15_000, 60, false)
        );
        assert_eq!(base.with(None), base);
        // A profissional não libera online o que o serviço não libera.
        let closed = Effective {
            bookable_online: false,
            ..base
        };
        let open = ProfessionalOverride {
            bookable_online: Some(true),
            ..ProfessionalOverride::default()
        };
        assert!(!closed.with(Some(&open)).bookable_online);
    }

    #[test]
    fn margem_e_preco_minimo() {
        // Coloração R$ 200, produtos R$ 30, custo adicional R$ 10,
        // comissão 40% sobre o líquido, taxa de cartão 3%.
        let m = margin(
            20_000,
            3_000,
            1_000,
            Commission::Percent { bp: 4_000 },
            true,
            300,
        );
        assert_eq!(m.commission_cents, 6_400);
        assert_eq!(m.fee_cents, 600);
        assert_eq!(m.margin_cents, 9_000);
        assert_eq!(m.margin_bp, 4_500);
        // Sem deduzir custos a comissão é sobre o preço cheio.
        assert_eq!(
            margin(
                20_000,
                3_000,
                1_000,
                Commission::Percent { bp: 4_000 },
                false,
                0
            )
            .commission_cents,
            8_000
        );
        // Custos R$ 40, comissão 40%, taxa 3%, meta 30%: sobra 27% -> R$ 148,15.
        assert_eq!(min_price_for_margin(4_000, 4_000, 300, 3_000), Some(14_815));
        assert_eq!(min_price_for_margin(4_000, 6_000, 1_000, 3_000), None);
        // Sugestão confere com a própria conta de margem nos três jeitos de comissão.
        for (c, deduct) in [
            (Commission::Percent { bp: 4_000 }, false),
            (Commission::Percent { bp: 4_000 }, true),
            (Commission::Fixed { cents: 2_000 }, false),
        ] {
            let p = suggested_min_price(4_000, c, deduct, 300, 3_000).unwrap();
            let m = margin(p, 4_000, 0, c, deduct, 300);
            assert!(
                m.margin_bp >= 3_000,
                "{c:?} {deduct}: {p} -> {}",
                m.margin_bp
            );
            // 2% abaixo da sugestão já não bate a meta.
            let m1 = margin(p * 98 / 100, 4_000, 0, c, deduct, 300);
            assert!(m1.margin_bp < 3_000, "mínimo de verdade: {c:?}");
        }
        assert_eq!(
            suggested_min_price(4_000, Commission::Percent { bp: 4_000 }, true, 300, 3_000),
            Some(8_890)
        );
        assert_eq!(
            suggested_min_price(1, Commission::Percent { bp: 9_000 }, false, 500, 1_000),
            None
        );
    }

    #[test]
    fn reajuste_em_massa() {
        assert_eq!(adjust_price(10_000, 1_000, 1), 11_000);
        assert_eq!(adjust_price(8_990, 500, 100), 9_400); // R$ 94,40 -> R$ 94,00
        assert_eq!(adjust_price(8_990, 500, 500), 9_500);
        assert_eq!(adjust_price(5_000, -2_000, 1), 4_000);
        assert_eq!(adjust_price(100, -20_000, 1), 0);
    }

    #[test]
    fn valida_fiscal() {
        let ok = Fiscal {
            service_code: Some("06.01".into()),
            cnae: Some("9602-5/01".into()),
            nbs: Some("126021000".into()),
            ncm: Some("3305.90.00".into()),
            cfop: Some("5102".into()),
            approx_tax_bp: Some(1_345),
            ..Fiscal::default()
        };
        assert!(ok.validate().is_ok());
        let bad = Fiscal {
            ncm: Some("3305".into()),
            ..Fiscal::default()
        };
        assert_eq!(bad.validate().unwrap_err().field, "ncm");
        let bad = Fiscal {
            service_code: Some("601".into()),
            ..Fiscal::default()
        };
        assert_eq!(bad.validate().unwrap_err().field, "service_code");
        let n = Fiscal {
            cfop: Some("  ".into()),
            ..Fiscal::default()
        }
        .normalized();
        assert!(n.cfop.is_none());
    }

    #[test]
    fn gtin_com_digito_verificador() {
        assert!(valid_gtin("7891000315507"));
        assert!(valid_gtin("96385074"));
        assert!(!valid_gtin("7891000315508"));
        assert!(!valid_gtin("78910003155"));
        assert!(!valid_gtin("789100031550a"));
    }

    #[test]
    fn duracao_valida() {
        assert!(valid_duration(30));
        assert!(!valid_duration(32));
        assert!(!valid_duration(0));
        assert!(!valid_duration(725));
    }

    #[test]
    fn formata_reais() {
        assert_eq!(brl(0), "R$ 0,00");
        assert_eq!(brl(100_000_000), "R$ 1.000.000,00");
        assert_eq!(brl(-1_050), "-R$ 10,50");
    }
}
