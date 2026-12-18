//! Protocolo de sincronização do modo offline (seção 4.3 do escopo).
//!
//! Sem internet, cada ação vira uma [`Op`] num log local, marcada com um
//! relógio lógico híbrido ([`Hlc`]). Na volta, o log sobe e o servidor aplica
//! na ordem do relógio, com as regras de conflito de [`rules`]. Esta crate não
//! faz I/O nem lê o relógio do sistema: quem chama passa a hora, então o mesmo
//! código roda no servidor, no navegador (WebAssembly) e nos testes.

pub mod hlc;
pub mod op;
pub mod rules;

pub use hlc::{Clock, Hlc};
pub use op::{Op, OpKind, Outcome, sort_ops};
