//! Página pública do salão (MK-01) e reserva online (MK-02, MK-03).

use serde::{Deserialize, Serialize};

use crate::schedule::Interval;

/// Conteúdo da página do salão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicPage {
    /// Página no ar.
    pub enabled: bool,
    pub about: String,
    pub amenities: Vec<String>,
    /// Usuário do Instagram, sem @.
    pub instagram: String,
    /// WhatsApp para contato (E.164).
    pub whatsapp: String,
    /// Fotos (arquivos do salão), na ordem de exibição.
    pub photos: Vec<uuid::Uuid>,
    pub show_reviews: bool,
}

impl Default for PublicPage {
    fn default() -> Self {
        Self {
            enabled: false,
            about: String::new(),
            amenities: Vec::new(),
            instagram: String::new(),
            whatsapp: String::new(),
            photos: Vec::new(),
            show_reviews: true,
        }
    }
}

/// Comodidades sugeridas na tela (o salão pode escrever outras).
pub const AMENITIES: [&str; 10] = [
    "Wi-Fi",
    "Estacionamento",
    "Acessível para cadeira de rodas",
    "Ar-condicionado",
    "Café e água",
    "Espaço kids",
    "Aceita cartão",
    "Aceita Pix",
    "Pet friendly",
    "Atende homens",
];

pub const MAX_PHOTOS: usize = 8;

/// Como a cliente começa a reserva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    ServiceFirst,
    ProfessionalFirst,
}

/// Regras da reserva online. Antecedência, limite de dias e prazo de
/// cancelamento ficam nas configurações da agenda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookingSettings {
    pub enabled: bool,
    pub flow: Flow,
    /// Até quantos serviços numa reserva (agrupamento).
    pub max_services: i32,
    /// Sinal em pontos-base do total (0 = sem sinal; 10000 = pago inteiro).
    pub deposit_bp: i32,
    /// Formas aceitas.
    pub pay_local: bool,
    pub pay_pix: bool,
    pub pay_card: bool,
    /// Minutos para pagar o sinal antes de o horário ser liberado.
    pub hold_min: i32,
}

impl Default for BookingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            flow: Flow::ServiceFirst,
            max_services: 3,
            deposit_bp: 0,
            pay_local: true,
            pay_pix: false,
            pay_card: false,
            hold_min: 30,
        }
    }
}

/// Forma de pagamento escolhida na reserva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pay {
    /// Paga tudo no salão (só sem sinal).
    Local,
    Pix,
    Card,
}

pub fn validate_page(p: &PublicPage) -> Result<(), (&'static str, String)> {
    if p.about.chars().count() > 1500 {
        return Err(("about", "Use até 1.500 caracteres.".into()));
    }
    if p.amenities.len() > 20
        || p.amenities
            .iter()
            .any(|a| a.trim().is_empty() || a.chars().count() > 40)
    {
        return Err((
            "amenities",
            "Até 20 comodidades de até 40 caracteres.".into(),
        ));
    }
    let ig = p.instagram.trim_start_matches('@');
    if !ig.is_empty()
        && (ig.len() > 30
            || !ig
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_'))
    {
        return Err(("instagram", "Usuário do Instagram inválido.".into()));
    }
    if p.photos.len() > MAX_PHOTOS {
        return Err(("photos", format!("Até {MAX_PHOTOS} fotos.")));
    }
    Ok(())
}

pub fn validate_booking(b: &BookingSettings) -> Result<(), (&'static str, String)> {
    if !(1..=6).contains(&b.max_services) {
        return Err(("max_services", "De 1 a 6 serviços por reserva.".into()));
    }
    if !(0..=10_000).contains(&b.deposit_bp) || b.deposit_bp % 500 != 0 {
        return Err(("deposit_bp", "Sinal de 0% a 100%, de 5 em 5.".into()));
    }
    if !(10..=240).contains(&b.hold_min) {
        return Err((
            "hold_min",
            "Prazo para pagar entre 10 e 240 minutos.".into(),
        ));
    }
    if b.deposit_bp > 0 && !b.pay_pix && !b.pay_card {
        return Err((
            "deposit_bp",
            "Com sinal, aceite Pix ou cartão para a cliente pagar.".into(),
        ));
    }
    if b.deposit_bp == 0 && !b.pay_local && !b.pay_pix && !b.pay_card {
        return Err((
            "pay_local",
            "Escolha ao menos uma forma de pagamento.".into(),
        ));
    }
    Ok(())
}

/// Valor do sinal (arredonda o centavo para cima).
#[must_use]
pub fn deposit_cents(total_cents: i64, bp: i32) -> i64 {
    if bp <= 0 || total_cents <= 0 {
        return 0;
    }
    (total_cents * i64::from(bp) + 9_999) / 10_000
}

/// Formas oferecidas à cliente, conforme regras e provedores disponíveis.
#[must_use]
pub fn options(b: &BookingSettings, pix_ready: bool, card_ready: bool) -> Vec<Pay> {
    let mut v = Vec::new();
    if b.pay_local && b.deposit_bp == 0 {
        v.push(Pay::Local);
    }
    if b.pay_pix && pix_ready {
        v.push(Pay::Pix);
    }
    if b.pay_card && card_ready {
        v.push(Pay::Card);
    }
    v
}

/// Quanto pagar agora pela forma escolhida (Pix/cartão sem sinal = total).
#[must_use]
pub fn due_now(b: &BookingSettings, pay: Pay, total_cents: i64) -> i64 {
    match pay {
        Pay::Local => 0,
        Pay::Pix | Pay::Card if b.deposit_bp > 0 => deposit_cents(total_cents, b.deposit_bp),
        Pay::Pix | Pay::Card => total_cents,
    }
}

/// Inícios dos serviços em sequência a partir de `start`.
#[must_use]
pub fn sequence(start: i64, durations: &[i64]) -> Vec<i64> {
    let mut t = start;
    durations
        .iter()
        .map(|d| {
            let s = t;
            t += d;
            s
        })
        .collect()
}

/// Horário de funcionamento de cada dia (domingo = 0) a partir dos
/// expedientes das profissionais: do primeiro início ao último fim.
#[must_use]
pub fn opening_hours(days: &[[Vec<Interval>; 7]]) -> [Option<(i64, i64)>; 7] {
    let mut out = [None; 7];
    for (d, slot) in out.iter_mut().enumerate() {
        let all: Vec<Interval> = days.iter().flat_map(|p| p[d].iter().copied()).collect();
        let lo = all.iter().map(|i| i.start).min();
        let hi = all.iter().map(|i| i.end).max();
        if let (Some(lo), Some(hi)) = (lo, hi) {
            *slot = Some((lo, hi));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinal_e_formas() {
        assert_eq!(deposit_cents(10_000, 3_000), 3_000);
        assert_eq!(deposit_cents(9_999, 3_000), 3_000);
        assert_eq!(deposit_cents(10_001, 5_000), 5_001);
        assert_eq!(deposit_cents(10_000, 0), 0);
        let mut b = BookingSettings {
            pay_pix: true,
            ..BookingSettings::default()
        };
        assert_eq!(options(&b, true, false), vec![Pay::Local, Pay::Pix]);
        assert_eq!(options(&b, false, false), vec![Pay::Local]);
        assert_eq!(due_now(&b, Pay::Pix, 12_000), 12_000);
        b.deposit_bp = 2_500;
        assert_eq!(options(&b, true, true), vec![Pay::Pix]);
        assert_eq!(due_now(&b, Pay::Pix, 12_000), 3_000);
        assert_eq!(due_now(&b, Pay::Local, 12_000), 0);
    }

    #[test]
    fn regras_validam() {
        assert!(validate_booking(&BookingSettings::default()).is_ok());
        let b = BookingSettings {
            deposit_bp: 3_000,
            ..BookingSettings::default()
        };
        assert_eq!(validate_booking(&b).unwrap_err().0, "deposit_bp");
        let b = BookingSettings {
            deposit_bp: 3_300,
            pay_pix: true,
            ..BookingSettings::default()
        };
        assert!(validate_booking(&b).is_err());
        let b = BookingSettings {
            max_services: 0,
            ..BookingSettings::default()
        };
        assert!(validate_booking(&b).is_err());
        let mut p = PublicPage {
            instagram: "@salao.ipe".into(),
            ..PublicPage::default()
        };
        assert!(validate_page(&p).is_ok());
        p.instagram = "salão ipê".into();
        assert_eq!(validate_page(&p).unwrap_err().0, "instagram");
        p.instagram.clear();
        p.amenities = vec![" ".into()];
        assert!(validate_page(&p).is_err());
    }

    #[test]
    fn sequencia_e_horarios() {
        assert_eq!(sequence(600, &[60, 30, 45]), vec![600, 660, 690]);
        let a: [Vec<Interval>; 7] = std::array::from_fn(|d| {
            if d == 0 {
                vec![]
            } else {
                vec![Interval::new(540, 720), Interval::new(780, 1080)]
            }
        });
        let b: [Vec<Interval>; 7] = std::array::from_fn(|_| vec![Interval::new(600, 1200)]);
        let h = opening_hours(&[a, b]);
        assert_eq!(h[0], Some((600, 1200)));
        assert_eq!(h[1], Some((540, 1200)));
        assert_eq!(opening_hours(&[])[3], None);
    }
}
