//! Configurações da empresa e do usuário (CF-01, CF-03).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

/// Densidade da interface (seção 3.2): confortável para toque, compacta
/// para a recepção no desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Preferências de aparência por usuário.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPreferences {
    pub theme: Theme,
    pub density: Density,
    /// "Modo leve": sem vidro nem animação.
    pub light_mode: bool,
}

/// Eventos que geram notificação para a equipe (CF-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationEvent {
    AppointmentCreated,
    AppointmentCancelled,
    ClientArrived,
    OnlineBooking,
    LowStock,
    LotExpiring,
    ProductRequest,
    CommissionPaid,
    MessageFailed,
    LowRating,
    InvoiceDue,
    GoalReached,
    ContractExpiring,
}

impl NotificationEvent {
    pub const ALL: [Self; 13] = [
        Self::AppointmentCreated,
        Self::AppointmentCancelled,
        Self::ClientArrived,
        Self::OnlineBooking,
        Self::LowStock,
        Self::LotExpiring,
        Self::ProductRequest,
        Self::CommissionPaid,
        Self::MessageFailed,
        Self::LowRating,
        Self::InvoiceDue,
        Self::GoalReached,
        Self::ContractExpiring,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppointmentCreated => "appointment_created",
            Self::AppointmentCancelled => "appointment_cancelled",
            Self::ClientArrived => "client_arrived",
            Self::OnlineBooking => "online_booking",
            Self::LowStock => "low_stock",
            Self::LotExpiring => "lot_expiring",
            Self::ProductRequest => "product_request",
            Self::CommissionPaid => "commission_paid",
            Self::MessageFailed => "message_failed",
            Self::LowRating => "low_rating",
            Self::InvoiceDue => "invoice_due",
            Self::GoalReached => "goal_reached",
            Self::ContractExpiring => "contract_expiring",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AppointmentCreated => "Novo agendamento",
            Self::AppointmentCancelled => "Agendamento cancelado",
            Self::ClientArrived => "Cliente chegou",
            Self::OnlineBooking => "Agendamento pela página do salão",
            Self::LowStock => "Produto abaixo do mínimo",
            Self::LotExpiring => "Lote perto de vencer ou vencido",
            Self::ProductRequest => "Pedido de produto ao estoque",
            Self::CommissionPaid => "Comissão paga",
            Self::MessageFailed => "Mensagem de WhatsApp com falha",
            Self::LowRating => "Avaliação baixa",
            Self::InvoiceDue => "Fatura da assinatura a vencer",
            Self::GoalReached => "Meta atingida",
            Self::ContractExpiring => "Contrato de parceria vencendo",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Web,
    App,
    Email,
}

/// Canais por evento. Evento ausente = canais padrão.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NotificationPrefs(BTreeMap<NotificationEvent, BTreeSet<Channel>>);

impl NotificationPrefs {
    #[must_use]
    pub fn defaults(event: NotificationEvent) -> BTreeSet<Channel> {
        use NotificationEvent::*;
        match event {
            InvoiceDue | MessageFailed => [Channel::Web, Channel::Email].into(),
            // O que a profissional precisa saber na hora vai também para o celular.
            AppointmentCreated | AppointmentCancelled | ClientArrived => {
                [Channel::Web, Channel::App].into()
            }
            _ => [Channel::Web].into(),
        }
    }

    #[must_use]
    pub fn channels(&self, event: NotificationEvent) -> BTreeSet<Channel> {
        self.0
            .get(&event)
            .cloned()
            .unwrap_or_else(|| Self::defaults(event))
    }

    pub fn set(&mut self, event: NotificationEvent, channels: BTreeSet<Channel>) {
        self.0.insert(event, channels);
    }

    #[must_use]
    pub fn wants(&self, event: NotificationEvent, channel: Channel) -> bool {
        self.channels(event).contains(&channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_avisa_na_web_e_fatura_por_email() {
        let p = NotificationPrefs::default();
        assert!(p.wants(NotificationEvent::ClientArrived, Channel::Web));
        assert!(!p.wants(NotificationEvent::ClientArrived, Channel::Email));
        assert!(p.wants(NotificationEvent::InvoiceDue, Channel::Email));
    }

    #[test]
    fn avisos_de_agenda_vao_tambem_para_o_celular() {
        let p = NotificationPrefs::default();
        for e in [
            NotificationEvent::AppointmentCreated,
            NotificationEvent::AppointmentCancelled,
            NotificationEvent::ClientArrived,
        ] {
            assert!(p.wants(e, Channel::Web) && p.wants(e, Channel::App));
        }
        assert!(!p.wants(NotificationEvent::LowStock, Channel::App));
    }

    #[test]
    fn usuario_pode_desligar_um_evento() {
        let mut p = NotificationPrefs::default();
        p.set(NotificationEvent::LowStock, BTreeSet::new());
        assert!(!p.wants(NotificationEvent::LowStock, Channel::Web));
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, r#"{"low_stock":[]}"#);
    }

    #[test]
    fn preferencias_tem_padrao_tolerante() {
        let p: UserPreferences = serde_json::from_str(r#"{"density":"compact"}"#).unwrap();
        assert_eq!(p.density, Density::Compact);
        assert_eq!(p.theme, Theme::Auto);
    }
}
