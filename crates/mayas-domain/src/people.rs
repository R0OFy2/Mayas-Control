//! Domínio Pessoas e acesso: usuário e profissional.

use serde::{Deserialize, Serialize};

/// Perfis de usuário (seção 2). Permissões granulares por módulo e ação
/// virão com o módulo de Configurações; aqui fica só o papel base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Manager,
    Reception,
    Professional,
    Stock,
    Accountant,
}

impl Role {
    pub const ALL: [Self; 6] = [
        Self::Owner,
        Self::Manager,
        Self::Reception,
        Self::Professional,
        Self::Stock,
        Self::Accountant,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Manager => "manager",
            Self::Reception => "reception",
            Self::Professional => "professional",
            Self::Stock => "stock",
            Self::Accountant => "accountant",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Owner => "Proprietário",
            Self::Manager => "Gerente",
            Self::Reception => "Recepção",
            Self::Professional => "Profissional",
            Self::Stock => "Estoquista",
            Self::Accountant => "Contador",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("e-mail inválido")]
pub struct EmailError;

/// E-mail normalizado (minúsculas, sem espaços nas pontas). A validação é
/// propositalmente simples; a confirmação real é o link enviado.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Email(String);

impl Email {
    pub fn parse(raw: &str) -> Result<Self, EmailError> {
        let s = raw.trim().to_lowercase();
        let (local, domain) = s.split_once('@').ok_or(EmailError)?;
        let ok = !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !s.contains(char::is_whitespace)
            && !domain.contains('@')
            && s.len() <= 254;
        if ok { Ok(Self(s)) } else { Err(EmailError) }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Email {
    type Error = EmailError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Email> for String {
    fn from(value: Email) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasswordError {
    #[error("a senha precisa ter pelo menos 8 caracteres")]
    TooShort,
    #[error("a senha pode ter no máximo 128 caracteres")]
    TooLong,
    #[error("escolha uma senha menos óbvia")]
    TooCommon,
}

/// Regra mínima de senha (seção 8.2). Passkeys e TOTP são o caminho
/// preferido; a senha continua existindo para quem não tem passkey.
pub fn validate_password(raw: &str) -> Result<(), PasswordError> {
    const COMMON: &[&str] = &[
        "12345678",
        "123456789",
        "password",
        "senha123",
        "qwertyui",
        "00000000",
        "11111111",
    ];
    let n = raw.chars().count();
    if n < 8 {
        return Err(PasswordError::TooShort);
    }
    if n > 128 {
        return Err(PasswordError::TooLong);
    }
    if COMMON.contains(&raw.to_lowercase().as_str()) {
        return Err(PasswordError::TooCommon);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senha_minima() {
        assert_eq!(validate_password("curta"), Err(PasswordError::TooShort));
        assert_eq!(validate_password("12345678"), Err(PasswordError::TooCommon));
        assert!(validate_password("ipê roxo 2026").is_ok());
    }

    #[test]
    fn email_normaliza() {
        assert_eq!(
            Email::parse("  Ana@Salao.COM.br ").unwrap().as_str(),
            "ana@salao.com.br"
        );
    }

    #[test]
    fn email_invalido() {
        for bad in [
            "",
            "ana",
            "ana@",
            "@salao.com",
            "ana@salao",
            "a b@c.com",
            "a@b@c.com",
        ] {
            assert!(Email::parse(bad).is_err(), "{bad} deveria ser inválido");
        }
    }

    #[test]
    fn papel_ida_e_volta() {
        for r in Role::ALL {
            assert_eq!(Role::parse(r.as_str()), Some(r));
        }
    }
}
