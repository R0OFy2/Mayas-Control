//! Identificadores tipados.
//!
//! Convenção 7.1: UUID v7 (ordenável por tempo), gerado no cliente para
//! permitir criação offline. Cada entidade tem seu próprio tipo para que o
//! compilador impeça trocar, por exemplo, um `UnitId` por um `TenantId`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! entity_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Gera um novo identificador UUID v7.
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            /// Envolve um UUID existente (vindo do banco ou do cliente).
            #[must_use]
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            #[must_use]
            pub const fn as_uuid(&self) -> &Uuid {
                &self.0
            }

            #[must_use]
            pub const fn into_uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self)
            }
        }
    };
}

entity_id!(
    /// Salão (empresa assinante). Toda linha de dados de negócio carrega um.
    TenantId
);
entity_id!(
    /// Unidade física de um salão.
    UnitId
);
entity_id!(
    /// Assinatura do salão no Mayas Control.
    SubscriptionId
);
entity_id!(
    /// Pessoa que acessa o sistema.
    UserId
);
entity_id!(
    /// Profissional que atende (pode ou não ter usuário).
    ProfessionalId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_novos_sao_uuid_v7() {
        let id = TenantId::new();
        assert_eq!(id.as_uuid().get_version_num(), 7);
    }

    #[test]
    fn ids_sao_ordenaveis_por_tempo() {
        let a = UnitId::new();
        let b = UnitId::new();
        assert!(a < b, "UUID v7 gerados em sequência devem crescer");
    }

    #[test]
    fn ida_e_volta_em_texto() {
        let id = UserId::new();
        let parsed: UserId = id.to_string().parse().unwrap();
        assert_eq!(id, parsed);
    }
}
