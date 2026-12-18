//! Versão de registro para bloqueio otimista e sincronização offline
//! (convenção 7.1, coluna `version`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Version(i64);

impl Version {
    /// Versão de um registro recém-criado.
    pub const INITIAL: Self = Self(1);

    #[must_use]
    pub const fn new(v: i64) -> Self {
        Self(v)
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }

    /// Próxima versão, após uma alteração aceita.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl Default for Version {
    fn default() -> Self {
        Self::INITIAL
    }
}
