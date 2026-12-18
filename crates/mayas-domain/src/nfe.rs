//! Leitura do XML da NF-e de compra (ES-05): fornecedor, itens com código,
//! EAN, quantidade e valores, lotes (rastro), frete, despesas, desconto e
//! parcelas. Só lê; quem associa aos produtos é a tela.

use serde::Serialize;
use time::Date;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NfeError {
    #[error("O arquivo não é um XML válido.")]
    Xml,
    #[error("Não é o XML de uma NF-e (falta {0}).")]
    Missing(&'static str),
    #[error("Valor inválido em {0}.")]
    Number(&'static str),
    #[error("A nota não tem itens.")]
    NoItems,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NfeLot {
    pub lot: String,
    #[serde(with = "crate::nfe::date_opt")]
    pub expires_on: Option<Date>,
    pub qty_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NfeItem {
    pub index: usize,
    /// Código do produto no fornecedor (cProd).
    pub code: String,
    /// Código de barras (cEAN), quando a nota traz um válido.
    pub ean: Option<String>,
    pub name: String,
    pub ncm: String,
    /// Unidade comercial (UN, CX, FR...).
    pub unit: String,
    /// Quantidade comercial, em milésimos.
    pub qty_milli: i64,
    pub unit_price_cents: i64,
    pub total_cents: i64,
    pub discount_cents: i64,
    pub lots: Vec<NfeLot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NfeDue {
    pub number: String,
    #[serde(with = "crate::nfe::date_opt")]
    pub due_on: Option<Date>,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Nfe {
    /// Chave de acesso (44 dígitos).
    pub key: String,
    pub number: String,
    pub series: String,
    #[serde(with = "crate::nfe::date_opt")]
    pub issued_on: Option<Date>,
    pub supplier_document: String,
    pub supplier_name: String,
    pub supplier_trade_name: String,
    pub items: Vec<NfeItem>,
    pub items_cents: i64,
    pub freight_cents: i64,
    /// Seguro, outras despesas, IPI e ICMS-ST: entram no custo.
    pub other_cents: i64,
    pub discount_cents: i64,
    pub total_cents: i64,
    pub dues: Vec<NfeDue>,
}

pub(crate) mod date_opt {
    use serde::Serializer;
    use time::Date;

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
}

/// "123.45" → 12345 com `scale` casas (2 para centavos, 3 para milésimos).
fn decimal(s: &str, scale: u32, what: &'static str) -> Result<i64, NfeError> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(0);
    }
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if int.is_empty()
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(NfeError::Number(what));
    }
    let mut frac: String = frac.chars().collect();
    let keep = scale as usize;
    // Arredonda pela casa seguinte (metade para cima).
    let round_up = frac.len() > keep && frac.as_bytes()[keep] >= b'5';
    frac.truncate(keep);
    while frac.len() < keep {
        frac.push('0');
    }
    let v: i64 = format!("{int}{frac}")
        .parse()
        .map_err(|_| NfeError::Number(what))?;
    Ok(v + i64::from(round_up))
}

fn date(s: &str) -> Option<Date> {
    let s = s.get(..10)?;
    let mut p = s.split('-');
    let y: i32 = p.next()?.parse().ok()?;
    let m: u8 = p.next()?.parse().ok()?;
    let d: u8 = p.next()?.parse().ok()?;
    Date::from_calendar_date(y, time::Month::try_from(m).ok()?, d).ok()
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text<'a>(n: roxmltree::Node<'a, '_>, name: &str) -> &'a str {
    child(n, name).and_then(|c| c.text()).unwrap_or("").trim()
}

fn path<'a, 'i>(n: roxmltree::Node<'a, 'i>, names: &[&str]) -> Option<roxmltree::Node<'a, 'i>> {
    names.iter().try_fold(n, |acc, name| child(acc, name))
}

/// EAN só vale com 8, 12, 13 ou 14 dígitos ("SEM GTIN" fica de fora).
fn ean(s: &str) -> Option<String> {
    let s = s.trim();
    (matches!(s.len(), 8 | 12 | 13 | 14) && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.to_owned())
}

/// Lê a NF-e (com ou sem o envelope `nfeProc`).
///
/// # Errors
/// XML inválido, sem `infNFe`, sem itens ou com números quebrados.
pub fn parse(xml: &str) -> Result<Nfe, NfeError> {
    let opts = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(xml, opts).map_err(|_| NfeError::Xml)?;
    let inf = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "infNFe")
        .ok_or(NfeError::Missing("infNFe"))?;
    let key: String = inf
        .attribute("Id")
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if key.len() != 44 {
        return Err(NfeError::Missing("chave de acesso"));
    }
    let ide = child(inf, "ide").ok_or(NfeError::Missing("ide"))?;
    let emit = child(inf, "emit").ok_or(NfeError::Missing("emit"))?;
    let issued_on = date(text(ide, "dhEmi")).or_else(|| date(text(ide, "dEmi")));
    let supplier_document = if text(emit, "CNPJ").is_empty() {
        text(emit, "CPF")
    } else {
        text(emit, "CNPJ")
    };
    let mut items = Vec::new();
    for (i, det) in inf
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "det")
        .enumerate()
    {
        let prod = child(det, "prod").ok_or(NfeError::Missing("prod"))?;
        let lots = prod
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "rastro")
            .map(|r| {
                Ok(NfeLot {
                    lot: text(r, "nLote").chars().take(40).collect(),
                    expires_on: date(text(r, "dVal")),
                    qty_milli: decimal(text(r, "qLote"), 3, "qLote")?,
                })
            })
            .collect::<Result<Vec<_>, NfeError>>()?;
        let ean_v = ean(text(prod, "cEAN")).or_else(|| ean(text(prod, "cEANTrib")));
        items.push(NfeItem {
            index: i,
            code: text(prod, "cProd").chars().take(60).collect(),
            ean: ean_v,
            name: text(prod, "xProd").chars().take(200).collect(),
            ncm: text(prod, "NCM").to_owned(),
            unit: text(prod, "uCom").to_owned(),
            qty_milli: decimal(text(prod, "qCom"), 3, "qCom")?,
            unit_price_cents: decimal(text(prod, "vUnCom"), 2, "vUnCom")?,
            total_cents: decimal(text(prod, "vProd"), 2, "vProd")?,
            discount_cents: decimal(text(prod, "vDesc"), 2, "vDesc")?,
            lots,
        });
    }
    if items.is_empty() {
        return Err(NfeError::NoItems);
    }
    let tot = path(inf, &["total", "ICMSTot"]).ok_or(NfeError::Missing("total"))?;
    let v = |name: &'static str| decimal(text(tot, name), 2, name);
    let other_cents = v("vSeg")? + v("vOutro")? + v("vIPI")? + v("vST")?;
    let dues = match child(inf, "cobr") {
        Some(c) => c
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "dup")
            .map(|d| {
                Ok(NfeDue {
                    number: text(d, "nDup").to_owned(),
                    due_on: date(text(d, "dVenc")),
                    amount_cents: decimal(text(d, "vDup"), 2, "vDup")?,
                })
            })
            .collect::<Result<Vec<_>, NfeError>>()?,
        None => Vec::new(),
    };
    Ok(Nfe {
        key,
        number: text(ide, "nNF").to_owned(),
        series: text(ide, "serie").to_owned(),
        issued_on,
        supplier_document: supplier_document.to_owned(),
        supplier_name: text(emit, "xNome").chars().take(120).collect(),
        supplier_trade_name: text(emit, "xFant").chars().take(120).collect(),
        items_cents: v("vProd")?,
        freight_cents: v("vFrete")?,
        other_cents,
        discount_cents: v("vDesc")?,
        total_cents: v("vNF")?,
        items,
        dues,
    })
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<nfeProc xmlns="http://www.portalfiscal.inf.br/nfe" versao="4.00">
<NFe><infNFe Id="NFe35261212345678000199550010000123451000123456" versao="4.00">
<ide><cUF>35</cUF><natOp>VENDA</natOp><serie>1</serie><nNF>12345</nNF><dhEmi>2026-12-08T10:15:00-03:00</dhEmi></ide>
<emit><CNPJ>12345678000199</CNPJ><xNome>Distribuidora Beleza Pura Ltda</xNome><xFant>Beleza Pura</xFant></emit>
<det nItem="1"><prod><cProd>PD-500</cProd><cEAN>7891234567895</cEAN><xProd>PO DESCOLORANTE 500G</xProd><NCM>33059000</NCM><uCom>UN</uCom><qCom>4.0000</qCom><vUnCom>45.0000000000</vUnCom><vProd>180.00</vProd><vDesc>10.00</vDesc>
<rastro><nLote>L2026A</nLote><qLote>4.000</qLote><dFab>2026-06-01</dFab><dVal>2028-06-01</dVal></rastro></prod></det>
<det nItem="2"><prod><cProd>OX20-900</cProd><cEAN>SEM GTIN</cEAN><xProd>OX 20 VOL 900ML</xProd><NCM>33059000</NCM><uCom>CX</uCom><qCom>2.0000</qCom><vUnCom>78.9050</vUnCom><vProd>157.81</vProd></prod></det>
<total><ICMSTot><vProd>337.81</vProd><vFrete>25.00</vFrete><vSeg>0.00</vSeg><vDesc>10.00</vDesc><vIPI>5.00</vIPI><vST>0.00</vST><vOutro>2.19</vOutro><vNF>360.00</vNF></ICMSTot></total>
<cobr><dup><nDup>001</nDup><dVenc>2027-01-07</dVenc><vDup>180.00</vDup></dup><dup><nDup>002</nDup><dVenc>2027-02-06</dVenc><vDup>180.00</vDup></dup></cobr>
</infNFe></NFe></nfeProc>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_nota_completa() {
        let n = parse(SAMPLE).unwrap();
        assert_eq!(n.key, "35261212345678000199550010000123451000123456");
        assert_eq!(n.number, "12345");
        assert_eq!(n.supplier_document, "12345678000199");
        assert_eq!(n.supplier_trade_name, "Beleza Pura");
        assert_eq!(n.issued_on.unwrap().to_string(), "2026-12-08");
        assert_eq!(n.items.len(), 2);
        let a = &n.items[0];
        assert_eq!(
            (a.code.as_str(), a.ean.as_deref()),
            ("PD-500", Some("7891234567895"))
        );
        assert_eq!(
            (
                a.qty_milli,
                a.unit_price_cents,
                a.total_cents,
                a.discount_cents
            ),
            (4000, 4500, 18000, 1000)
        );
        assert_eq!(a.lots[0].lot, "L2026A");
        assert_eq!(a.lots[0].expires_on.unwrap().to_string(), "2028-06-01");
        let b = &n.items[1];
        assert_eq!(b.ean, None, "SEM GTIN não é código de barras");
        assert_eq!(b.unit_price_cents, 7891, "arredonda 78,905 para cima");
        assert_eq!(
            (
                n.freight_cents,
                n.other_cents,
                n.discount_cents,
                n.total_cents
            ),
            (2500, 719, 1000, 36000)
        );
        assert_eq!(n.dues.len(), 2);
        assert_eq!(n.dues[1].amount_cents, 18000);
    }

    #[test]
    fn recusa_o_que_nao_e_nfe() {
        assert_eq!(parse("isso não é xml"), Err(NfeError::Xml));
        assert_eq!(parse("<a/>"), Err(NfeError::Missing("infNFe")));
        let sem_itens = SAMPLE.replace(|_: char| false, "");
        let sem_itens = sem_itens.split("<det").next().unwrap().to_owned()
            + "<total><ICMSTot><vNF>0</vNF></ICMSTot></total></infNFe></NFe></nfeProc>";
        assert_eq!(parse(&sem_itens), Err(NfeError::NoItems));
        // DTD (entidades externas) é recusado.
        let dtd = format!(
            "<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]>{}",
            SAMPLE.split_once("?>").unwrap().1
        );
        assert_eq!(parse(&dtd), Err(NfeError::Xml));
        assert_eq!(decimal("1,5", 2, "x"), Err(NfeError::Number("x")));
    }
}
