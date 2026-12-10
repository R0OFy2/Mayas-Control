//! Conciliação (FN-08): leitura de extrato bancário (OFX ou CSV) e do
//! arquivo da maquininha (CSV), e a sugestão de qual lançamento do sistema
//! corresponde a cada linha.

use time::Date;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StatementError {
    #[error("Arquivo vazio.")]
    Empty,
    #[error("Não encontramos lançamentos no arquivo. Confira se é o extrato em OFX ou CSV.")]
    NoLines,
    #[error("Linha {0}: {1}")]
    Line(usize, String),
    #[error("Não encontramos as colunas {0} no cabeçalho do CSV.")]
    Columns(&'static str),
    #[error("Arquivo com mais de {0} linhas: divida em partes menores.")]
    TooMany(usize),
}

pub const MAX_LINES: usize = 5000;

/// Uma linha de extrato ou da maquininha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementLine {
    pub posted_on: Date,
    /// Crédito positivo, débito negativo. Na maquininha, o líquido.
    pub amount_cents: i64,
    pub description: String,
    /// FITID do OFX, ou NSU/autorização da maquininha.
    pub reference: String,
    pub gross_cents: Option<i64>,
    pub fee_cents: Option<i64>,
    pub brand: String,
    pub installment: Option<i32>,
    pub installments: Option<i32>,
}

impl StatementLine {
    fn bank(posted_on: Date, amount_cents: i64, description: String, reference: String) -> Self {
        Self {
            posted_on,
            amount_cents,
            description,
            reference,
            gross_cents: None,
            fee_cents: None,
            brand: String::new(),
            installment: None,
            installments: None,
        }
    }
}

/// OFX (SGML 1.x ou XML 2.x): lê cada `<STMTTRN>` sem depender das tags
/// fechadas, que o SGML do OFX 1 não exige.
pub fn parse_ofx(src: &str) -> Result<Vec<StatementLine>, StatementError> {
    if src.trim().is_empty() {
        return Err(StatementError::Empty);
    }
    let upper = src.to_ascii_uppercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(start) = upper[pos..].find("<STMTTRN>") {
        let begin = pos + start + "<STMTTRN>".len();
        let end = upper[begin..]
            .find("</STMTTRN>")
            .or_else(|| upper[begin..].find("<STMTTRN>"))
            .map_or(upper.len(), |e| begin + e);
        let block = &src[begin..end];
        let n = out.len() + 1;
        let amount = tag(block, "TRNAMT")
            .ok_or_else(|| StatementError::Line(n, "sem valor (TRNAMT).".into()))?;
        let amount_cents = money(&amount)
            .ok_or_else(|| StatementError::Line(n, format!("valor inválido: {amount}")))?;
        let posted = tag(block, "DTPOSTED")
            .ok_or_else(|| StatementError::Line(n, "sem data (DTPOSTED).".into()))?;
        let posted_on = ymd(&posted)
            .ok_or_else(|| StatementError::Line(n, format!("data inválida: {posted}")))?;
        let memo = tag(block, "MEMO").unwrap_or_default();
        let name = tag(block, "NAME").unwrap_or_default();
        let description = match (name.is_empty(), memo.is_empty()) {
            (false, false) if name != memo => format!("{name} · {memo}"),
            (false, _) => name,
            _ => memo,
        };
        let reference = tag(block, "FITID").unwrap_or_default();
        out.push(StatementLine::bank(
            posted_on,
            amount_cents,
            clean(&description),
            clean(&reference),
        ));
        if out.len() > MAX_LINES {
            return Err(StatementError::TooMany(MAX_LINES));
        }
        pos = end;
    }
    if out.is_empty() {
        return Err(StatementError::NoLines);
    }
    Ok(out)
}

fn tag(block: &str, name: &str) -> Option<String> {
    let upper = block.to_ascii_uppercase();
    let open = format!("<{name}>");
    let i = upper.find(&open)? + open.len();
    let rest = &block[i..];
    let end = rest.find('<').unwrap_or(rest.len());
    let v = rest[..end].trim();
    (!v.is_empty()).then(|| decode(v))
}

fn decode(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
}

fn clean(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(200).collect()
}

/// `20261205`, `20261205120000[-3:BRT]`.
fn ymd(s: &str) -> Option<Date> {
    let d = s.get(..8)?;
    if !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i32 = d[..4].parse().ok()?;
    let m: u8 = d[4..6].parse().ok()?;
    let day: u8 = d[6..8].parse().ok()?;
    Date::from_calendar_date(y, time::Month::try_from(m).ok()?, day).ok()
}

/// Valor em reais nos formatos `-1234.56`, `1.234,56`, `R$ 1.234,56`,
/// `(12,00)` (negativo) e `12,00 D` (débito).
#[must_use]
pub fn money(s: &str) -> Option<i64> {
    let mut t: String = s.trim().replace(['R', '$', ' ', '\u{a0}'], "");
    let mut neg = false;
    if t.starts_with('(') && t.ends_with(')') {
        neg = true;
        t = t[1..t.len() - 1].to_string();
    }
    let last = t.chars().last()?;
    if last == 'D' || last == 'd' {
        neg = true;
        t.pop();
    } else if last == 'C' || last == 'c' {
        t.pop();
    }
    if let Some(r) = t.strip_prefix('-') {
        neg = !neg;
        t = r.to_string();
    } else if let Some(r) = t.strip_prefix('+') {
        t = r.to_string();
    }
    // O último separador é o decimal quando tem 1 ou 2 casas depois.
    let dec = t.rfind([',', '.']).filter(|&i| {
        let after = t.len() - i - 1;
        (1..=2).contains(&after)
    });
    let (int, frac) = match dec {
        Some(i) => (t[..i].replace(['.', ','], ""), t[i + 1..].to_string()),
        None => (t.replace(['.', ','], ""), String::new()),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let reais: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    let cents: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    let v = reais.checked_mul(100)?.checked_add(cents)?;
    Some(if neg { -v } else { v })
}

/// `05/12/2026`, `5/12/26`, `2026-12-05`, `05-12-2026`.
#[must_use]
pub fn br_date(s: &str) -> Option<Date> {
    let s = s.trim();
    let s = s.split([' ', 'T']).next()?;
    let parts: Vec<&str> = s.split(['/', '-', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    let (y, m, d) = if parts[0].len() == 4 {
        (parts[0], parts[1], parts[2])
    } else {
        (parts[2], parts[1], parts[0])
    };
    let mut y: i32 = y.parse().ok()?;
    if y < 100 {
        y += 2000;
    }
    let m: u8 = m.parse().ok()?;
    let d: u8 = d.parse().ok()?;
    Date::from_calendar_date(y, time::Month::try_from(m).ok()?, d).ok()
}

/// Separa uma linha de CSV respeitando aspas.
fn fields(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|f| f.trim().to_string()).collect()
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

struct Csv {
    header: Vec<String>,
    rows: Vec<(usize, Vec<String>)>,
}

fn read_csv(src: &str) -> Result<Csv, StatementError> {
    let src = src.trim_start_matches('\u{feff}');
    let mut lines = src
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, head) = lines.next().ok_or(StatementError::Empty)?;
    let sep = [';', ',', '\t']
        .into_iter()
        .max_by_key(|s| head.matches(*s).count())
        .unwrap_or(';');
    let header = fields(head, sep).iter().map(|h| norm(h)).collect();
    let rows: Vec<_> = lines.map(|(i, l)| (i + 1, fields(l, sep))).collect();
    if rows.len() > MAX_LINES {
        return Err(StatementError::TooMany(MAX_LINES));
    }
    Ok(Csv { header, rows })
}

fn col(header: &[String], names: &[&str]) -> Option<usize> {
    header
        .iter()
        .position(|h| names.iter().any(|n| h == n))
        .or_else(|| {
            header
                .iter()
                .position(|h| names.iter().any(|n| h.contains(n)))
        })
}

/// Extrato em CSV: colunas de data, descrição e valor (ou crédito e
/// débito separados). Aceita `;` ou `,` e números no formato brasileiro.
pub fn parse_bank_csv(src: &str) -> Result<Vec<StatementLine>, StatementError> {
    let csv = read_csv(src)?;
    let h = &csv.header;
    let date = col(h, &["data", "date", "data lancamento", "dt"])
        .ok_or(StatementError::Columns("data"))?;
    let desc = col(
        h,
        &[
            "descricao",
            "historico",
            "lancamento",
            "description",
            "memo",
        ],
    );
    let amount = col(h, &["valor", "amount", "valor (r$)"]);
    let credit = col(h, &["credito", "entrada"]);
    let debit = col(h, &["debito", "saida"]);
    let reference = col(h, &["documento", "id", "fitid", "identificador", "doc"]);
    if amount.is_none() && credit.is_none() && debit.is_none() {
        return Err(StatementError::Columns("valor (ou crédito e débito)"));
    }
    let mut out = Vec::new();
    for (n, r) in &csv.rows {
        let get = |i: Option<usize>| i.and_then(|i| r.get(i)).map_or("", String::as_str);
        let d = get(Some(date));
        // Linhas de saldo e rodapé não têm data válida: pula.
        let Some(posted_on) = br_date(d) else {
            if norm(get(desc)).contains("saldo") || d.is_empty() {
                continue;
            }
            return Err(StatementError::Line(*n, format!("data inválida: {d}")));
        };
        let description = get(desc).to_string();
        if norm(&description).starts_with("saldo") {
            continue;
        }
        let v = if amount.is_some() {
            money(get(amount))
        } else {
            let c = money(get(credit)).unwrap_or(0);
            let dbt = money(get(debit)).unwrap_or(0);
            Some(c.abs() - dbt.abs())
        };
        let Some(v) = v.filter(|v| *v != 0) else {
            continue;
        };
        out.push(StatementLine::bank(
            posted_on,
            v,
            clean(&description),
            clean(get(reference)),
        ));
    }
    if out.is_empty() {
        return Err(StatementError::NoLines);
    }
    Ok(out)
}

/// Arquivo de vendas/recebíveis da maquininha em CSV: data, bruto, taxa e
/// líquido (dois dos três bastam), com bandeira, parcela e NSU se houver.
pub fn parse_acquirer_csv(src: &str) -> Result<Vec<StatementLine>, StatementError> {
    let csv = read_csv(src)?;
    let h = &csv.header;
    let date = col(
        h,
        &["data pagamento", "data de pagamento", "previsao", "data"],
    )
    .ok_or(StatementError::Columns("data"))?;
    let gross = col(h, &["valor bruto", "bruto", "valor da venda", "valor"]);
    let fee = col(h, &["taxa", "desconto", "tarifa", "mdr"]);
    let net = col(h, &["valor liquido", "liquido"]);
    let brand = col(h, &["bandeira", "brand"]);
    let inst = col(h, &["parcela", "parcelas"]);
    let nsu = col(h, &["nsu", "autorizacao", "codigo", "id"]);
    let known = [gross, fee, net].iter().filter(|c| c.is_some()).count();
    if known < 2 {
        return Err(StatementError::Columns(
            "bruto, taxa e líquido (dois deles)",
        ));
    }
    let mut out = Vec::new();
    for (n, r) in &csv.rows {
        let get = |i: Option<usize>| i.and_then(|i| r.get(i)).map_or("", String::as_str);
        let d = get(Some(date));
        let Some(posted_on) = br_date(d) else {
            if d.is_empty() || norm(d).contains("total") {
                continue;
            }
            return Err(StatementError::Line(*n, format!("data inválida: {d}")));
        };
        let g = money(get(gross)).map(i64::abs);
        let f = money(get(fee)).map(i64::abs);
        let l = money(get(net)).map(i64::abs);
        let (g, f, l) = match (g, f, l) {
            (Some(g), Some(f), Some(l)) => (g, f, l),
            (Some(g), Some(f), None) => (g, f, g - f),
            (Some(g), None, Some(l)) => (g, g - l, l),
            (None, Some(f), Some(l)) => (l + f, f, l),
            _ => return Err(StatementError::Line(*n, "valores em branco.".into())),
        };
        if g <= 0 {
            continue;
        }
        if g - f != l {
            return Err(StatementError::Line(
                *n,
                "bruto menos taxa não bate com o líquido.".into(),
            ));
        }
        let (installment, installments) = parse_installment(get(inst));
        out.push(StatementLine {
            posted_on,
            amount_cents: l,
            description: clean(format!("{} {}", get(brand), get(inst)).trim()),
            reference: clean(get(nsu)),
            gross_cents: Some(g),
            fee_cents: Some(f),
            brand: clean(get(brand)),
            installment,
            installments,
        });
    }
    if out.is_empty() {
        return Err(StatementError::NoLines);
    }
    Ok(out)
}

/// `2/6`, `2 de 6`, `1`.
fn parse_installment(s: &str) -> (Option<i32>, Option<i32>) {
    let t = norm(s).replace(" de ", "/");
    let mut p = t.split('/').map(|x| x.trim().parse::<i32>().ok());
    let a = p.next().flatten();
    let b = p.next().flatten();
    (a, b)
}

/// Lançamento do sistema candidato a uma linha do extrato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<K> {
    pub key: K,
    /// Valor com sinal (entrada positiva, saída negativa) que deve cair na
    /// conta: líquido para vendas no cartão.
    pub amount_cents: i64,
    /// Data esperada (vencimento ou baixa).
    pub on: Date,
    /// Bruto e parcela, para casar a maquininha pelo bruto.
    pub gross_cents: i64,
    pub installment: i32,
}

/// Sugere, para cada linha, o candidato de mesmo valor com a data mais
/// próxima dentro de `days` dias; cada candidato é usado uma vez.
/// Na maquininha casa pelo bruto (e parcela, se o arquivo tiver), porque a
/// taxa cobrada pode divergir da cadastrada, que é o que se quer apontar.
pub fn suggest<K: Clone + PartialEq>(
    lines: &[StatementLine],
    candidates: &[Candidate<K>],
    days: i64,
) -> Vec<Option<K>> {
    let mut used = vec![false; candidates.len()];
    // Linhas com menos opções primeiro, para não roubar o par de outra.
    let mut order: Vec<usize> = (0..lines.len()).collect();
    let fits = |l: &StatementLine, c: &Candidate<K>| -> bool {
        let close = (c.on - l.posted_on).whole_days().abs() <= days;
        let value = match l.gross_cents {
            Some(g) => g == c.gross_cents && l.installment.is_none_or(|i| i == c.installment),
            None => l.amount_cents == c.amount_cents,
        };
        close && value
    };
    let options: Vec<usize> = lines
        .iter()
        .map(|l| candidates.iter().filter(|c| fits(l, c)).count())
        .collect();
    order.sort_by_key(|&i| (options[i], lines[i].posted_on));
    let mut out = vec![None; lines.len()];
    for i in order {
        let l = &lines[i];
        let best = candidates
            .iter()
            .enumerate()
            .filter(|(k, c)| !used[*k] && fits(l, c))
            .min_by_key(|(_, c)| (c.on - l.posted_on).whole_days().abs());
        if let Some((k, c)) = best {
            used[k] = true;
            out[i] = Some(c.key.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    const OFX1: &str = "OFXHEADER:100\nDATA:OFXSGML\n<OFX><BANKMSGSRSV1><STMTTRNRS><STMTRS><BANKTRANLIST>\n<STMTTRN>\n<TRNTYPE>CREDIT\n<DTPOSTED>20261205120000[-3:BRT]\n<TRNAMT>1250.40\n<FITID>A1\n<MEMO>PIX RECEBIDO MARIA &amp; CIA\n</STMTTRN>\n<STMTTRN><TRNTYPE>DEBIT<DTPOSTED>20261206<TRNAMT>-3500.00<FITID>A2<NAME>ALUGUEL</STMTTRN>\n</BANKTRANLIST></STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>";

    #[test]
    fn le_ofx_sgml_e_xml() {
        let l = parse_ofx(OFX1).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].posted_on, date!(2026 - 12 - 05));
        assert_eq!(l[0].amount_cents, 125_040);
        assert_eq!(l[0].description, "PIX RECEBIDO MARIA & CIA");
        assert_eq!(l[0].reference, "A1");
        assert_eq!(l[1].amount_cents, -350_000);
        assert_eq!(l[1].description, "ALUGUEL");
        assert_eq!(parse_ofx("  "), Err(StatementError::Empty));
        assert_eq!(parse_ofx("<OFX></OFX>"), Err(StatementError::NoLines));
        assert!(matches!(
            parse_ofx("<STMTTRN><DTPOSTED>20261201<TRNAMT>abc</STMTTRN>"),
            Err(StatementError::Line(1, _))
        ));
    }

    #[test]
    fn valores_e_datas_brasileiros() {
        assert_eq!(money("1.234,56"), Some(123_456));
        assert_eq!(money("-1,234.56"), Some(-123_456));
        assert_eq!(money("R$ 12,5"), Some(1250));
        assert_eq!(money("(80,00)"), Some(-8000));
        assert_eq!(money("80,00 D"), Some(-8000));
        assert_eq!(money("1.000"), Some(100_000));
        assert_eq!(money("15"), Some(1500));
        assert_eq!(money("abc"), None);
        assert_eq!(money(""), None);
        assert_eq!(br_date("05/12/2026"), Some(date!(2026 - 12 - 05)));
        assert_eq!(br_date("5/1/27"), Some(date!(2027 - 01 - 05)));
        assert_eq!(br_date("2026-12-05T10:00"), Some(date!(2026 - 12 - 05)));
        assert_eq!(br_date("31/02/2026"), None);
    }

    #[test]
    fn le_csv_do_banco() {
        let csv = "Data;Histórico;Documento;Valor\n01/12/2026;SALDO ANTERIOR;;5.000,00\n02/12/2026;PIX RECEBIDO;123;350,00\n03/12/2026;\"TARIFA; PACOTE\";;-45,90\n\n";
        let l = parse_bank_csv(csv).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].amount_cents, 35_000);
        assert_eq!(l[0].reference, "123");
        assert_eq!(l[1].description, "TARIFA; PACOTE");
        assert_eq!(l[1].amount_cents, -4590);
        let two =
            "data,descricao,credito,debito\n2026-12-02,Venda,100.00,\n2026-12-03,Luz,,230.10\n";
        let l = parse_bank_csv(two).unwrap();
        assert_eq!(l[0].amount_cents, 10_000);
        assert_eq!(l[1].amount_cents, -23_010);
        assert_eq!(
            parse_bank_csv("descricao;valor\nx;1"),
            Err(StatementError::Columns("data"))
        );
        assert!(matches!(
            parse_bank_csv("data;valor\n99/99/2026;1,00"),
            Err(StatementError::Line(2, _))
        ));
    }

    #[test]
    fn le_csv_da_maquininha() {
        let csv = "Data de pagamento;Bandeira;Parcela;Valor bruto;Taxa;Valor líquido;NSU\n06/01/2027;Visa;1/2;100,00;4,50;95,50;778\n05/02/2027;Visa;2/2;100,00;4,50;95,50;778-2\n";
        let l = parse_acquirer_csv(csv).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].gross_cents, Some(10_000));
        assert_eq!(l[0].fee_cents, Some(450));
        assert_eq!(l[0].amount_cents, 9550);
        assert_eq!(l[0].installment, Some(1));
        assert_eq!(l[1].installment, Some(2));
        assert_eq!(l[0].brand, "Visa");
        let bad = "data;bruto;taxa;liquido\n06/01/2027;100,00;4,50;90,00\n";
        assert!(matches!(
            parse_acquirer_csv(bad),
            Err(StatementError::Line(2, _))
        ));
        let derived = "data;bruto;liquido\n06/01/2027;50,00;48,00\n";
        assert_eq!(parse_acquirer_csv(derived).unwrap()[0].fee_cents, Some(200));
        assert!(matches!(
            parse_acquirer_csv("data;bruto\n06/01/2027;1"),
            Err(StatementError::Columns(_))
        ));
    }

    fn c(key: u8, amount: i64, on: Date) -> Candidate<u8> {
        Candidate {
            key,
            amount_cents: amount,
            on,
            gross_cents: amount,
            installment: 1,
        }
    }

    #[test]
    fn sugere_pelo_valor_e_data_mais_proxima() {
        let lines = parse_ofx(OFX1).unwrap();
        let cands = vec![
            c(1, 125_040, date!(2026 - 12 - 01)),
            c(2, 125_040, date!(2026 - 12 - 04)),
            c(3, -350_000, date!(2026 - 12 - 20)),
        ];
        // A mais próxima ganha; aluguel fora da janela de 3 dias fica sem par.
        assert_eq!(suggest(&lines, &cands, 3), vec![Some(2), None]);
        // Cada candidato só é usado uma vez.
        let twice = vec![lines[0].clone(), lines[0].clone()];
        assert_eq!(suggest(&twice, &cands[..2], 5), vec![Some(2), Some(1)]);
    }

    #[test]
    fn maquininha_casa_pelo_bruto_e_parcela() {
        let csv = "data;parcela;bruto;taxa;liquido\n06/01/2027;2/2;100,00;5,00;95,00\n";
        let lines = parse_acquirer_csv(csv).unwrap();
        let cands = vec![
            Candidate {
                key: 'a',
                amount_cents: 9680,
                on: date!(2027 - 01 - 06),
                gross_cents: 10_000,
                installment: 1,
            },
            Candidate {
                key: 'b',
                amount_cents: 9680,
                on: date!(2027 - 01 - 07),
                gross_cents: 10_000,
                installment: 2,
            },
        ];
        assert_eq!(suggest(&lines, &cands, 3), vec![Some('b')]);
    }
}
