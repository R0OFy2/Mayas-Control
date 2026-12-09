//! Repositórios por domínio. Todos exigem uma [`crate::TenantTx`], exceto
//! [`sessions`], que resolve o salão da requisição.

pub mod access_profiles;
pub mod agenda;
pub mod audit;
pub mod catalog;
pub mod clients;
pub mod notifications;
pub mod professionals;
pub mod sessions;
pub mod subscriptions;
pub mod tenants;
pub mod units;
pub mod users;
