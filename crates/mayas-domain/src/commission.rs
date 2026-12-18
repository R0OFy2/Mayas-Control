//! Comissões (CO-02 a CO-05): regras do salão e da profissional, cálculo
//! explicado linha a linha e fechamento com vales e bonificações.

use serde::{Deserialize, Serialize};

use crate::catalog::{Commission, brl, round_div};

/// Data que define o mês da comissão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Data em que a comanda foi faturada.
    #[default]
    Billing,
    /// Data em que o dinheiro entra (última parcela do cartão).
    Receipt,
}

/// Regras de comissão do salão (CO-02). Os campos de [`Overrides`] trocam
/// cada regra para uma profissional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub basis: Basis,
    /// Desconta da base a parte da taxa da maquininha que cabe ao item.
    pub deduct_card_fees: bool,
    /// Desconto no item e desconto geral reduzem a base.
    pub discount_reduces_base: bool,
    /// Desconta o custo adicional do serviço, mesmo que o serviço não peça.
    pub deduct_additional_cost: bool,
    /// Desconta o custo dos produtos consumidos, mesmo que o serviço não peça.
    pub deduct_products: bool,
    /// Cortesia e permuta pagam comissão sobre o preço de tabela.
    pub courtesy_pays: bool,
    /// Taxa administrativa do salão, em pontos-base, tirada da base.
    pub admin_fee_bp: i32,
    /// Comissão do auxiliar, em pontos-base sobre o líquido do item.
    pub assistant_bp: i32,
    /// A comissão do auxiliar sai da comissão da profissional.
    pub assistant_from_professional: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            basis: Basis::Billing,
            deduct_card_fees: false,
            discount_reduces_base: true,
            deduct_additional_cost: false,
            deduct_products: false,
            courtesy_pays: false,
            admin_fee_bp: 0,
            assistant_bp: 1_000,
            assistant_from_professional: false,
        }
    }
}

/// Regras próprias de uma profissional; `None` herda do salão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Overrides {
    pub basis: Option<Basis>,
    pub deduct_card_fees: Option<bool>,
    pub discount_reduces_base: Option<bool>,
    pub deduct_additional_cost: Option<bool>,
    pub deduct_products: Option<bool>,
    pub courtesy_pays: Option<bool>,
    pub admin_fee_bp: Option<i32>,
    pub assistant_bp: Option<i32>,
    pub assistant_from_professional: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RulesError {
    #[error("A taxa administrativa vai de 0% a 100%.")]
    AdminFee,
    #[error("A comissão do auxiliar vai de 0% a 100%.")]
    Assistant,
}

impl Rules {
    /// Regras efetivas de uma profissional.
    #[must_use]
    pub fn with(self, o: &Overrides) -> Self {
        Self {
            basis: o.basis.unwrap_or(self.basis),
            deduct_card_fees: o.deduct_card_fees.unwrap_or(self.deduct_card_fees),
            discount_reduces_base: o
                .discount_reduces_base
                .unwrap_or(self.discount_reduces_base),
            deduct_additional_cost: o
                .deduct_additional_cost
                .unwrap_or(self.deduct_additional_cost),
            deduct_products: o.deduct_products.unwrap_or(self.deduct_products),
            courtesy_pays: o.courtesy_pays.unwrap_or(self.courtesy_pays),
            admin_fee_bp: o.admin_fee_bp.unwrap_or(self.admin_fee_bp),
            assistant_bp: o.assistant_bp.unwrap_or(self.assistant_bp),
            assistant_from_professional: o
                .assistant_from_professional
                .unwrap_or(self.assistant_from_professional),
        }
    }

    /// Confere faixas.
    ///
    /// # Errors
    /// Taxa administrativa ou do auxiliar fora de 0 a 100%.
    pub const fn validate(&self) -> Result<(), RulesError> {
        if self.admin_fee_bp < 0 || self.admin_fee_bp > 10_000 {
            return Err(RulesError::AdminFee);
        }
        if self.assistant_bp < 0 || self.assistant_bp > 10_000 {
            return Err(RulesError::Assistant);
        }
        Ok(())
    }
}

impl Overrides {
    /// # Errors
    /// Mesmas faixas de [`Rules::validate`].
    pub fn validate(&self) -> Result<(), RulesError> {
        if self
            .admin_fee_bp
            .is_some_and(|v| !(0..=10_000).contains(&v))
        {
            return Err(RulesError::AdminFee);
        }
        if self
            .assistant_bp
            .is_some_and(|v| !(0..=10_000).contains(&v))
        {
            return Err(RulesError::Assistant);
        }
        Ok(())
    }
}

/// O que se sabe de um item na hora de calcular.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Item {
    /// Preço × quantidade, antes de descontos.
    pub gross_cents: i64,
    pub item_discount_cents: i64,
    pub general_discount_cents: i64,
    pub courtesy: bool,
    pub qty_milli: i64,
    /// Custo adicional do serviço (já multiplicado pela quantidade).
    pub additional_cost_cents: i64,
    /// Custo dos produtos consumidos (já multiplicado pela quantidade).
    pub products_cost_cents: i64,
    /// Parte da taxa da maquininha que cabe ao item.
    pub fee_share_cents: i64,
    /// O serviço pede para descontar custos (cadastro do serviço).
    pub service_deducts_cost: bool,
}

/// Uma linha da explicação: rótulo e valor com sinal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub label: String,
    pub cents: i64,
}

/// Resultado do cálculo com a explicação (CO-04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakdown {
    pub steps: Vec<Step>,
    pub base_cents: i64,
    pub rate_bp: i32,
    pub amount_cents: i64,
}

fn pct(bp: i32) -> String {
    let whole = bp / 100;
    let frac = bp % 100;
    if frac == 0 {
        format!("{whole}%")
    } else {
        let f = format!("{frac:02}");
        format!("{whole},{}%", f.trim_end_matches('0'))
    }
}

fn step(steps: &mut Vec<Step>, label: impl Into<String>, cents: i64) {
    if cents != 0 {
        steps.push(Step {
            label: label.into(),
            cents,
        });
    }
}

/// Comissão da profissional sobre um item.
#[must_use]
pub fn item(it: &Item, rule: Commission, rules: &Rules) -> Breakdown {
    let mut steps = vec![Step {
        label: "Valor do item".into(),
        cents: it.gross_cents,
    }];
    let mut base = it.gross_cents;
    if it.courtesy && !rules.courtesy_pays {
        steps.push(Step {
            label: "Cortesia ou permuta: não gera comissão".into(),
            cents: -base,
        });
        return Breakdown {
            steps,
            base_cents: 0,
            rate_bp: 0,
            amount_cents: 0,
        };
    }
    if it.courtesy {
        steps[0].label = "Cortesia ou permuta: comissão sobre o preço de tabela".into();
    } else if rules.discount_reduces_base {
        step(&mut steps, "Desconto no item", -it.item_discount_cents);
        step(
            &mut steps,
            "Desconto geral (rateado)",
            -it.general_discount_cents,
        );
        base -= it.item_discount_cents + it.general_discount_cents;
    }
    if rules.deduct_card_fees && !it.courtesy {
        step(
            &mut steps,
            "Taxa da maquininha (parte do item)",
            -it.fee_share_cents,
        );
        base -= it.fee_share_cents;
    }
    if it.service_deducts_cost || rules.deduct_additional_cost {
        step(&mut steps, "Custo adicional", -it.additional_cost_cents);
        base -= it.additional_cost_cents;
    }
    if it.service_deducts_cost || rules.deduct_products {
        step(&mut steps, "Produtos consumidos", -it.products_cost_cents);
        base -= it.products_cost_cents;
    }
    base = base.max(0);
    if rules.admin_fee_bp > 0 {
        let fee = round_div(base * i64::from(rules.admin_fee_bp), 10_000);
        step(
            &mut steps,
            format!("Taxa administrativa ({})", pct(rules.admin_fee_bp)),
            -fee,
        );
        base -= fee;
    }
    steps.push(Step {
        label: "Base da comissão".into(),
        cents: base,
    });
    let (rate_bp, amount) = match rule {
        Commission::Percent { bp } => (bp, rule.amount(base)),
        Commission::Fixed { cents } => (
            0,
            if base > 0 {
                round_div(cents * it.qty_milli, 1000)
            } else {
                0
            },
        ),
    };
    steps.push(Step {
        label: match rule {
            Commission::Percent { bp } => format!("Comissão de {}", pct(bp)),
            Commission::Fixed { cents } => format!("Comissão fixa de {} por execução", brl(cents)),
        },
        cents: amount,
    });
    Breakdown {
        steps,
        base_cents: base,
        rate_bp,
        amount_cents: amount,
    }
}

/// Comissão do auxiliar sobre o líquido do item.
#[must_use]
pub fn assistant(net_cents: i64, rules: &Rules) -> Breakdown {
    let base = net_cents.max(0);
    let amount = round_div(base * i64::from(rules.assistant_bp), 10_000);
    Breakdown {
        steps: vec![
            Step {
                label: "Valor líquido do item".into(),
                cents: base,
            },
            Step {
                label: format!("Auxiliar: {}", pct(rules.assistant_bp)),
                cents: amount,
            },
        ],
        base_cents: base,
        rate_bp: rules.assistant_bp,
        amount_cents: amount,
    }
}

/// Tira da profissional a parte paga ao auxiliar, quando a regra pede.
pub fn deduct_assistant(pro: &mut Breakdown, assistant_cents: i64) {
    let cut = assistant_cents.min(pro.amount_cents).max(0);
    if cut > 0 {
        pro.steps.push(Step {
            label: "Parte do auxiliar".into(),
            cents: -cut,
        });
        pro.amount_cents -= cut;
    }
}

/// Um vale em aberto (id e valor), na ordem em que foi dado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Advance<T> {
    pub id: T,
    pub cents: i64,
}

/// Totais de um fechamento.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Closing<T> {
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub advances_cents: i64,
    pub total_cents: i64,
    /// Vales descontados agora; os outros ficam para o próximo fechamento.
    #[serde(skip)]
    pub advances: Vec<T>,
    pub advances_left_cents: i64,
}

/// Fecha: comissões + bonificações − descontos − vales. Vales entram na
/// ordem em que foram dados, inteiros, enquanto couberem no saldo; o
/// primeiro que não couber e os seguintes ficam para o próximo fechamento.
#[must_use]
pub fn close<T: Copy>(
    commissions_cents: i64,
    bonus_cents: i64,
    deduction_cents: i64,
    advances: &[Advance<T>],
) -> Closing<T> {
    let mut available = (commissions_cents + bonus_cents - deduction_cents).max(0);
    let mut taken = Vec::new();
    let mut taken_cents = 0;
    let mut left = 0;
    let mut stop = false;
    for a in advances {
        if !stop && a.cents <= available {
            available -= a.cents;
            taken_cents += a.cents;
            taken.push(a.id);
        } else {
            stop = true;
            left += a.cents;
        }
    }
    Closing {
        commissions_cents,
        bonus_cents,
        deduction_cents,
        advances_cents: taken_cents,
        total_cents: available,
        advances: taken,
        advances_left_cents: left,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_item() -> Item {
        Item {
            gross_cents: 10_000,
            item_discount_cents: 1_000,
            general_discount_cents: 500,
            courtesy: false,
            qty_milli: 1000,
            additional_cost_cents: 300,
            products_cost_cents: 700,
            fee_share_cents: 250,
            service_deducts_cost: false,
        }
    }

    #[test]
    fn padrao_desconta_so_os_descontos() {
        let b = item(
            &base_item(),
            Commission::Percent { bp: 4_000 },
            &Rules::default(),
        );
        assert_eq!(b.base_cents, 8_500);
        assert_eq!(b.amount_cents, 3_400);
        let labels: Vec<_> = b.steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Valor do item",
                "Desconto no item",
                "Desconto geral (rateado)",
                "Base da comissão",
                "Comissão de 40%"
            ]
        );
        // A explicação fecha com a base.
        let sum: i64 = b.steps[..b.steps.len() - 2].iter().map(|s| s.cents).sum();
        assert_eq!(sum, b.base_cents);
    }

    #[test]
    fn todas_as_deducoes_e_taxa_administrativa() {
        let r = Rules {
            deduct_card_fees: true,
            deduct_additional_cost: true,
            deduct_products: true,
            admin_fee_bp: 1_000,
            ..Rules::default()
        };
        let b = item(&base_item(), Commission::Percent { bp: 5_000 }, &r);
        // 10000 - 1000 - 500 - 250 - 300 - 700 = 7250; -10% = 6525 (725 de taxa)
        assert_eq!(b.base_cents, 6_525);
        assert_eq!(b.amount_cents, 3_263);
        assert!(
            b.steps
                .iter()
                .any(|s| s.label == "Taxa administrativa (10%)" && s.cents == -725)
        );
    }

    #[test]
    fn desconto_fora_da_base_e_servico_que_desconta_custo() {
        let r = Rules {
            discount_reduces_base: false,
            ..Rules::default()
        };
        let it = Item {
            service_deducts_cost: true,
            ..base_item()
        };
        let b = item(&it, Commission::Percent { bp: 1_000 }, &r);
        assert_eq!(b.base_cents, 9_000);
        assert_eq!(b.amount_cents, 900);
    }

    #[test]
    fn cortesia_depende_da_regra() {
        let it = Item {
            courtesy: true,
            ..base_item()
        };
        let none = item(&it, Commission::Percent { bp: 4_000 }, &Rules::default());
        assert_eq!(none.amount_cents, 0);
        let pays = item(
            &it,
            Commission::Percent { bp: 4_000 },
            &Rules {
                courtesy_pays: true,
                ..Rules::default()
            },
        );
        assert_eq!(pays.base_cents, 10_000);
        assert_eq!(pays.amount_cents, 4_000);
    }

    #[test]
    fn fixo_por_execucao_e_auxiliar_descontado() {
        let it = Item {
            qty_milli: 2000,
            ..base_item()
        };
        let mut b = item(&it, Commission::Fixed { cents: 1_500 }, &Rules::default());
        assert_eq!(b.amount_cents, 3_000);
        let a = assistant(8_500, &Rules::default());
        assert_eq!(a.amount_cents, 850);
        deduct_assistant(&mut b, a.amount_cents);
        assert_eq!(b.amount_cents, 2_150);
    }

    #[test]
    fn sobrescrita_por_profissional_e_validacao() {
        let r = Rules::default().with(&Overrides {
            admin_fee_bp: Some(500),
            basis: Some(Basis::Receipt),
            ..Overrides::default()
        });
        assert_eq!(r.admin_fee_bp, 500);
        assert_eq!(r.basis, Basis::Receipt);
        assert!(r.discount_reduces_base);
        assert!(
            Rules {
                admin_fee_bp: 10_001,
                ..Rules::default()
            }
            .validate()
            .is_err()
        );
        assert_eq!(pct(1_250), "12,5%");
        assert_eq!(pct(1_205), "12,05%");
    }

    #[test]
    fn fechamento_com_vales_em_ordem() {
        let adv = [
            Advance {
                id: 1,
                cents: 3_000,
            },
            Advance {
                id: 2,
                cents: 5_000,
            },
            Advance { id: 3, cents: 500 },
        ];
        let c = close(6_000, 1_000, 500, &adv);
        // Disponível 6500: vale 1 entra (3500 sobra), vale 2 não cabe, e o 3 espera.
        assert_eq!(c.advances, vec![1]);
        assert_eq!(c.advances_cents, 3_000);
        assert_eq!(c.total_cents, 3_500);
        assert_eq!(c.advances_left_cents, 5_500);
        let zero = close(0, 0, 200, &adv);
        assert_eq!(zero.total_cents, 0);
        assert!(zero.advances.is_empty());
    }
}
