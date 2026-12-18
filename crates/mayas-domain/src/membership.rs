//! Planos de assinatura recorrente para clientes (PC-04).
//!
//! Ciclo mensal ancorado no dia da adesão (31 vira o último dia dos meses
//! curtos). Cada ciclo libera as sessões incluídas, sem acumular. Cobrança
//! por cartão salvo (tentativas no dia 0, 3 e 7) ou por Pix com link pelo
//! WhatsApp. Atrasou mais de 3 dias: suspende o uso; 15 dias: cancela.

use serde::{Deserialize, Serialize};
use time::{Date, Month};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub service_id: Uuid,
    /// Sessões por ciclo (1 a 31).
    pub qty: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanInput<'a> {
    pub name: &'a str,
    pub price_cents: i64,
    pub items: &'a [PlanItem],
    pub service_discount_bp: i32,
    pub product_discount_bp: i32,
}

/// Valida um plano; erro = (campo, mensagem).
pub fn validate_plan(p: &PlanInput<'_>) -> Result<(), (&'static str, &'static str)> {
    if p.name.trim().is_empty() || p.name.chars().count() > 80 {
        return Err(("name", "Dê um nome ao plano (até 80 letras)."));
    }
    if p.price_cents <= 0 {
        return Err(("price_cents", "Informe o valor mensal."));
    }
    if p.items.is_empty() && p.service_discount_bp == 0 && p.product_discount_bp == 0 {
        return Err((
            "items",
            "Inclua pelo menos um serviço ou um desconto no plano.",
        ));
    }
    if p.items.iter().any(|i| !(1..=31).contains(&i.qty)) {
        return Err(("items", "Cada serviço entra de 1 a 31 vezes por mês."));
    }
    let mut ids: Vec<Uuid> = p.items.iter().map(|i| i.service_id).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != p.items.len() {
        return Err(("items", "Cada serviço aparece uma vez no plano."));
    }
    for bp in [p.service_discount_bp, p.product_discount_bp] {
        if !(0..=5_000).contains(&bp) || bp % 100 != 0 {
            return Err((
                "service_discount_bp",
                "Desconto de 0% a 50%, em números inteiros.",
            ));
        }
    }
    Ok(())
}

fn last_day(year: i32, month: Month) -> u8 {
    month.length(year)
}

/// Data com o dia de ancoragem no mês/ano dados (limitado ao último dia).
fn anchored(year: i32, month: Month, anchor: u8) -> Date {
    let d = anchor.min(last_day(year, month));
    Date::from_calendar_date(year, month, d).unwrap_or(Date::MIN)
}

/// Período que começa em `from`: vai até a véspera da próxima data ancorada.
#[must_use]
pub fn period(from: Date, anchor: u8) -> (Date, Date) {
    let (y, m) = (from.year(), from.month());
    let (ny, nm) = if m == Month::December {
        (y + 1, Month::January)
    } else {
        (y, m.next())
    };
    let next = anchored(ny, nm, anchor);
    (from, next.previous_day().unwrap_or(next))
}

/// Valor de uma sessão para a comissão: mensalidade dividida pelas sessões.
#[must_use]
pub fn session_value(price_cents: i64, items: &[PlanItem]) -> i64 {
    let total: i64 = items.iter().map(|i| i64::from(i.qty)).sum();
    if total <= 0 {
        return 0;
    }
    price_cents / total
}

/// Situação da assinatura conforme dias de atraso da fatura aberta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dunning {
    /// Dentro da tolerância: continua usando.
    Grace,
    /// Suspende o uso até pagar.
    PastDue,
    /// Cancela a assinatura.
    Cancel,
}

pub const GRACE_DAYS: i64 = 3;
pub const CANCEL_DAYS: i64 = 15;

#[must_use]
pub fn dunning(days_overdue: i64) -> Dunning {
    if days_overdue > CANCEL_DAYS {
        Dunning::Cancel
    } else if days_overdue > GRACE_DAYS {
        Dunning::PastDue
    } else {
        Dunning::Grace
    }
}

/// Dias até a próxima tentativa no cartão depois de `attempts` falhas
/// (0, 3 e 7 dias após o vencimento). `None` = não tenta mais.
#[must_use]
pub fn retry_after(attempts: i32) -> Option<i64> {
    match attempts {
        1 => Some(3),
        2 => Some(4),
        _ => None,
    }
}

/// Pode usar uma sessão incluída?
pub fn check_use(status: &str, included: i32, used: i32, qty: i32) -> Result<(), &'static str> {
    match status {
        "active" => {}
        "past_due" => return Err("Assinatura com pagamento em atraso: regularize para usar."),
        "pending" => return Err("Assinatura aguardando o primeiro pagamento."),
        _ => return Err("Assinatura cancelada."),
    }
    if included == 0 {
        return Err("Este serviço não faz parte do plano.");
    }
    if used + qty > included {
        return Err("As sessões deste mês já foram usadas.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn item(qty: i32) -> PlanItem {
        PlanItem {
            service_id: Uuid::now_v7(),
            qty,
        }
    }

    #[test]
    fn periodo_mensal_com_dia_31() {
        assert_eq!(
            period(date!(2026 - 01 - 10), 10),
            (date!(2026 - 01 - 10), date!(2026 - 02 - 09))
        );
        assert_eq!(
            period(date!(2026 - 01 - 31), 31),
            (date!(2026 - 01 - 31), date!(2026 - 02 - 27))
        );
        assert_eq!(
            period(date!(2026 - 02 - 28), 31),
            (date!(2026 - 02 - 28), date!(2026 - 03 - 30))
        );
        assert_eq!(
            period(date!(2026 - 12 - 15), 15),
            (date!(2026 - 12 - 15), date!(2027 - 01 - 14))
        );
        // Ano bissexto.
        assert_eq!(
            period(date!(2028 - 01 - 30), 30),
            (date!(2028 - 01 - 30), date!(2028 - 02 - 28))
        );
    }

    #[test]
    fn valida_plano() {
        let items = [item(4)];
        let ok = PlanInput {
            name: "Escova semanal",
            price_cents: 16_000,
            items: &items,
            service_discount_bp: 1_000,
            product_discount_bp: 0,
        };
        assert!(validate_plan(&ok).is_ok());
        assert_eq!(
            validate_plan(&PlanInput {
                name: " ",
                ..ok.clone()
            })
            .unwrap_err()
            .0,
            "name"
        );
        assert_eq!(
            validate_plan(&PlanInput {
                price_cents: 0,
                ..ok.clone()
            })
            .unwrap_err()
            .0,
            "price_cents"
        );
        assert_eq!(
            validate_plan(&PlanInput {
                items: &[],
                service_discount_bp: 0,
                ..ok.clone()
            })
            .unwrap_err()
            .0,
            "items"
        );
        let dup = [items[0], items[0]];
        assert_eq!(
            validate_plan(&PlanInput {
                items: &dup,
                ..ok.clone()
            })
            .unwrap_err()
            .0,
            "items"
        );
        assert_eq!(
            validate_plan(&PlanInput {
                service_discount_bp: 5_100,
                ..ok
            })
            .unwrap_err()
            .0,
            "service_discount_bp"
        );
    }

    #[test]
    fn sessao_e_uso() {
        assert_eq!(session_value(16_000, &[item(4)]), 4_000);
        assert_eq!(session_value(10_000, &[item(2), item(1)]), 3_333);
        assert_eq!(session_value(10_000, &[]), 0);
        assert!(check_use("active", 4, 3, 1).is_ok());
        assert!(
            check_use("active", 4, 4, 1)
                .unwrap_err()
                .contains("já foram")
        );
        assert!(
            check_use("active", 0, 0, 1)
                .unwrap_err()
                .contains("não faz parte")
        );
        assert!(
            check_use("past_due", 4, 0, 1)
                .unwrap_err()
                .contains("atraso")
        );
        assert!(check_use("cancelled", 4, 0, 1).is_err());
    }

    #[test]
    fn cobranca_e_atraso() {
        assert_eq!(retry_after(1), Some(3));
        assert_eq!(retry_after(2), Some(4));
        assert_eq!(retry_after(3), None);
        assert_eq!(dunning(0), Dunning::Grace);
        assert_eq!(dunning(3), Dunning::Grace);
        assert_eq!(dunning(4), Dunning::PastDue);
        assert_eq!(dunning(16), Dunning::Cancel);
    }
}
