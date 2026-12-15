//! Google e Instagram (MK-13): Reserve with Google (o Google consulta
//! horários e marca pelo nosso booking server), link de agendamento no
//! Perfil da Empresa e botão Reservar do Instagram. Aqui ficam as regras
//! puras: o que o salão precisa ter para entrar, os feeds no formato do
//! Actions Center e os links com a origem marcada.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    GoogleBooking,
    GoogleProfile,
    Instagram,
}

impl Channel {
    pub const ALL: [Self; 3] = [Self::GoogleBooking, Self::GoogleProfile, Self::Instagram];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GoogleBooking => "google_booking",
            Self::GoogleProfile => "google_profile",
            Self::Instagram => "instagram",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// Origem gravada no agendamento.
    #[must_use]
    pub fn origin(self) -> &'static str {
        match self {
            Self::GoogleBooking | Self::GoogleProfile => "google",
            Self::Instagram => "instagram",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::GoogleBooking => "Reserve with Google",
            Self::GoogleProfile => "Perfil da Empresa no Google",
            Self::Instagram => "Botão Reservar do Instagram",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub google_booking: bool,
    pub google_profile: bool,
    pub instagram: bool,
}

impl Settings {
    #[must_use]
    pub fn on(&self, c: Channel) -> bool {
        match c {
            Channel::GoogleBooking => self.google_booking,
            Channel::GoogleProfile => self.google_profile,
            Channel::Instagram => self.instagram,
        }
    }
}

/// Endereço do salão (mesmas chaves da tela Empresa).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Address {
    pub cep: String,
    pub street: String,
    pub number: String,
    pub complement: String,
    pub district: String,
    pub city: String,
    pub state: String,
}

impl Address {
    #[must_use]
    pub fn from_json(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    #[must_use]
    pub fn complete(&self) -> bool {
        [&self.street, &self.number, &self.city, &self.state]
            .iter()
            .all(|s| !s.trim().is_empty())
            && self.cep.chars().filter(char::is_ascii_digit).count() == 8
    }
    #[must_use]
    pub fn line(&self) -> String {
        let mut s = format!("{}, {}", self.street.trim(), self.number.trim());
        if !self.complement.trim().is_empty() {
            s.push_str(" - ");
            s.push_str(self.complement.trim());
        }
        if !self.district.trim().is_empty() {
            s.push_str(", ");
            s.push_str(self.district.trim());
        }
        s
    }
}

/// O que o salão tem hoje (para a lista de pendências).
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub page_enabled: bool,
    pub booking_enabled: bool,
    pub address: Address,
    pub phone: Option<String>,
    pub online_services: usize,
    pub online_professionals: usize,
    /// Reserva sem pagamento no salão (Google exige pagamento pelo parceiro).
    pub requires_prepay: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub key: &'static str,
    pub ok: bool,
    pub label: &'static str,
    /// Onde resolver na tela.
    pub fix: &'static str,
    /// Canais que dependem deste item.
    pub needed_by: Vec<Channel>,
}

#[must_use]
pub fn readiness(f: &Facts) -> Vec<Check> {
    use Channel::{GoogleBooking as G, GoogleProfile as P, Instagram as I};
    vec![
        Check {
            key: "page",
            ok: f.page_enabled,
            label: "Página do salão publicada",
            fix: "/marketing?visao=pagina",
            needed_by: vec![G, P, I],
        },
        Check {
            key: "booking",
            ok: f.booking_enabled,
            label: "Reserva online ligada",
            fix: "/marketing?visao=pagina",
            needed_by: vec![G, P, I],
        },
        Check {
            key: "services",
            ok: f.online_services > 0,
            label: "Serviços na agenda online",
            fix: "/catalogo",
            needed_by: vec![G, P, I],
        },
        Check {
            key: "professionals",
            ok: f.online_professionals > 0,
            label: "Profissionais na agenda online",
            fix: "/equipe",
            needed_by: vec![G, P, I],
        },
        Check {
            key: "address",
            ok: f.address.complete(),
            label: "Endereço completo com CEP",
            fix: "/ajustes/empresa",
            needed_by: vec![G, P],
        },
        Check {
            key: "phone",
            ok: f.phone.as_deref().is_some_and(|p| !p.trim().is_empty()),
            label: "Telefone do salão",
            fix: "/ajustes/empresa",
            needed_by: vec![G, P],
        },
        Check {
            key: "local_pay",
            ok: !f.requires_prepay,
            label: "Reserva aceita pagar no salão",
            fix: "/marketing?visao=pagina",
            needed_by: vec![G],
        },
    ]
}

/// Itens que faltam para ligar o canal.
#[must_use]
pub fn missing(checks: &[Check], c: Channel) -> Vec<&'static str> {
    checks
        .iter()
        .filter(|k| !k.ok && k.needed_by.contains(&c))
        .map(|k| k.label)
        .collect()
}

/// Link da página de agendamento com a origem marcada.
#[must_use]
pub fn link(domain: &str, slug: &str, c: Channel) -> String {
    let src = match c {
        Channel::GoogleBooking | Channel::GoogleProfile => "google",
        Channel::Instagram => "instagram",
    };
    format!("https://{domain}/s/{slug}?origem={src}")
}

/// Origem aceita na reserva pela página (`?origem=`).
#[must_use]
pub fn origin_from_source(s: Option<&str>) -> &'static str {
    match s {
        Some("google") => "google",
        Some("instagram") => "instagram",
        _ => "online",
    }
}

// ---- Feeds do Actions Center (Maps Booking v3) ----

#[derive(Debug, Clone)]
pub struct Merchant<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub phone: &'a str,
    pub url: String,
    pub category: &'a str,
    pub address: &'a Address,
}

#[must_use]
pub fn category(business_type: &str) -> &'static str {
    match business_type {
        "barbershop" => "barber_shop",
        "nails" => "nail_salon",
        "spa" => "spa",
        "aesthetics" => "beauty_salon",
        _ => "hair_salon",
    }
}

#[must_use]
pub fn merchant_feed(m: &Merchant<'_>) -> Value {
    json!({
        "merchant_id": m.id,
        "name": m.name,
        "telephone": m.phone,
        "url": m.url,
        "category": m.category,
        "geo": {"address": {
            "country": "BR",
            "locality": m.address.city.trim(),
            "region": m.address.state.trim(),
            "postal_code": m.address.cep.chars().filter(char::is_ascii_digit).collect::<String>(),
            "street_address": m.address.line(),
        }},
    })
}

#[derive(Debug, Clone)]
pub struct FeedService<'a> {
    pub id: String,
    pub name: &'a str,
    pub price_cents: i64,
    pub price_type: &'a str,
    pub duration_min: i32,
}

/// Preço em micros (R$ 1,00 = 1.000.000). "Sob consulta" vai sem preço.
#[must_use]
pub fn service_feed(
    merchant_id: &str,
    s: &FeedService<'_>,
    max_days: i32,
    min_notice_min: i32,
    cancel_hours: i32,
) -> Value {
    let mut v = json!({
        "merchant_id": merchant_id,
        "service_id": s.id,
        "name": s.name,
        "rules": {
            "min_advance_online_canceling": i64::from(cancel_hours) * 3600,
            "min_advance_booking": i64::from(min_notice_min) * 60,
        },
        "scheduling_rules": {"max_advance_booking_sec": i64::from(max_days) * 86_400},
        "prepayment_type": "NOT_SUPPORTED",
        "duration_sec": i64::from(s.duration_min) * 60,
    });
    if s.price_type != "on_request" {
        v["price"] = json!({"price_micros": s.price_cents * 10_000, "currency_code": "BRL"});
        if s.price_type == "from" {
            v["price_interpretation"] = json!("NOT_DISPLAYED");
        }
    }
    v
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub start_sec: i64,
    pub duration_sec: i64,
    pub staff_id: String,
    pub staff_name: String,
}

#[must_use]
pub fn availability_feed(merchant_id: &str, service_id: &str, spots: &[Spot]) -> Vec<Value> {
    spots
        .iter()
        .map(|s| {
            json!({
                "merchant_id": merchant_id,
                "service_id": service_id,
                "start_sec": s.start_sec,
                "duration_sec": s.duration_sec,
                "spots_open": 1,
                "resources": {"staff_id": s.staff_id, "staff_name": s.staff_name},
            })
        })
        .collect()
}

/// Nome e telefone vindos do Google (sem nome, usa "Cliente do Google").
#[must_use]
pub fn user_name(given: &str, family: &str) -> String {
    let n = format!("{} {}", given.trim(), family.trim())
        .trim()
        .to_owned();
    if n.chars().count() < 2 {
        "Cliente do Google".into()
    } else {
        n.chars().take(160).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr() -> Address {
        Address {
            cep: "30130-010".into(),
            street: "Rua da Bahia".into(),
            number: "1200".into(),
            complement: "Sala 3".into(),
            district: "Centro".into(),
            city: "Belo Horizonte".into(),
            state: "MG".into(),
        }
    }

    #[test]
    fn pendencias_por_canal() {
        let f = Facts {
            page_enabled: true,
            booking_enabled: true,
            online_services: 2,
            online_professionals: 1,
            ..Facts::default()
        };
        let c = readiness(&f);
        // Instagram só precisa da página e da reserva.
        assert!(missing(&c, Channel::Instagram).is_empty());
        let g = missing(&c, Channel::GoogleBooking);
        assert_eq!(g, vec!["Endereço completo com CEP", "Telefone do salão"]);
        let f2 = Facts {
            address: addr(),
            phone: Some("+5531999990000".into()),
            requires_prepay: true,
            ..f
        };
        let c2 = readiness(&f2);
        assert!(missing(&c2, Channel::GoogleProfile).is_empty());
        assert_eq!(
            missing(&c2, Channel::GoogleBooking),
            vec!["Reserva aceita pagar no salão"]
        );
    }

    #[test]
    fn feeds_e_links() {
        let a = addr();
        assert!(a.complete());
        assert_eq!(a.line(), "Rua da Bahia, 1200 - Sala 3, Centro");
        let m = merchant_feed(&Merchant {
            id: "ipe",
            name: "Studio Ipê",
            phone: "+5531999990000",
            url: link("x.com", "ipe", Channel::GoogleBooking),
            category: category("salon"),
            address: &a,
        });
        assert_eq!(m["geo"]["address"]["postal_code"], "30130010");
        assert_eq!(m["url"], "https://x.com/s/ipe?origem=google");
        assert_eq!(m["category"], "hair_salon");
        let s = service_feed(
            "ipe",
            &FeedService {
                id: "s1".into(),
                name: "Corte",
                price_cents: 12_000,
                price_type: "fixed",
                duration_min: 60,
            },
            30,
            120,
            12,
        );
        assert_eq!(s["price"]["price_micros"], 120_000_000);
        assert_eq!(s["duration_sec"], 3600);
        assert_eq!(s["rules"]["min_advance_booking"], 7200);
        let s2 = service_feed(
            "ipe",
            &FeedService {
                id: "s2".into(),
                name: "Noiva",
                price_cents: 0,
                price_type: "on_request",
                duration_min: 180,
            },
            30,
            120,
            12,
        );
        assert!(s2.get("price").is_none());
        let av = availability_feed(
            "ipe",
            "s1",
            &[Spot {
                start_sec: 100,
                duration_sec: 3600,
                staff_id: "p".into(),
                staff_name: "Ana".into(),
            }],
        );
        assert_eq!(av[0]["resources"]["staff_name"], "Ana");
        assert_eq!(origin_from_source(Some("instagram")), "instagram");
        assert_eq!(origin_from_source(Some("x")), "online");
        assert_eq!(user_name(" ", ""), "Cliente do Google");
        assert_eq!(Channel::parse("instagram"), Some(Channel::Instagram));
    }
}
