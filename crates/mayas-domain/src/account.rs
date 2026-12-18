//! Domínio Conta: salão (tenant), unidade e assinatura.

use serde::{Deserialize, Serialize};

/// Situação comercial do salão (seção 4.5: teste, inadimplência, modo leitura).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantStatus {
    Trial,
    Active,
    PastDue,
    ReadOnly,
    Cancelled,
}

impl TenantStatus {
    pub const ALL: [Self; 5] = [
        Self::Trial,
        Self::Active,
        Self::PastDue,
        Self::ReadOnly,
        Self::Cancelled,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trial => "trial",
            Self::Active => "active",
            Self::PastDue => "past_due",
            Self::ReadOnly => "read_only",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    /// O salão pode gravar dados? Em atraso ainda pode (carência de 15 dias);
    /// depois entra em modo leitura. Dados nunca são apagados por atraso.
    #[must_use]
    pub const fn can_write(self) -> bool {
        matches!(self, Self::Trial | Self::Active | Self::PastDue)
    }
}

/// Planos propostos (seção 10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plan {
    Solo,
    Equipe,
    Salao,
    Rede,
}

impl Plan {
    pub const ALL: [Self; 4] = [Self::Solo, Self::Equipe, Self::Salao, Self::Rede];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Solo => "solo",
            Self::Equipe => "equipe",
            Self::Salao => "salao",
            Self::Rede => "rede",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    /// Unidades permitidas: multiunidade é do plano Rede (PL-04).
    #[must_use]
    pub const fn max_units(self) -> Option<u32> {
        match self {
            Self::Rede => None,
            _ => Some(1),
        }
    }

    /// Limite de profissionais ativos do plano; `None` é sem limite.
    #[must_use]
    pub const fn max_professionals(self) -> Option<u32> {
        match self {
            Self::Solo => Some(1),
            Self::Equipe => Some(8),
            Self::Salao => Some(25),
            Self::Rede => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlugError {
    #[error("o endereço precisa ter entre 3 e 40 caracteres")]
    Length,
    #[error("use só letras minúsculas sem acento, números e hífen")]
    Charset,
    #[error("o endereço não pode começar nem terminar com hífen")]
    Hyphen,
    #[error("este endereço é reservado")]
    Reserved,
}

/// Endereço do salão (`nome.mayascontrol.com.br`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Slug(String);

impl Slug {
    const RESERVED: &'static [&'static str] = &[
        "admin",
        "api",
        "app",
        "www",
        "status",
        "suporte",
        "help",
        "mail",
        "static",
        "assets",
        "mayas",
        "backoffice",
    ];

    pub fn parse(raw: &str) -> Result<Self, SlugError> {
        let s = raw.trim();
        if !(3..=40).contains(&s.len()) {
            return Err(SlugError::Length);
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(SlugError::Charset);
        }
        if s.starts_with('-') || s.ends_with('-') {
            return Err(SlugError::Hyphen);
        }
        if Self::RESERVED.contains(&s) {
            return Err(SlugError::Reserved);
        }
        Ok(Self(s.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Slug {
    type Error = SlugError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Slug> for String {
    fn from(value: Slug) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_valido() {
        assert_eq!(
            Slug::parse("studio-ana-2").unwrap().as_str(),
            "studio-ana-2"
        );
    }

    #[test]
    fn slug_invalido() {
        assert_eq!(Slug::parse("ab"), Err(SlugError::Length));
        assert_eq!(Slug::parse("Salão"), Err(SlugError::Charset));
        assert_eq!(Slug::parse("-ana"), Err(SlugError::Hyphen));
        assert_eq!(Slug::parse("admin"), Err(SlugError::Reserved));
    }

    #[test]
    fn status_e_plano_ida_e_volta() {
        for s in TenantStatus::ALL {
            assert_eq!(TenantStatus::parse(s.as_str()), Some(s));
        }
        for p in Plan::ALL {
            assert_eq!(Plan::parse(p.as_str()), Some(p));
        }
    }

    #[test]
    fn modo_leitura_bloqueia_escrita() {
        assert!(TenantStatus::PastDue.can_write());
        assert!(!TenantStatus::ReadOnly.can_write());
    }
}
