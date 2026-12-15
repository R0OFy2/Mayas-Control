//! Regras de conflito por entidade (seção 4.3):
//!
//! - **Agendamento**: o primeiro a confirmar fica. Se o horário foi ocupado
//!   enquanto o aparelho estava sem internet, a operação offline perde e o
//!   operador é avisado.
//! - **Comanda faturada**: nunca é sobrescrita.
//! - **Caixa**: é sempre do operador local; a venda de balcão entra mesmo que
//!   outra pessoa tenha mexido no caixa, e o reenvio não duplica.

use mayas_domain::agenda::Status;

use crate::op::{OpKind, Outcome};

/// Resposta do servidor à tentativa de aplicar uma operação, já resumida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub http: u16,
    /// Texto de `message` do erro, se houver.
    pub message: String,
}

/// Traduz a resposta HTTP da operação no resultado do protocolo.
///
/// `None` = não deu para decidir (sem permissão, erro do servidor): o envio
/// para e a operação continua na fila.
#[must_use]
pub fn classify(kind: OpKind, r: &Reply) -> Option<Outcome> {
    let msg = r.message.trim();
    match r.http {
        200..=299 => Some(Outcome::Applied),
        409 if msg.contains("já foi registrada") || msg.contains("já existe") => {
            Some(Outcome::Duplicate)
        }
        409 => Some(Outcome::Conflict {
            message: conflict_text(kind, msg),
        }),
        400 | 404 | 422 => Some(Outcome::Rejected {
            message: if msg.is_empty() {
                "Dados inválidos.".into()
            } else {
                msg.to_owned()
            },
        }),
        _ => None,
    }
}

fn conflict_text(kind: OpKind, msg: &str) -> String {
    let base = if msg.is_empty() {
        "Conflito com outro lançamento."
    } else {
        msg
    };
    match kind {
        OpKind::AppointmentCreate => {
            format!("{base} O primeiro a confirmar ficou com o horário; remarque este agendamento.")
        }
        OpKind::AppointmentStatus => base.to_owned(),
        OpKind::QuickSale => base.to_owned(),
    }
}

/// Mudança de status vinda do offline contra o status que o servidor tem
/// agora. `Some(motivo)` = barrar.
#[must_use]
pub fn status_conflict(server: Status, wanted: Status) -> Option<String> {
    if server == wanted {
        return None;
    }
    if server == Status::Billed {
        return Some("A comanda já foi faturada; o agendamento não é alterado.".into());
    }
    if !server.can_change_to(wanted) {
        return Some(format!(
            "Outra pessoa já mudou este agendamento para {}.",
            server.label().to_lowercase()
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(http: u16, m: &str) -> Reply {
        Reply {
            http,
            message: m.into(),
        }
    }

    #[test]
    fn classifica_as_respostas_do_servidor() {
        assert_eq!(
            classify(OpKind::QuickSale, &r(201, "")),
            Some(Outcome::Applied)
        );
        assert_eq!(
            classify(OpKind::QuickSale, &r(409, "Esta venda já foi registrada.")),
            Some(Outcome::Duplicate)
        );
        let Some(Outcome::Conflict { message }) = classify(
            OpKind::AppointmentCreate,
            &r(409, "O horário já foi ocupado."),
        ) else {
            panic!("esperava conflito");
        };
        assert!(message.contains("primeiro a confirmar"));
        assert!(matches!(
            classify(OpKind::AppointmentStatus, &r(404, "")),
            Some(Outcome::Rejected { .. })
        ));
        assert_eq!(classify(OpKind::QuickSale, &r(500, "")), None);
        assert_eq!(classify(OpKind::QuickSale, &r(403, "")), None);
        assert_eq!(classify(OpKind::QuickSale, &r(401, "")), None);
    }

    #[test]
    fn comanda_faturada_nunca_e_sobrescrita() {
        for to in [
            Status::Confirmed,
            Status::Cancelled,
            Status::NoShow,
            Status::InService,
        ] {
            assert!(
                status_conflict(Status::Billed, to)
                    .unwrap()
                    .contains("faturada")
            );
        }
        assert_eq!(status_conflict(Status::Billed, Status::Billed), None);
    }

    #[test]
    fn cancelado_por_outra_pessoa_nao_volta_a_andar_sozinho() {
        let m = status_conflict(Status::Cancelled, Status::Waiting).unwrap();
        assert!(m.contains("cancelado"));
        assert_eq!(
            status_conflict(Status::Unconfirmed, Status::Confirmed),
            None
        );
        assert_eq!(status_conflict(Status::Confirmed, Status::Confirmed), None);
    }
}
