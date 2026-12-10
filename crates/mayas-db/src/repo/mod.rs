//! Repositórios por domínio. Todos exigem uma [`crate::TenantTx`], exceto
//! [`sessions`], que resolve o salão da requisição.

pub mod access_profiles;
pub mod agenda;
pub mod audit;
pub mod automations;
pub mod booking;
pub mod cash;
pub mod catalog;
pub mod clients;
pub mod commissions;
pub mod finance;
pub mod fiscal;
pub mod gallery;
pub mod goals;
pub mod integrations;
pub mod notifications;
pub mod ops;
pub mod orders;
pub mod packages;
pub mod partners;
pub mod pix;
pub mod professionals;
pub mod promotions;
pub mod purchases;
pub mod reception;
pub mod reconcile;
pub mod reports;
pub mod reviews;
pub mod rfm;
pub mod sessions;
pub mod stock;
pub mod stock_ops;
pub mod subscriptions;
pub mod tenants;
pub mod units;
pub mod users;
