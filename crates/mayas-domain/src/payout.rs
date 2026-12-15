//! Repasse de comissões por Pix em lote (CO-07): chave Pix da profissional,
//! validação no formato do DICT e máscara para exibir sem expor a chave toda.

use crate::br;

/// Tipos de chave aceitos pelo DICT do Banco Central.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    Cpf,
    Cnpj,
    Email,
    Phone,
    Random,
}

impl KeyType {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "cpf" => Self::Cpf,
            "cnpj" => Self::Cnpj,
            "email" => Self::Email,
            "phone" => Self::Phone,
            "random" => Self::Random,
            _ => return None,
        })
    }
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cpf => "cpf",
            Self::Cnpj => "cnpj",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Random => "random",
        }
    }
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpf => "CPF",
            Self::Cnpj => "CNPJ",
            Self::Email => "E-mail",
            Self::Phone => "Celular",
            Self::Random => "Chave aleatória",
        }
    }
}

/// Valida e normaliza a chave como o DICT guarda: CPF/CNPJ só dígitos,
/// e-mail em minúsculas, celular em E.164 e chave aleatória em minúsculas.
pub fn normalize(kind: KeyType, raw: &str) -> Result<String, &'static str> {
    let raw = raw.trim();
    match kind {
        KeyType::Cpf => {
            let d = br::only_digits(raw);
            if d.len() == 11 && br::valid_cpf(&d) {
                Ok(d)
            } else {
                Err("CPF inválido.")
            }
        }
        KeyType::Cnpj => {
            let d = br::only_digits(raw);
            if d.len() == 14 && br::valid_cnpj(&d) {
                Ok(d)
            } else {
                Err("CNPJ inválido.")
            }
        }
        KeyType::Email => {
            let e = raw.to_lowercase();
            let ok = e.len() <= 77
                && !e.contains(char::is_whitespace)
                && e.split_once('@').is_some_and(|(u, d)| {
                    !u.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')
                });
            if ok { Ok(e) } else { Err("E-mail inválido.") }
        }
        KeyType::Phone => br::normalize_phone(raw)
            .filter(|p| p.len() == 14)
            .ok_or("Celular inválido: use DDD + 9 dígitos."),
        KeyType::Random => {
            let k = raw.to_lowercase();
            let ok = k.len() == 36
                && k.char_indices().all(|(i, c)| {
                    if [8, 13, 18, 23].contains(&i) {
                        c == '-'
                    } else {
                        c.is_ascii_hexdigit()
                    }
                });
            if ok {
                Ok(k)
            } else {
                Err("Chave aleatória inválida (formato 8-4-4-4-12).")
            }
        }
    }
}

/// Chave mascarada para listas e mensagens: mostra só o bastante para conferir.
#[must_use]
pub fn mask(kind: KeyType, key: &str) -> String {
    match kind {
        KeyType::Cpf if key.len() == 11 => format!("***.{}.{}-**", &key[3..6], &key[6..9]),
        KeyType::Cnpj if key.len() == 14 => {
            format!("**.{}.{}/{}-**", &key[2..5], &key[5..8], &key[8..12])
        }
        KeyType::Email => match key.split_once('@') {
            Some((u, d)) => {
                let first: String = u.chars().take(2).collect();
                format!("{first}***@{d}")
            }
            None => "***".to_owned(),
        },
        KeyType::Phone if key.len() >= 6 => {
            format!("({}) *****-{}", &key[3..5], &key[key.len() - 4..])
        }
        KeyType::Random if key.len() >= 8 => format!("{}…{}", &key[..4], &key[key.len() - 4..]),
        _ => "***".to_owned(),
    }
}

/// Por que um fechamento não entra no lote de Pix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    NoKey,
    Zero,
    NotClosed,
    InFlight,
}

impl Block {
    #[must_use]
    pub fn message(&self) -> &'static str {
        match self {
            Self::NoKey => "sem chave Pix cadastrada",
            Self::Zero => "sem valor a pagar",
            Self::NotClosed => "não está aguardando pagamento",
            Self::InFlight => "já tem um Pix em andamento",
        }
    }
}

/// Confere se um fechamento pode entrar no lote de Pix.
pub fn check(status: &str, total_cents: i64, has_key: bool, in_flight: bool) -> Result<(), Block> {
    if status != "closed" {
        return Err(Block::NotClosed);
    }
    if in_flight {
        return Err(Block::InFlight);
    }
    if total_cents <= 0 {
        return Err(Block::Zero);
    }
    if !has_key {
        return Err(Block::NoKey);
    }
    Ok(())
}

/// Chave trocada há menos de 24 horas merece conferência antes de pagar.
#[must_use]
pub fn recently_changed(key_age_hours: i64) -> bool {
    key_age_hours < 24
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_chaves() {
        assert_eq!(
            normalize(KeyType::Cpf, "529.982.247-25").unwrap(),
            "52998224725"
        );
        assert!(normalize(KeyType::Cpf, "111.111.111-11").is_err());
        assert_eq!(
            normalize(KeyType::Cnpj, "11.222.333/0001-81").unwrap(),
            "11222333000181"
        );
        assert_eq!(
            normalize(KeyType::Email, " Ana@Salao.com.br ").unwrap(),
            "ana@salao.com.br"
        );
        assert!(normalize(KeyType::Email, "ana@salao").is_err());
        assert_eq!(
            normalize(KeyType::Phone, "(11) 98765-4321").unwrap(),
            "+5511987654321"
        );
        assert!(normalize(KeyType::Phone, "(11) 8765-4321").is_err());
        assert!(normalize(KeyType::Random, "123e4567-e89b-12d3-a456-426614174000").is_ok());
        assert!(normalize(KeyType::Random, "123e4567e89b12d3a456426614174000").is_err());
    }

    #[test]
    fn mascara() {
        assert_eq!(mask(KeyType::Cpf, "52998224725"), "***.982.247-**");
        assert_eq!(
            mask(KeyType::Email, "ana@salao.com.br"),
            "an***@salao.com.br"
        );
        assert_eq!(mask(KeyType::Phone, "+5511987654321"), "(11) *****-4321");
        assert_eq!(
            mask(KeyType::Random, "123e4567-e89b-12d3-a456-426614174000"),
            "123e…4000"
        );
    }

    #[test]
    fn confere_item() {
        assert_eq!(check("closed", 1000, true, false), Ok(()));
        assert_eq!(check("paid", 1000, true, false), Err(Block::NotClosed));
        assert_eq!(check("closed", 1000, true, true), Err(Block::InFlight));
        assert_eq!(check("closed", 0, true, false), Err(Block::Zero));
        assert_eq!(check("closed", 1000, false, false), Err(Block::NoKey));
        assert!(recently_changed(3));
        assert!(!recently_changed(30));
    }
}
