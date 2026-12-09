//! Documentos e formatos brasileiros: CPF, CNPJ, telefone e CEP.

fn digits(s: &str) -> Vec<u32> {
    s.chars().filter_map(|c| c.to_digit(10)).collect()
}

/// Só os dígitos de um texto.
#[must_use]
pub fn only_digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

fn check_digit(nums: &[u32], weights: impl Iterator<Item = u32>) -> u32 {
    let sum: u32 = nums.iter().zip(weights).map(|(n, w)| n * w).sum();
    let r = sum % 11;
    if r < 2 { 0 } else { 11 - r }
}

#[must_use]
pub fn valid_cpf(s: &str) -> bool {
    let d = digits(s);
    if d.len() != 11 || d.iter().all(|&x| x == d[0]) {
        return false;
    }
    let d1 = check_digit(&d[..9], (2..=10).rev());
    let d2 = check_digit(&d[..10], (2..=11).rev());
    d[9] == d1 && d[10] == d2
}

#[must_use]
pub fn valid_cnpj(s: &str) -> bool {
    let d = digits(s);
    if d.len() != 14 || d.iter().all(|&x| x == d[0]) {
        return false;
    }
    let w1 = [5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2];
    let w2 = [6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2];
    let d1 = check_digit(&d[..12], w1.into_iter());
    let d2 = check_digit(&d[..13], w2.into_iter());
    d[12] == d1 && d[13] == d2
}

#[must_use]
pub fn valid_cpf_or_cnpj(s: &str) -> bool {
    match digits(s).len() {
        11 => valid_cpf(s),
        14 => valid_cnpj(s),
        _ => false,
    }
}

/// Normaliza um celular brasileiro para E.164 (`+5511987654321`).
/// Aceita com ou sem DDI, com máscara. Devolve `None` se não parecer um
/// telefone brasileiro válido (DDD + 8 ou 9 dígitos).
#[must_use]
pub fn normalize_phone(raw: &str) -> Option<String> {
    let mut d = only_digits(raw);
    if d.starts_with("55") && (d.len() == 12 || d.len() == 13) {
        d.drain(..2);
    }
    if d.starts_with('0') {
        d.remove(0);
    }
    if !(d.len() == 10 || d.len() == 11) {
        return None;
    }
    let ddd: u32 = d[..2].parse().ok()?;
    if !(11..=99).contains(&ddd) {
        return None;
    }
    Some(format!("+55{d}"))
}

/// Últimos dígitos do telefone, usados para achar cliente pelo "final".
#[must_use]
pub fn phone_tail(e164: &str, n: usize) -> String {
    let d = only_digits(e164);
    d[d.len().saturating_sub(n)..].to_owned()
}

#[must_use]
pub fn valid_cep(s: &str) -> bool {
    only_digits(s).len() == 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpf() {
        assert!(valid_cpf("529.982.247-25"));
        assert!(!valid_cpf("529.982.247-24"));
        assert!(!valid_cpf("111.111.111-11"));
        assert!(!valid_cpf("123"));
    }

    #[test]
    fn cnpj() {
        assert!(valid_cnpj("11.222.333/0001-81"));
        assert!(!valid_cnpj("11.222.333/0001-80"));
        assert!(valid_cpf_or_cnpj("11222333000181"));
    }

    #[test]
    fn telefone() {
        assert_eq!(
            normalize_phone("(11) 98765-4321").as_deref(),
            Some("+5511987654321")
        );
        assert_eq!(
            normalize_phone("+55 11 98765-4321").as_deref(),
            Some("+5511987654321")
        );
        assert_eq!(
            normalize_phone("011 3333-4444").as_deref(),
            Some("+551133334444")
        );
        assert_eq!(normalize_phone("98765-4321"), None);
        assert_eq!(phone_tail("+5511987654321", 4), "4321");
    }
}
