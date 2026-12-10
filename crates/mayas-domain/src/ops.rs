//! Operação da plataforma (seção 4.5, PL-05): feature flags, acesso de
//! suporte e página de status.

/// Partes do sistema mostradas na página de status.
pub const COMPONENTS: &[(&str, &str)] = &[
    ("app", "Sistema (agenda, comandas, financeiro)"),
    ("booking", "Página do salão e reserva online"),
    ("messages", "Mensagens (WhatsApp, SMS e e-mail)"),
    ("payments", "Pagamentos (Pix e cartão)"),
    ("api", "API e webhooks"),
];

#[must_use]
pub fn is_component(c: &str) -> bool {
    COMPONENTS.iter().any(|(k, _)| *k == c)
}

pub const IMPACTS: [&str; 3] = ["minor", "major", "maintenance"];
pub const INCIDENT_STATUS: [&str; 5] = [
    "scheduled",
    "investigating",
    "identified",
    "monitoring",
    "resolved",
];

/// Situação de uma parte do sistema, do melhor para o pior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Health {
    Operational,
    Maintenance,
    Degraded,
    Outage,
}

impl Health {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Maintenance => "maintenance",
            Self::Degraded => "degraded",
            Self::Outage => "outage",
        }
    }

    /// Efeito de um incidente aberto. Manutenção agendada ainda não começou.
    #[must_use]
    pub fn from_incident(impact: &str, status: &str) -> Self {
        match (impact, status) {
            (_, "resolved" | "scheduled") => Self::Operational,
            ("major", _) => Self::Outage,
            ("maintenance", _) => Self::Maintenance,
            _ => Self::Degraded,
        }
    }
}

/// Situação de cada parte e geral, a partir dos incidentes abertos
/// `(impacto, status, partes)`.
#[must_use]
pub fn health<'a>(
    open: impl IntoIterator<Item = (&'a str, &'a str, &'a [String])>,
) -> (Health, Vec<(&'static str, Health)>) {
    let mut parts: Vec<(&'static str, Health)> = COMPONENTS
        .iter()
        .map(|(k, _)| (*k, Health::Operational))
        .collect();
    for (impact, status, comps) in open {
        let h = Health::from_incident(impact, status);
        for (k, cur) in &mut parts {
            if comps.iter().any(|c| c == k) && h > *cur {
                *cur = h;
            }
        }
    }
    let overall = parts
        .iter()
        .map(|(_, h)| *h)
        .max()
        .unwrap_or(Health::Operational);
    (overall, parts)
}

/// Uma flag para um salão: ajuste do salão vence; depois ligada para todos,
/// ligada para o plano, ou dentro da porcentagem de liberação gradual.
#[must_use]
pub fn flag_enabled(
    enabled: bool,
    plans: &[String],
    rollout_pct: i32,
    key: &str,
    tenant: uuid::Uuid,
    plan: &str,
    tenant_override: Option<bool>,
) -> bool {
    if let Some(v) = tenant_override {
        return v;
    }
    if enabled || plans.iter().any(|p| p == plan) {
        return true;
    }
    rollout_pct > 0 && bucket(key, tenant) < u32::try_from(rollout_pct).unwrap_or(0)
}

/// Balde estável de 0 a 99 para o par flag + salão (FNV-1a), para que a
/// liberação gradual pegue sempre os mesmos salões e cresça sem embaralhar.
#[must_use]
pub fn bucket(key: &str, tenant: uuid::Uuid) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in key.bytes().chain(tenant.as_bytes().iter().copied()) {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h % 100
}

/// Prazos que o dono pode dar ao suporte, em horas.
pub const SUPPORT_HOURS: [i64; 3] = [24, 72, 168];
/// Duração de uma sessão de suporte (não passa do prazo autorizado).
pub const SUPPORT_SESSION_HOURS: i64 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn situacao_pega_o_pior_incidente_aberto() {
        let a = vec!["messages".to_owned()];
        let b = vec!["messages".to_owned(), "api".to_owned()];
        let c = vec!["app".to_owned()];
        let (overall, parts) = health([
            ("minor", "investigating", a.as_slice()),
            ("major", "identified", b.as_slice()),
            ("major", "resolved", c.as_slice()),
        ]);
        assert_eq!(overall, Health::Outage);
        let get = |k: &str| parts.iter().find(|(p, _)| *p == k).unwrap().1;
        assert_eq!(get("messages"), Health::Outage);
        assert_eq!(get("api"), Health::Outage);
        assert_eq!(get("app"), Health::Operational);
        let (o, _) = health([("maintenance", "scheduled", c.as_slice())]);
        assert_eq!(o, Health::Operational);
        let (o, _) = health([("maintenance", "monitoring", c.as_slice())]);
        assert_eq!(o, Health::Maintenance);
    }

    #[test]
    fn flag_segue_ajuste_plano_e_porcentagem() {
        let t = uuid::Uuid::from_u128(42);
        let none: Vec<String> = vec![];
        let rede = vec!["rede".to_owned()];
        assert!(!flag_enabled(false, &none, 0, "x", t, "solo", None));
        assert!(flag_enabled(true, &none, 0, "x", t, "solo", None));
        assert!(!flag_enabled(true, &none, 0, "x", t, "solo", Some(false)));
        assert!(flag_enabled(false, &rede, 0, "x", t, "rede", None));
        assert!(!flag_enabled(false, &rede, 0, "x", t, "solo", None));
        assert!(flag_enabled(false, &none, 100, "x", t, "solo", None));
        // Liberação gradual cresce sem tirar quem já tinha.
        let ids: Vec<uuid::Uuid> = (0..1000).map(uuid::Uuid::from_u128).collect();
        let on = |pct| {
            ids.iter()
                .filter(|i| flag_enabled(false, &none, pct, "beta.x", **i, "solo", None))
                .count()
        };
        let (a, b) = (on(10), on(50));
        assert!((50..=150).contains(&a), "{a}");
        assert!(b > a);
        for i in &ids {
            if flag_enabled(false, &none, 10, "beta.x", *i, "solo", None) {
                assert!(flag_enabled(false, &none, 50, "beta.x", *i, "solo", None));
            }
        }
    }
}
