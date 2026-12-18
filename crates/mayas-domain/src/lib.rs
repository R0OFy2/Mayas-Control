//! Núcleo de domínio do Mayas Control.
//!
//! Esta crate não faz I/O: nada de banco, rede ou sistema de arquivos. Ela é
//! compilada no servidor, no app de recepção (Tauri) e, se preciso, em
//! WebAssembly no navegador, para que a mesma conta dê o mesmo resultado
//! online e offline (seção 4 do escopo).

pub mod access;
pub mod account;
pub mod agenda;
pub mod automation;
pub mod billing;
pub mod booking;
pub mod br;
pub mod cashback;
pub mod catalog;
pub mod clients;
pub mod commission;
pub mod concierge;
pub mod finance;
pub mod fiscal;
pub mod forms;
pub mod goal;
pub mod id;
pub mod inbox;
pub mod integration;
pub mod listing;
pub mod loyalty;
pub mod membership;
pub mod metrics;
pub mod money;
pub mod nfe;
pub mod noshow;
pub mod ops;
pub mod package;
pub mod partnership;
pub mod payout;
pub mod pdf;
pub mod people;
pub mod pix;
pub mod promo;
pub mod ranking;
pub mod report;
pub mod restock;
pub mod retro;
pub mod review;
pub mod sales;
pub mod schedule;
pub mod settings;
pub mod statement;
pub mod stock;
pub mod support;
pub mod version;

pub use id::*;
pub use money::{Currency, Money, MoneyError};
pub use version::Version;
