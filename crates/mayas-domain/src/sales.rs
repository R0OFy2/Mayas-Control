//! Comandas (CM-01 a CM-05): totais com descontos por item e geral,
//! cortesia, conferência dos pagamentos (troco, débito), parcelas de cartão
//! e comissão por item.

use serde::{Deserialize, Serialize};

use crate::catalog::{Commission, round_div};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Open,
    Billed,
    Cancelled,
}

impl OrderStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Billed => "billed",
            Self::Cancelled => "cancelled",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Open, Self::Billed, Self::Cancelled]
            .into_iter()
            .find(|x| x.as_str() == s)
    }
}

/// Valor de uma linha: preço unitário × quantidade (em milésimos).
#[must_use]
pub const fn line_gross(unit_price_cents: i64, qty_milli: i64) -> i64 {
    round_div(unit_price_cents * qty_milli, 1000)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub gross_cents: i64,
    pub discount_cents: i64,
    /// Cortesia ou permuta: não é cobrada, mas o valor fica registrado.
    pub courtesy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineNet {
    pub gross_cents: i64,
    pub discount_cents: i64,
    /// Parte do desconto geral que cabe à linha (proporcional).
    pub general_discount_cents: i64,
    pub courtesy_cents: i64,
    /// Valor efetivamente cobrado pela linha.
    pub net_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub subtotal_cents: i64,
    pub item_discount_cents: i64,
    pub general_discount_cents: i64,
    pub courtesy_cents: i64,
    pub total_cents: i64,
    pub lines: Vec<LineNet>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SaleError {
    #[error("O desconto do item {0} é maior que o valor dele.")]
    ItemDiscount(usize),
    #[error("O desconto geral é maior que o total da comanda.")]
    GeneralDiscount,
    #[error("Valores negativos não são aceitos.")]
    Negative,
    #[error("Pagamentos somam mais que o total. Só dinheiro pode ter troco.")]
    Overpaid,
    #[error("Falta receber {}. Adicione um pagamento ou deixe em débito para o cliente.", crate::catalog::brl(*.0))]
    Missing(i64),
    #[error("Parcelas de 1 a {0}.")]
    Installments(u8),
}

/// Distribui `amount` entre pesos, proporcionalmente, com a sobra do
/// arredondamento indo para os maiores restos. A soma bate sempre.
#[must_use]
pub fn allocate(amount: i64, weights: &[i64]) -> Vec<i64> {
    let total: i64 = weights.iter().map(|w| (*w).max(0)).sum();
    if total == 0 || amount == 0 {
        return vec![0; weights.len()];
    }
    let mut out: Vec<i64> = Vec::with_capacity(weights.len());
    let mut rest: Vec<(i128, usize)> = Vec::with_capacity(weights.len());
    for (i, w) in weights.iter().enumerate() {
        let num = i128::from(amount) * i128::from((*w).max(0));
        let q = num / i128::from(total);
        out.push(i64::try_from(q).unwrap_or(0));
        rest.push((num % i128::from(total), i));
    }
    let mut left = amount - out.iter().sum::<i64>();
    rest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in rest {
        if left <= 0 {
            break;
        }
        if weights[i] > 0 {
            out[i] += 1;
            left -= 1;
        }
    }
    out
}

/// Totais da comanda. Cortesia zera a linha; o desconto geral é rateado
/// entre as linhas cobradas (base da comissão de cada uma).
pub fn totals(lines: &[Line], general_discount_cents: i64) -> Result<Totals, SaleError> {
    totals_with(lines, general_discount_cents, &[])
}

/// Como [`totals`], com um desconto extra já repartido por linha (cupom que
/// só alcança alguns itens). `extra` vazio = sem desconto extra.
///
/// # Errors
/// Valores negativos, desconto maior que o item ou que o total.
pub fn totals_with(
    lines: &[Line],
    general_discount_cents: i64,
    extra: &[i64],
) -> Result<Totals, SaleError> {
    if general_discount_cents < 0 || extra.iter().any(|e| *e < 0) {
        return Err(SaleError::Negative);
    }
    let mut after: Vec<i64> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if l.gross_cents < 0 || l.discount_cents < 0 {
            return Err(SaleError::Negative);
        }
        if l.discount_cents > l.gross_cents {
            return Err(SaleError::ItemDiscount(i + 1));
        }
        after.push(if l.courtesy {
            0
        } else {
            l.gross_cents - l.discount_cents
        });
    }
    let chargeable: i64 = after.iter().sum();
    if general_discount_cents > chargeable {
        return Err(SaleError::GeneralDiscount);
    }
    let mut shares = allocate(general_discount_cents, &after);
    let extra_total: i64 = extra.iter().sum();
    for (i, e) in extra.iter().enumerate() {
        if let Some(s) = shares.get_mut(i) {
            *s += e;
            if *s > after[i] {
                return Err(SaleError::GeneralDiscount);
            }
        }
    }
    let general_discount_cents = general_discount_cents + extra_total;
    if general_discount_cents > chargeable {
        return Err(SaleError::GeneralDiscount);
    }
    let mut out = Totals {
        subtotal_cents: 0,
        item_discount_cents: 0,
        general_discount_cents,
        courtesy_cents: 0,
        total_cents: chargeable - general_discount_cents,
        lines: Vec::with_capacity(lines.len()),
    };
    for ((l, a), g) in lines.iter().zip(&after).zip(&shares) {
        out.subtotal_cents += l.gross_cents;
        let courtesy = if l.courtesy {
            l.gross_cents - l.discount_cents
        } else {
            0
        };
        out.courtesy_cents += courtesy;
        out.item_discount_cents += l.discount_cents;
        out.lines.push(LineNet {
            gross_cents: l.gross_cents,
            discount_cents: l.discount_cents,
            general_discount_cents: *g,
            courtesy_cents: courtesy,
            net_cents: a - g,
        });
    }
    Ok(out)
}

/// Um pagamento informado no fechamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payment {
    pub amount_cents: i64,
    /// Dinheiro aceita valor acima do devido (troco).
    pub cash: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Settlement {
    pub paid_cents: i64,
    pub change_cents: i64,
    /// Fica como débito do cliente ("pendura").
    pub debt_cents: i64,
}

/// Confere os pagamentos contra o devido (total + gorjeta).
pub fn settle(
    due_cents: i64,
    payments: &[Payment],
    allow_debt: bool,
) -> Result<Settlement, SaleError> {
    if due_cents < 0 || payments.iter().any(|p| p.amount_cents <= 0) {
        return Err(SaleError::Negative);
    }
    let sum: i64 = payments.iter().map(|p| p.amount_cents).sum();
    let cash: i64 = payments
        .iter()
        .filter(|p| p.cash)
        .map(|p| p.amount_cents)
        .sum();
    if sum > due_cents {
        let change = sum - due_cents;
        // O troco sai do dinheiro; o resto precisa caber no devido.
        if change > cash {
            return Err(SaleError::Overpaid);
        }
        return Ok(Settlement {
            paid_cents: due_cents,
            change_cents: change,
            debt_cents: 0,
        });
    }
    let missing = due_cents - sum;
    if missing > 0 && !allow_debt {
        return Err(SaleError::Missing(missing));
    }
    Ok(Settlement {
        paid_cents: sum,
        change_cents: 0,
        debt_cents: missing,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Installment {
    pub number: u8,
    pub gross_cents: i64,
    pub fee_cents: i64,
    /// Dias depois da venda em que o dinheiro cai.
    pub due_in_days: i32,
}

/// Parcelas a receber de um pagamento no cartão: valor dividido (sobra na
/// primeira), taxa proporcional e um repasse a cada 30 dias.
pub fn installments(
    gross_cents: i64,
    fee_bp: i32,
    n: u8,
    max: u8,
    settle_days: i32,
) -> Result<Vec<Installment>, SaleError> {
    if n == 0 || n > max.max(1) {
        return Err(SaleError::Installments(max.max(1)));
    }
    let each = gross_cents / i64::from(n);
    let first = gross_cents - each * (i64::from(n) - 1);
    let total_fee = round_div(gross_cents * i64::from(fee_bp), 10_000);
    let weights: Vec<i64> = (0..n).map(|k| if k == 0 { first } else { each }).collect();
    let fees = allocate(total_fee, &weights);
    Ok((0..n)
        .map(|k| Installment {
            number: k + 1,
            gross_cents: weights[usize::from(k)],
            fee_cents: fees[usize::from(k)],
            due_in_days: settle_days + 30 * i32::from(k),
        })
        .collect())
}

/// Taxa de uma forma de pagamento para `n` parcelas: a faixa mais próxima
/// abaixo (ex.: 1x 3,2%, 2-6x 4,5%, 7-12x 5,9%).
#[must_use]
pub fn fee_for(fees: &[(u8, i32)], n: u8) -> i32 {
    fees.iter()
        .filter(|(k, _)| *k <= n)
        .max_by_key(|(k, _)| *k)
        .map_or(0, |(_, bp)| *bp)
}

/// Base e valor da comissão de um item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CommissionCalc {
    pub base_cents: i64,
    pub rate_bp: i32,
    pub amount_cents: i64,
}

/// Comissão sobre o valor cobrado do item. Com "descontar custos", a base
/// perde o custo adicional e o custo dos produtos consumidos. Fixo é por
/// execução (multiplica pela quantidade).
#[must_use]
pub fn commission(
    net_cents: i64,
    rule: Commission,
    qty_milli: i64,
    deduct_cost: bool,
    cost_cents: i64,
) -> CommissionCalc {
    let base = if deduct_cost {
        (net_cents - cost_cents).max(0)
    } else {
        net_cents.max(0)
    };
    match rule {
        Commission::Percent { bp } => CommissionCalc {
            base_cents: base,
            rate_bp: bp,
            amount_cents: rule.amount(base),
        },
        Commission::Fixed { cents } => CommissionCalc {
            base_cents: base,
            rate_bp: 0,
            amount_cents: if net_cents > 0 {
                round_div(cents * qty_milli, 1000)
            } else {
                0
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(g: i64, d: i64) -> Line {
        Line {
            gross_cents: g,
            discount_cents: d,
            courtesy: false,
        }
    }

    #[test]
    fn totais_com_desconto_geral_rateado() {
        let t = totals(
            &[
                l(10_000, 0),
                l(5_000, 1_000),
                Line {
                    courtesy: true,
                    ..l(3_000, 0)
                },
            ],
            1_400,
        )
        .unwrap();
        assert_eq!(t.subtotal_cents, 18_000);
        assert_eq!(t.item_discount_cents, 1_000);
        assert_eq!(t.courtesy_cents, 3_000);
        assert_eq!(t.total_cents, 12_600);
        // 1400 rateado 10000:4000 → 1000 e 400; cortesia não recebe.
        assert_eq!(t.lines[0].general_discount_cents, 1_000);
        assert_eq!(t.lines[1].general_discount_cents, 400);
        assert_eq!(t.lines[2].general_discount_cents, 0);
        assert_eq!(
            t.lines.iter().map(|x| x.net_cents).sum::<i64>(),
            t.total_cents
        );
        assert_eq!(totals(&[l(100, 101)], 0), Err(SaleError::ItemDiscount(1)));
        assert_eq!(totals(&[l(100, 0)], 101), Err(SaleError::GeneralDiscount));
    }

    #[test]
    fn rateio_sempre_fecha_a_soma() {
        let a = allocate(100, &[1, 1, 1]);
        assert_eq!(a.iter().sum::<i64>(), 100);
        assert_eq!(a, vec![34, 33, 33]);
        assert_eq!(allocate(5, &[0, 0]), vec![0, 0]);
        assert_eq!(allocate(7, &[0, 3]), vec![0, 7]);
    }

    #[test]
    fn quantidade_fracionada() {
        assert_eq!(line_gross(4_990, 1_000), 4_990);
        assert_eq!(line_gross(4_990, 2_500), 12_475);
        assert_eq!(line_gross(333, 1_500), 500);
    }

    #[test]
    fn troco_debito_e_falta() {
        let cash = |v| Payment {
            amount_cents: v,
            cash: true,
        };
        let card = |v| Payment {
            amount_cents: v,
            cash: false,
        };
        assert_eq!(
            settle(9_000, &[cash(10_000)], false).unwrap().change_cents,
            1_000
        );
        assert_eq!(
            settle(9_000, &[card(5_000), cash(5_000)], false)
                .unwrap()
                .change_cents,
            1_000
        );
        assert_eq!(
            settle(9_000, &[card(10_000)], false),
            Err(SaleError::Overpaid)
        );
        assert_eq!(
            settle(9_000, &[card(5_000)], false),
            Err(SaleError::Missing(4_000))
        );
        assert_eq!(
            settle(9_000, &[card(5_000)], true).unwrap().debt_cents,
            4_000
        );
        assert_eq!(settle(0, &[], false).unwrap().paid_cents, 0);
        assert_eq!(settle(100, &[card(0)], false), Err(SaleError::Negative));
    }

    #[test]
    fn parcelas_e_taxas() {
        let p = installments(10_000, 450, 3, 6, 30).unwrap();
        assert_eq!(
            p.iter().map(|x| x.gross_cents).collect::<Vec<_>>(),
            vec![3_334, 3_333, 3_333]
        );
        assert_eq!(p.iter().map(|x| x.fee_cents).sum::<i64>(), 450);
        assert_eq!(p[2].due_in_days, 90);
        assert!(installments(10_000, 0, 7, 6, 30).is_err());
        let faixas = [(1, 320), (2, 450), (7, 590)];
        assert_eq!(fee_for(&faixas, 1), 320);
        assert_eq!(fee_for(&faixas, 6), 450);
        assert_eq!(fee_for(&faixas, 12), 590);
        assert_eq!(fee_for(&[], 3), 0);
    }

    #[test]
    fn comissao_por_item() {
        let c = commission(
            9_000,
            Commission::Percent { bp: 4_000 },
            1_000,
            false,
            2_000,
        );
        assert_eq!((c.base_cents, c.amount_cents), (9_000, 3_600));
        let c = commission(9_000, Commission::Percent { bp: 4_000 }, 1_000, true, 2_000);
        assert_eq!((c.base_cents, c.amount_cents), (7_000, 2_800));
        let c = commission(9_000, Commission::Fixed { cents: 1_500 }, 2_000, false, 0);
        assert_eq!(c.amount_cents, 3_000);
        // Cortesia (valor cobrado zero) não gera comissão fixa.
        assert_eq!(
            commission(0, Commission::Fixed { cents: 1_500 }, 1_000, false, 0).amount_cents,
            0
        );
    }

    #[test]
    fn cupom_so_nos_itens_alcancados() {
        let l = |g| Line {
            gross_cents: g,
            discount_cents: 0,
            courtesy: false,
        };
        // Desconto geral 30 rateado em 200/100; cupom 20 só no primeiro.
        let t = totals_with(&[l(20_000), l(10_000)], 3_000, &[2_000, 0]).unwrap();
        assert_eq!(t.general_discount_cents, 5_000);
        assert_eq!(t.total_cents, 25_000);
        assert_eq!(t.lines[0].general_discount_cents, 4_000);
        assert_eq!(t.lines[1].general_discount_cents, 1_000);
        assert!(totals_with(&[l(1_000)], 500, &[600]).is_err());
    }
}
