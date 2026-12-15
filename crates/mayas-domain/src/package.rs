//! Pacotes de sessões (PC-01 a PC-03): rateio do preço entre os serviços,
//! valor de cada sessão usada, situação do pacote e aviso de vencimento.

use serde::Serialize;
use time::{Date, Duration};

use crate::sales::allocate;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    #[error("O pacote precisa de pelo menos um serviço.")]
    NoItems,
    #[error("Cada serviço do pacote precisa de 1 a 500 sessões.")]
    Sessions,
    #[error("O mesmo serviço aparece duas vezes no pacote.")]
    Duplicate,
    #[error("Preço não pode ser negativo.")]
    Price,
    #[error("Validade de 1 a 3650 dias.")]
    Validity,
    #[error("Pacote cancelado.")]
    Cancelled,
    #[error("Pacote vencido em {0}. Só quem pode estender a validade usa sessão vencida.")]
    Expired(String),
    #[error("Não há sessão disponível: restam {0}.")]
    Insufficient(i32),
    #[error("Sessão de pacote é por unidade inteira.")]
    Whole,
}

/// Serviço do modelo: preço de tabela (para o rateio) e sessões.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateLine {
    pub list_price_cents: i64,
    pub sessions: i32,
}

/// Valida o modelo de pacote.
///
/// # Errors
/// Sem itens, sessões fora de 1..=500, preço negativo ou validade inválida.
pub fn validate(
    lines: &[(uuid::Uuid, TemplateLine)],
    price: i64,
    validity_days: i32,
) -> Result<(), PackageError> {
    if lines.is_empty() {
        return Err(PackageError::NoItems);
    }
    if lines.iter().any(|(_, l)| !(1..=500).contains(&l.sessions)) {
        return Err(PackageError::Sessions);
    }
    for (i, (id, _)) in lines.iter().enumerate() {
        if lines[..i].iter().any(|(x, _)| x == id) {
            return Err(PackageError::Duplicate);
        }
    }
    if price < 0 {
        return Err(PackageError::Price);
    }
    if !(1..=3650).contains(&validity_days) {
        return Err(PackageError::Validity);
    }
    Ok(())
}

/// Reparte o preço do pacote entre os serviços, proporcional ao preço de
/// tabela × sessões. A soma bate com o preço. Se nenhum serviço tem preço,
/// reparte pelo número de sessões.
#[must_use]
pub fn split_price(price: i64, lines: &[TemplateLine]) -> Vec<i64> {
    let weights: Vec<i64> = lines
        .iter()
        .map(|l| l.list_price_cents.max(0) * i64::from(l.sessions))
        .collect();
    if weights.iter().all(|w| *w == 0) {
        let by_sessions: Vec<i64> = lines.iter().map(|l| i64::from(l.sessions)).collect();
        return allocate(price, &by_sessions);
    }
    allocate(price, &weights)
}

/// Valor de `n` sessões a partir da sessão `used + 1`, de um item que vale
/// `total` em `sessions` sessões. Arredonda pela soma acumulada: a soma de
/// todas as sessões é exatamente o valor do item.
#[must_use]
pub fn session_value(total: i64, sessions: i32, used: i32, n: i32) -> i64 {
    if sessions <= 0 || n <= 0 {
        return 0;
    }
    let at = |k: i32| -> i64 {
        let k = i64::from(k.clamp(0, sessions));
        i64::try_from(i128::from(total) * i128::from(k) / i128::from(sessions)).unwrap_or(0)
    };
    at(used + n) - at(used)
}

/// Data de vencimento: o dia da venda conta como o primeiro.
#[must_use]
pub fn expires_on(sold: Date, validity_days: i32) -> Date {
    sold.checked_add(Duration::days(i64::from(validity_days.max(1)) - 1))
        .unwrap_or(sold)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Exhausted,
    Expired,
    Cancelled,
}

impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Exhausted => "exhausted",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Situação do pacote a partir do saldo, do vencimento e do cancelamento.
#[must_use]
pub fn status(cancelled: bool, expires: Date, today: Date, remaining: i32) -> Status {
    if cancelled {
        Status::Cancelled
    } else if remaining <= 0 {
        Status::Exhausted
    } else if today > expires {
        Status::Expired
    } else {
        Status::Active
    }
}

/// Confere se dá para usar `qty_milli` sessões do item.
///
/// # Errors
/// Pacote cancelado, vencido (sem permissão), saldo insuficiente ou fração.
pub fn check_use(
    cancelled: bool,
    expires: Date,
    today: Date,
    remaining: i32,
    qty_milli: i64,
    allow_expired: bool,
) -> Result<i32, PackageError> {
    if qty_milli <= 0 || qty_milli % 1000 != 0 {
        return Err(PackageError::Whole);
    }
    let n = i32::try_from(qty_milli / 1000).map_err(|_| PackageError::Whole)?;
    if cancelled {
        return Err(PackageError::Cancelled);
    }
    if today > expires && !allow_expired {
        return Err(PackageError::Expired(br_date(expires)));
    }
    if n > remaining {
        return Err(PackageError::Insufficient(remaining.max(0)));
    }
    Ok(n)
}

/// O aviso de vencimento (PC-03) sai uma vez, `warn_days` antes, enquanto
/// houver saldo e o pacote não tiver vencido.
#[must_use]
pub fn should_warn(
    expires: Date,
    today: Date,
    warn_days: i32,
    remaining: i32,
    cancelled: bool,
    warned: bool,
) -> bool {
    if warned || cancelled || remaining <= 0 || warn_days <= 0 || today > expires {
        return false;
    }
    (expires - today).whole_days() <= i64::from(warn_days)
}

/// Valor que sobra no pacote (para devolver como crédito ao cancelar).
#[must_use]
pub fn remaining_value(items: &[(i64, i32, i32)]) -> i64 {
    items
        .iter()
        .map(|(total, sessions, used)| {
            session_value(*total, *sessions, *used, (*sessions - *used).max(0))
        })
        .sum()
}

fn br_date(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;
    use uuid::Uuid;

    #[test]
    fn preco_repartido_bate_e_sessoes_somam_o_item() {
        let lines = [
            TemplateLine {
                list_price_cents: 8000,
                sessions: 10,
            },
            TemplateLine {
                list_price_cents: 4000,
                sessions: 5,
            },
        ];
        // Tabela: 800 + 200 = 1000; pacote sai por 700.
        let parts = split_price(70_000, &lines);
        assert_eq!(parts, vec![56_000, 14_000]);
        let one: i64 = (0..3).map(|u| session_value(1_000, 3, u, 1)).sum();
        assert_eq!(one, 1_000);
        assert_eq!(session_value(1_000, 3, 0, 1), 333);
        assert_eq!(session_value(1_000, 3, 2, 1), 334);
        assert_eq!(session_value(1_000, 3, 0, 3), 1_000);
        // Sem preço de tabela, reparte por sessões.
        let free = [
            TemplateLine {
                list_price_cents: 0,
                sessions: 1,
            },
            TemplateLine {
                list_price_cents: 0,
                sessions: 3,
            },
        ];
        assert_eq!(split_price(400, &free), vec![100, 300]);
    }

    #[test]
    fn validade_e_situacao() {
        let sold = date!(2026 - 12 - 09);
        let exp = expires_on(sold, 30);
        assert_eq!(exp, date!(2027 - 01 - 07));
        assert_eq!(status(false, exp, sold, 4), Status::Active);
        assert_eq!(
            status(false, exp, date!(2027 - 01 - 08), 4),
            Status::Expired
        );
        assert_eq!(status(false, exp, sold, 0), Status::Exhausted);
        assert_eq!(status(true, exp, sold, 4), Status::Cancelled);
    }

    #[test]
    fn uso_confere_saldo_vencimento_e_fracao() {
        let exp = date!(2027 - 01 - 07);
        let today = date!(2027 - 01 - 01);
        assert_eq!(check_use(false, exp, today, 2, 1000, false), Ok(1));
        assert_eq!(check_use(false, exp, today, 2, 2000, false), Ok(2));
        assert_eq!(
            check_use(false, exp, today, 1, 2000, false),
            Err(PackageError::Insufficient(1))
        );
        assert_eq!(
            check_use(false, exp, today, 2, 500, false),
            Err(PackageError::Whole)
        );
        let late = date!(2027 - 01 - 10);
        assert!(matches!(
            check_use(false, exp, late, 2, 1000, false),
            Err(PackageError::Expired(_))
        ));
        assert_eq!(check_use(false, exp, late, 2, 1000, true), Ok(1));
        assert_eq!(
            check_use(true, exp, today, 2, 1000, true),
            Err(PackageError::Cancelled)
        );
    }

    #[test]
    fn aviso_sai_uma_vez_dentro_da_janela() {
        let exp = date!(2027 - 01 - 07);
        assert!(!should_warn(exp, date!(2026 - 12 - 30), 7, 3, false, false));
        assert!(should_warn(exp, date!(2026 - 12 - 31), 7, 3, false, false));
        assert!(should_warn(exp, exp, 7, 3, false, false));
        assert!(!should_warn(exp, date!(2026 - 12 - 31), 7, 3, false, true));
        assert!(!should_warn(exp, date!(2026 - 12 - 31), 7, 0, false, false));
        assert!(!should_warn(exp, date!(2027 - 01 - 08), 7, 3, false, false));
        assert!(!should_warn(exp, exp, 0, 3, false, false));
    }

    #[test]
    fn modelo_valido_e_valor_restante() {
        let a = Uuid::now_v7();
        let l = TemplateLine {
            list_price_cents: 100,
            sessions: 2,
        };
        assert_eq!(validate(&[(a, l)], 100, 90), Ok(()));
        assert_eq!(validate(&[], 100, 90), Err(PackageError::NoItems));
        assert_eq!(
            validate(&[(a, l), (a, l)], 100, 90),
            Err(PackageError::Duplicate)
        );
        assert_eq!(validate(&[(a, l)], 100, 0), Err(PackageError::Validity));
        assert_eq!(
            validate(
                &[(
                    a,
                    TemplateLine {
                        list_price_cents: 1,
                        sessions: 0
                    }
                )],
                1,
                1
            ),
            Err(PackageError::Sessions)
        );
        // 1000 em 3 sessões, 1 usada: sobram 667. 500 em 2, nenhuma usada: 500.
        assert_eq!(remaining_value(&[(1_000, 3, 1), (500, 2, 0)]), 1_167);
    }
}
