//! Estoque e compras (ES-01, ES-04): rateio de frete e despesas na compra,
//! custo médio ponderado, parcelas a pagar e conversão de embalagens.

use serde::Serialize;

use crate::catalog::round_div;
use crate::sales::allocate;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StockError {
    #[error("A compra precisa de pelo menos um item.")]
    NoItems,
    #[error("Quantidade deve ser maior que zero.")]
    Qty,
    #[error("Custo não pode ser negativo.")]
    Cost,
    #[error("Frete, despesas e desconto não podem ser negativos.")]
    Extras,
    #[error("O desconto não pode passar do valor dos itens.")]
    Discount,
    #[error("As parcelas somam {got} e a compra é de {want}.")]
    Installments { got: String, want: String },
    #[error("Parcelas de 1 a 24.")]
    InstallmentCount,
    #[error("Saldo insuficiente: há {0} em estoque.")]
    Insufficient(String),
    #[error(
        "Só sobrou estoque vencido (lote {lot}, venceu em {expired}). Dê baixa como perda antes de usar."
    )]
    ExpiredLot { lot: String, expired: String },
}

/// Item da compra: quantidade de embalagens (milésimos) e custo por embalagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PurchaseLine {
    pub qty_milli: i64,
    pub unit_cost_cents: i64,
}

/// Item com o custo final (rateio incluído).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LandedLine {
    /// Quantidade × custo.
    pub items_cents: i64,
    /// Parte do frete + despesas − desconto que cabe ao item.
    pub extras_cents: i64,
    /// Total do item já com o rateio.
    pub total_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PurchaseTotals {
    pub items_cents: i64,
    pub freight_cents: i64,
    pub other_cents: i64,
    pub discount_cents: i64,
    pub total_cents: i64,
    pub lines: Vec<LandedLine>,
}

/// Soma a compra e rateia frete e despesas (somando) e desconto (tirando)
/// entre os itens, proporcional ao valor de cada um. A soma bate sempre.
///
/// # Errors
/// Sem itens, quantidade ou custo inválidos, desconto acima dos itens.
pub fn purchase(
    lines: &[PurchaseLine],
    freight_cents: i64,
    other_cents: i64,
    discount_cents: i64,
) -> Result<PurchaseTotals, StockError> {
    if lines.is_empty() {
        return Err(StockError::NoItems);
    }
    if freight_cents < 0 || other_cents < 0 || discount_cents < 0 {
        return Err(StockError::Extras);
    }
    let mut base = Vec::with_capacity(lines.len());
    for l in lines {
        if l.qty_milli <= 0 {
            return Err(StockError::Qty);
        }
        if l.unit_cost_cents < 0 {
            return Err(StockError::Cost);
        }
        base.push(round_div(l.qty_milli * l.unit_cost_cents, 1000));
    }
    let items: i64 = base.iter().sum();
    if discount_cents > items {
        return Err(StockError::Discount);
    }
    // Sem valor nos itens (brinde), o rateio vai pela quantidade.
    let weights: Vec<i64> = if items > 0 {
        base.clone()
    } else {
        lines.iter().map(|l| l.qty_milli).collect()
    };
    let add = allocate(freight_cents + other_cents, &weights);
    let sub = allocate(discount_cents, &weights);
    let out: Vec<LandedLine> = base
        .iter()
        .zip(add.iter().zip(&sub))
        .map(|(b, (a, s))| LandedLine {
            items_cents: *b,
            extras_cents: a - s,
            total_cents: b + a - s,
        })
        .collect();
    Ok(PurchaseTotals {
        items_cents: items,
        freight_cents,
        other_cents,
        discount_cents,
        total_cents: items + freight_cents + other_cents - discount_cents,
        lines: out,
    })
}

/// Custo médio ponderado por embalagem depois de uma entrada.
///
/// `stock_milli` e `in_milli` estão na unidade de consumo (g, ml, un);
/// `content_milli` é quanto cabe numa embalagem. Com saldo zerado ou
/// negativo, vale o custo da entrada.
#[must_use]
pub fn average_cost(
    stock_milli: i64,
    cost_cents: i64,
    content_milli: i64,
    in_milli: i64,
    in_total_cents: i64,
) -> i64 {
    if in_milli <= 0 || content_milli <= 0 {
        return cost_cents;
    }
    let in_cost = round_div(in_total_cents * content_milli, in_milli);
    if stock_milli <= 0 {
        return in_cost;
    }
    let value = i128::from(stock_milli) * i128::from(cost_cents) / i128::from(content_milli)
        + i128::from(in_total_cents);
    let qty = i128::from(stock_milli) + i128::from(in_milli);
    let num = value * i128::from(content_milli);
    i64::try_from((num + qty / 2) / qty).unwrap_or(cost_cents)
}

/// Embalagens (milésimos) → unidade de consumo (milésimos).
#[must_use]
pub fn to_consumption(packages_milli: i64, content_milli: i64) -> i64 {
    round_div(packages_milli * content_milli, 1000)
}

/// Uma parcela a pagar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Due {
    pub days: i64,
    pub amount_cents: i64,
}

/// Divide o total em `n` parcelas a cada `interval` dias a partir de
/// `first_in` dias; os centavos que sobram vão para a primeira.
///
/// # Errors
/// `n` fora de 1 a 24.
pub fn split(
    total_cents: i64,
    n: u8,
    first_in: i64,
    interval: i64,
) -> Result<Vec<Due>, StockError> {
    if n == 0 || n > 24 {
        return Err(StockError::InstallmentCount);
    }
    let parts = allocate(total_cents, &vec![1; usize::from(n)]);
    Ok(parts
        .into_iter()
        .enumerate()
        .map(|(i, amount_cents)| Due {
            days: first_in + interval * i64::try_from(i).unwrap_or(0),
            amount_cents,
        })
        .collect())
}

/// Confere parcelas informadas à mão.
///
/// # Errors
/// Soma diferente do total, ou quantidade fora de 1 a 24.
pub fn check_dues(total_cents: i64, amounts: &[i64]) -> Result<(), StockError> {
    if amounts.is_empty() || amounts.len() > 24 {
        return Err(StockError::InstallmentCount);
    }
    if amounts.iter().any(|a| *a <= 0) {
        return Err(StockError::Qty);
    }
    let got: i64 = amounts.iter().sum();
    if got != total_cents {
        return Err(StockError::Installments {
            got: crate::catalog::brl(got),
            want: crate::catalog::brl(total_cents),
        });
    }
    Ok(())
}

/// Ajuste por contagem: quanto lançar para o saldo virar `counted`.
#[must_use]
pub const fn count_delta(balance_milli: i64, counted_milli: i64) -> i64 {
    counted_milli - balance_milli
}

/// Saída manual (perda, transferência) só com saldo suficiente.
///
/// # Errors
/// Saldo menor que a saída.
pub fn check_out(balance_milli: i64, out_milli: i64, measure: &str) -> Result<(), StockError> {
    if out_milli <= 0 {
        return Err(StockError::Qty);
    }
    if out_milli > balance_milli {
        return Err(StockError::Insufficient(qty_label(balance_milli, measure)));
    }
    Ok(())
}

/// "1,5 kg", "250 ml", "3 un".
#[must_use]
pub fn qty_label(milli: i64, measure: &str) -> String {
    let (v, unit) = match measure {
        "g" if milli.abs() >= 1_000_000 => (milli as f64 / 1_000_000.0, "kg"),
        "ml" if milli.abs() >= 1_000_000 => (milli as f64 / 1_000_000.0, "l"),
        "g" => (milli as f64 / 1000.0, "g"),
        "ml" => (milli as f64 / 1000.0, "ml"),
        _ => (milli as f64 / 1000.0, "un"),
    };
    let s = format!("{v:.3}");
    let s = s
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",");
    format!("{s} {unit}")
}

// ---- Lotes e validades (ES-02) ----

/// Saldo de um lote numa unidade. Lote vazio sem validade = estoque sem
/// controle de lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LotQty {
    pub lot: String,
    pub expires_on: Option<time::Date>,
    pub qty_milli: i64,
}

impl LotQty {
    #[must_use]
    pub fn tracked(&self) -> bool {
        !self.lot.is_empty() || self.expires_on.is_some()
    }
    #[must_use]
    pub fn expired(&self, today: time::Date) -> bool {
        self.expires_on.is_some_and(|d| d < today)
    }
}

/// Parte da saída tirada de um lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LotTake {
    pub lot: String,
    pub expires_on: Option<time::Date>,
    pub qty_milli: i64,
}

fn br_date(d: time::Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

/// Reparte uma saída entre os lotes: primeiro o que vence antes (FEFO).
/// Lote vencido não sai em venda nem em consumo; perda e contagem
/// (`allow_expired`) começam justamente por ele. O que sobrar sai do
/// estoque sem lote (que pode ficar negativo, como na V1), exceto quando o
/// único saldo restante é de lote vencido.
///
/// # Errors
/// [`StockError::ExpiredLot`] quando só resta lote vencido.
pub fn allocate_lots(
    lots: &[LotQty],
    out_milli: i64,
    today: time::Date,
    allow_expired: bool,
) -> Result<Vec<LotTake>, StockError> {
    if out_milli <= 0 {
        return Err(StockError::Qty);
    }
    let mut usable: Vec<&LotQty> = lots
        .iter()
        .filter(|l| l.tracked() && l.qty_milli > 0 && (allow_expired || !l.expired(today)))
        .collect();
    usable.sort_by(|a, b| {
        let ka = (a.expires_on.is_none(), a.expires_on, &a.lot);
        let kb = (b.expires_on.is_none(), b.expires_on, &b.lot);
        ka.cmp(&kb)
    });
    let mut left = out_milli;
    let mut out = Vec::new();
    for l in usable {
        if left == 0 {
            break;
        }
        let take = left.min(l.qty_milli);
        out.push(LotTake {
            lot: l.lot.clone(),
            expires_on: l.expires_on,
            qty_milli: take,
        });
        left -= take;
    }
    if left > 0 {
        let loose: i64 = lots
            .iter()
            .filter(|l| !l.tracked())
            .map(|l| l.qty_milli)
            .sum();
        if !allow_expired
            && left > loose.max(0)
            && let Some(e) = lots
                .iter()
                .filter(|l| l.qty_milli > 0 && l.expired(today))
                .min_by_key(|l| l.expires_on)
        {
            return Err(StockError::ExpiredLot {
                lot: if e.lot.is_empty() {
                    "sem número".into()
                } else {
                    e.lot.clone()
                },
                expired: e.expires_on.map(br_date).unwrap_or_default(),
            });
        }
        out.push(LotTake {
            lot: String::new(),
            expires_on: None,
            qty_milli: left,
        });
    }
    Ok(out)
}

/// Situação da validade para a tela e os avisos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpiryState {
    Expired,
    Soon,
    Ok,
}

/// Vencido, vence em até `warn_days` dias, ou em dia.
#[must_use]
pub fn expiry_state(expires_on: time::Date, today: time::Date, warn_days: i64) -> ExpiryState {
    let days = (expires_on - today).whole_days();
    if days < 0 {
        ExpiryState::Expired
    } else if days <= warn_days {
        ExpiryState::Soon
    } else {
        ExpiryState::Ok
    }
}

// ---- Pedidos de produto (ES-03) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Open,
    Picked,
    Done,
    Cancelled,
}

impl RequestStatus {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "open" => Self::Open,
            "picked" => Self::Picked,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Picked => "picked",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
    /// Aberto → separado → entregue; cancela enquanto não foi entregue.
    #[must_use]
    pub const fn can_go(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Open, Self::Picked | Self::Done | Self::Cancelled)
                | (Self::Picked, Self::Done | Self::Cancelled | Self::Open)
        )
    }
}

// ---- Inventário (ES-06) ----

/// Motivo obrigatório para diferença na contagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CountReason {
    Loss,
    Expired,
    UnrecordedUse,
    EntryError,
    Other,
}

impl CountReason {
    pub const ALL: [Self; 5] = [
        Self::Loss,
        Self::Expired,
        Self::UnrecordedUse,
        Self::EntryError,
        Self::Other,
    ];
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loss => "loss",
            Self::Expired => "expired",
            Self::UnrecordedUse => "unrecorded_use",
            Self::EntryError => "entry_error",
            Self::Other => "other",
        }
    }
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Loss => "Perda ou quebra",
            Self::Expired => "Vencido",
            Self::UnrecordedUse => "Uso não registrado",
            Self::EntryError => "Erro de lançamento",
            Self::Other => "Outro",
        }
    }
}

/// Item contado precisa de motivo quando há diferença; "outro" pede texto.
///
/// # Errors
/// Mensagem para a tela.
pub fn check_count_reason(
    expected_milli: i64,
    counted_milli: i64,
    reason: Option<CountReason>,
    notes: &str,
) -> Result<(), &'static str> {
    if counted_milli < 0 {
        return Err("A contagem não pode ser negativa.");
    }
    if expected_milli == counted_milli {
        return Ok(());
    }
    match reason {
        None => Err("Diga o motivo da diferença."),
        Some(CountReason::Other) if notes.trim().is_empty() => Err("Descreva o motivo."),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(q: i64, c: i64) -> PurchaseLine {
        PurchaseLine {
            qty_milli: q,
            unit_cost_cents: c,
        }
    }

    #[test]
    fn rateio_de_frete_despesa_e_desconto_fecha() {
        // 3 × 10,00 + 1 × 70,00 = 100,00; frete 10,00, taxa 1,00, desconto 5,00.
        let t = purchase(&[l(3000, 1000), l(1000, 7000)], 1000, 100, 500).unwrap();
        assert_eq!(t.items_cents, 10_000);
        assert_eq!(t.total_cents, 10_600);
        assert_eq!(t.lines[0].extras_cents, 180);
        assert_eq!(t.lines[1].extras_cents, 420);
        assert_eq!(
            t.lines.iter().map(|x| x.total_cents).sum::<i64>(),
            t.total_cents
        );
        // Centavos que não dividem certo fecham pelo maior resto.
        let t = purchase(&[l(1000, 100), l(1000, 100), l(1000, 100)], 100, 0, 0).unwrap();
        assert_eq!(t.lines.iter().map(|x| x.extras_cents).sum::<i64>(), 100);
    }

    #[test]
    fn validacoes_da_compra() {
        assert_eq!(purchase(&[], 0, 0, 0), Err(StockError::NoItems));
        assert_eq!(purchase(&[l(0, 10)], 0, 0, 0), Err(StockError::Qty));
        assert_eq!(
            purchase(&[l(1000, 10)], 0, 0, 11),
            Err(StockError::Discount)
        );
        assert_eq!(purchase(&[l(1000, 10)], -1, 0, 0), Err(StockError::Extras));
        // Brinde: sem valor, frete vai pela quantidade.
        let t = purchase(&[l(1000, 0), l(3000, 0)], 400, 0, 0).unwrap();
        assert_eq!(t.lines[1].total_cents, 300);
    }

    #[test]
    fn custo_medio_ponderado() {
        // Embalagem de 300 ml. Há 600 ml a 20,00 (40,00 em estoque); entram
        // 900 ml por 75,00. Valor 115,00 em 1500 ml = 23,00 a embalagem.
        assert_eq!(average_cost(600_000, 2000, 300_000, 900_000, 7500), 2300);
        // Sem saldo, vale o custo da entrada.
        assert_eq!(average_cost(0, 2000, 300_000, 600_000, 5000), 2500);
        assert_eq!(average_cost(-1000, 2000, 300_000, 300_000, 1800), 1800);
        assert_eq!(average_cost(600_000, 2000, 300_000, 0, 0), 2000);
    }

    #[test]
    fn parcelas_e_conversoes() {
        let d = split(10_000, 3, 30, 30).unwrap();
        assert_eq!(
            d.iter().map(|x| x.amount_cents).collect::<Vec<_>>(),
            [3334, 3333, 3333]
        );
        assert_eq!(d.iter().map(|x| x.days).collect::<Vec<_>>(), [30, 60, 90]);
        assert!(split(1, 0, 0, 30).is_err());
        assert!(check_dues(100, &[50, 50]).is_ok());
        assert!(matches!(
            check_dues(100, &[50, 40]),
            Err(StockError::Installments { .. })
        ));
        assert_eq!(to_consumption(2500, 300_000), 750_000);
        assert_eq!(count_delta(750_000, 700_000), -50_000);
        assert!(check_out(10_000, 20_000, "ml").is_err());
        assert_eq!(qty_label(1_500_000, "g"), "1,5 kg");
        assert_eq!(qty_label(250_000, "ml"), "250 ml");
        assert_eq!(qty_label(3000, "un"), "3 un");
    }

    fn d(y: i32, m: u8, day: u8) -> time::Date {
        time::Date::from_calendar_date(y, time::Month::try_from(m).unwrap(), day).unwrap()
    }
    fn lot(l: &str, exp: Option<time::Date>, q: i64) -> LotQty {
        LotQty {
            lot: l.into(),
            expires_on: exp,
            qty_milli: q,
        }
    }

    #[test]
    fn saida_pelo_lote_que_vence_antes() {
        let today = d(2026, 12, 10);
        let lots = [
            lot("B", Some(d(2027, 6, 1)), 5000),
            lot("A", Some(d(2027, 1, 1)), 2000),
            lot("", None, 1000),
        ];
        let t = allocate_lots(&lots, 3000, today, false).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].lot.as_str(), t[0].qty_milli), ("A", 2000));
        assert_eq!((t[1].lot.as_str(), t[1].qty_milli), ("B", 1000));
        // Passa de todos os lotes: o resto sai do estoque sem lote.
        let t = allocate_lots(&lots, 9000, today, false).unwrap();
        assert_eq!(t.last().unwrap().lot, "");
        assert_eq!(t.last().unwrap().qty_milli, 2000);
    }

    #[test]
    fn lote_vencido_bloqueia_venda_mas_nao_perda() {
        let today = d(2026, 12, 10);
        let lots = [
            lot("V1", Some(d(2026, 11, 30)), 3000),
            lot("OK", Some(d(2027, 3, 1)), 1000),
        ];
        // 1 un boa sai; a segunda só teria o vencido.
        assert_eq!(
            allocate_lots(&lots, 1000, today, false).unwrap()[0].lot,
            "OK"
        );
        let e = allocate_lots(&lots, 2000, today, false).unwrap_err();
        assert!(
            matches!(e, StockError::ExpiredLot { ref lot, ref expired } if lot == "V1" && expired == "30/11/2026")
        );
        assert!(e.to_string().contains("perda"));
        // Perda começa pelo vencido.
        let t = allocate_lots(&lots, 3000, today, true).unwrap();
        assert_eq!((t[0].lot.as_str(), t[0].qty_milli), ("V1", 3000));
        // Sem lote nenhum, segue como antes (pode negativar).
        assert_eq!(
            allocate_lots(&[], 500, today, false).unwrap()[0].qty_milli,
            500
        );
        // Vence hoje ainda vale.
        assert!(allocate_lots(&[lot("H", Some(today), 1000)], 1000, today, false).is_ok());
    }

    #[test]
    fn situacao_da_validade() {
        let today = d(2026, 12, 10);
        assert_eq!(
            expiry_state(d(2026, 12, 9), today, 30),
            ExpiryState::Expired
        );
        assert_eq!(expiry_state(d(2027, 1, 5), today, 30), ExpiryState::Soon);
        assert_eq!(expiry_state(d(2027, 3, 1), today, 30), ExpiryState::Ok);
    }

    #[test]
    fn pedido_de_produto_segue_o_fluxo() {
        use RequestStatus::*;
        assert!(Open.can_go(Picked));
        assert!(Picked.can_go(Done));
        assert!(Open.can_go(Cancelled));
        assert!(!Done.can_go(Cancelled));
        assert!(!Cancelled.can_go(Open));
        assert_eq!(RequestStatus::parse("picked"), Some(Picked));
    }

    #[test]
    fn contagem_com_diferenca_pede_motivo() {
        assert!(check_count_reason(5000, 5000, None, "").is_ok());
        assert!(check_count_reason(5000, 4000, None, "").is_err());
        assert!(check_count_reason(5000, 4000, Some(CountReason::Loss), "").is_ok());
        assert!(check_count_reason(5000, 4000, Some(CountReason::Other), " ").is_err());
        assert!(check_count_reason(5000, -1, None, "").is_err());
        assert_eq!(
            CountReason::parse("unrecorded_use").unwrap().label(),
            "Uso não registrado"
        );
    }
}
