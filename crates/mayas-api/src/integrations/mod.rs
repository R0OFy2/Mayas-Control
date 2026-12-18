//! Integrações externas atrás de interfaces. Cada uma tem uma implementação
//! simulada, usada até o salão (ou a plataforma) configurar o provedor real
//! (decisões em aberto da seção 10.3).

pub mod assistant;
pub mod billing;
pub mod card;
pub mod concierge;
pub mod fiscal;
pub mod listing;
pub mod messaging;
pub mod payout;
pub mod pix;
pub mod push;
pub mod recurring;
pub mod webhooks;
