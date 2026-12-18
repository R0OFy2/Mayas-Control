//! Operações do log offline e o resultado de aplicá-las no servidor.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::hlc::Hlc;

/// O que o aparelho pode fazer sem internet. Lista fechada: o servidor só
/// aplica o que está aqui.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    /// Venda de balcão (`POST /orders/quick`). O caixa é do operador local.
    QuickSale,
    /// Novo agendamento (`POST /agenda/appointments`).
    AppointmentCreate,
    /// Mudança de status (`POST /agenda/appointments/{id}/status`).
    AppointmentStatus,
}

impl OpKind {
    pub const ALL: [Self; 3] = [
        Self::QuickSale,
        Self::AppointmentCreate,
        Self::AppointmentStatus,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QuickSale => "quick_sale",
            Self::AppointmentCreate => "appointment_create",
            Self::AppointmentStatus => "appointment_status",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Caminho da API que aplica a operação (sem o prefixo `/api`).
    /// `entity` é o agendamento, só para mudança de status.
    #[must_use]
    pub fn path(self, entity: Option<Uuid>) -> Option<String> {
        match self {
            Self::QuickSale => Some("/orders/quick".into()),
            Self::AppointmentCreate => Some("/agenda/appointments".into()),
            Self::AppointmentStatus => entity.map(|e| format!("/agenda/appointments/{e}/status")),
        }
    }
}

/// Uma operação do log. `id` é gerado no aparelho (UUID v7) e torna o envio
/// repetido inofensivo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub id: Uuid,
    /// Relógio lógico, no formato de [`Hlc`].
    pub hlc: String,
    pub kind: OpKind,
    /// Agendamento alvo (mudança de status).
    #[serde(default)]
    pub entity_id: Option<Uuid>,
    /// Texto curto para o aviso de conflito ("Confirmado · Maria").
    #[serde(default)]
    pub label: String,
    pub payload: serde_json::Value,
}

impl Op {
    /// Relógio já lido; operação com relógio ilegível vai para o fim da fila.
    #[must_use]
    pub fn clock(&self) -> Option<Hlc> {
        self.hlc.parse().ok()
    }
}

/// Ordem de aplicação: relógio lógico; empate pelo id. Ilegíveis por último.
pub fn sort_ops(ops: &mut [Op]) {
    ops.sort_by(|a, b| {
        let (x, y) = (a.clock(), b.clock());
        match (x, y) {
            (Some(x), Some(y)) => x.cmp(&y).then(a.id.cmp(&b.id)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.id.cmp(&b.id),
        }
    });
}

/// Resultado de aplicar uma operação no servidor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    /// Aplicada agora.
    Applied,
    /// Já estava aplicada (reenvio): vale como feita.
    Duplicate,
    /// Regra de conflito: a operação foi barrada e alguém precisa conferir.
    Conflict { message: String },
    /// Inválida (dados, permissão do perfil): não adianta reenviar.
    Rejected { message: String },
}

impl Outcome {
    /// A operação deixa a fila do aparelho.
    #[must_use]
    pub const fn done(&self) -> bool {
        matches!(self, Self::Applied | Self::Duplicate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hlc::Clock;
    use serde_json::json;

    fn op(id: u128, hlc: String) -> Op {
        Op {
            id: Uuid::from_u128(id),
            hlc,
            kind: OpKind::QuickSale,
            entity_id: None,
            label: String::new(),
            payload: json!({}),
        }
    }

    #[test]
    fn ordena_pelo_relogio_depois_pelo_id_e_deixa_ilegiveis_no_fim() {
        let mut a = Clock::new(1);
        let mut b = Clock::new(2);
        let (h1, h2, h3) = (
            a.tick(100).unwrap(),
            b.tick(100).unwrap(),
            a.tick(100).unwrap(),
        );
        let mut v = vec![
            op(9, "lixo".into()),
            op(3, h3.to_string()),
            op(2, h2.to_string()),
            op(1, h1.to_string()),
            op(5, h1.to_string()),
        ];
        sort_ops(&mut v);
        let ids: Vec<u128> = v.iter().map(|o| o.id.as_u128()).collect();
        assert_eq!(ids, vec![1, 5, 2, 3, 9]);
    }

    #[test]
    fn tipos_e_caminhos_sao_uma_lista_fechada() {
        assert_eq!(OpKind::parse("quick_sale"), Some(OpKind::QuickSale));
        assert_eq!(OpKind::parse("drop_table"), None);
        let id = Uuid::from_u128(7);
        assert_eq!(
            OpKind::AppointmentStatus.path(Some(id)).unwrap(),
            format!("/agenda/appointments/{id}/status")
        );
        assert_eq!(OpKind::AppointmentStatus.path(None), None);
        assert_eq!(
            OpKind::QuickSale.path(None).as_deref(),
            Some("/orders/quick")
        );
    }

    #[test]
    fn resultado_serializa_com_status_e_so_aplicada_sai_da_fila() {
        let c = Outcome::Conflict {
            message: "x".into(),
        };
        let j = serde_json::to_value(&c).unwrap();
        assert_eq!(j, json!({"status":"conflict","message":"x"}));
        assert_eq!(
            serde_json::to_value(Outcome::Applied).unwrap(),
            json!({"status":"applied"})
        );
        assert!(Outcome::Applied.done() && Outcome::Duplicate.done());
        assert!(!c.done());
    }
}
