//! API pública e webhooks (PL-02): eventos publicados, chaves de API com
//! permissões próprias e regras de reenvio das entregas.

use crate::access::{Action, Module, PermissionMatrix};

/// Eventos que um webhook pode assinar. São as mesmas ações do log de
/// auditoria; o corpo leva o "depois" do evento.
pub const EVENTS: &[(&str, &str)] = &[
    ("appointment.created", "Agendamento criado"),
    (
        "appointment.online",
        "Agendamento feito pela página do salão",
    ),
    ("appointment.updated", "Agendamento alterado"),
    ("appointment.moved", "Agendamento remarcado"),
    ("appointment.status", "Status do agendamento mudou"),
    (
        "appointment.cancelled_by_client",
        "Cliente cancelou pelo link",
    ),
    ("appointment.deleted", "Agendamento excluído"),
    ("client.created", "Cliente cadastrada"),
    ("client.updated", "Cliente alterada"),
    ("client.deleted", "Cliente excluída"),
    ("order.opened", "Comanda aberta"),
    ("order.billed", "Comanda faturada"),
    ("order.cancelled", "Comanda cancelada"),
    ("finance.entry_created", "Lançamento financeiro criado"),
    ("finance.entry_settled", "Lançamento financeiro baixado"),
    ("package.sold", "Pacote vendido"),
    ("review.received", "Avaliação recebida"),
    ("professional.created", "Profissional cadastrada"),
    ("professional.updated", "Profissional alterada"),
];

#[must_use]
pub fn is_event(e: &str) -> bool {
    EVENTS.iter().any(|(k, _)| *k == e)
}

/// Prefixo visível das chaves de API.
pub const KEY_PREFIX: &str = "mk_";

/// Conjuntos de permissão de uma chave de API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPreset {
    /// Lê tudo, não altera nada.
    ReadOnly,
    /// Agenda e clientes completos, catálogo e equipe para leitura.
    Booking,
    /// O mesmo que a gerência, sem assinatura nem permissões.
    Full,
}

impl KeyPreset {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read_only" => Some(Self::ReadOnly),
            "booking" => Some(Self::Booking),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Booking => "booking",
            Self::Full => "full",
        }
    }

    #[must_use]
    pub fn matrix(self) -> PermissionMatrix {
        use Action::{Access as A, Create as C, Delete as D, Edit as E, ViewAll as V};
        let read = [A, V];
        match self {
            Self::ReadOnly => {
                let mut m = PermissionMatrix::new();
                for module in Module::ALL {
                    m.set(module, &read);
                }
                m
            }
            Self::Booking => PermissionMatrix::new()
                .with(Module::Agenda, &[A, C, E, D, V])
                .with(Module::Clients, &[A, C, E, V])
                .with(Module::Catalog, &read)
                .with(Module::Team, &read),
            Self::Full => PermissionMatrix::default_for(crate::people::Role::Manager),
        }
    }
}

/// Tentativas de entrega de um webhook antes de desistir.
pub const MAX_ATTEMPTS: i32 = 7;

/// Espera, em segundos, antes da próxima tentativa depois de `attempts`
/// falhas: 1 min, 5 min, 30 min, 2 h, 6 h e 24 h. `None` = desistir.
#[must_use]
pub fn retry_after(attempts: i32) -> Option<i64> {
    const STEPS: [i64; 6] = [60, 300, 1800, 7200, 21_600, 86_400];
    if attempts >= MAX_ATTEMPTS {
        return None;
    }
    let i = usize::try_from(attempts.max(1) - 1).unwrap_or(0);
    STEPS.get(i).copied()
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UrlError {
    #[error("Use um endereço que comece com https://")]
    NotHttps,
    #[error("Endereço inválido")]
    Invalid,
    #[error("Endereços internos ou locais não são aceitos")]
    Private,
}

/// Confere a URL de destino: só HTTPS, sem credenciais e sem endereços da
/// rede interna (evita que o servidor seja usado para alcançar a rede local).
pub fn check_url(url: &str) -> Result<(), UrlError> {
    let rest = url.strip_prefix("https://").ok_or(UrlError::NotHttps)?;
    if url.len() > 500 || url.chars().any(char::is_whitespace) {
        return Err(UrlError::Invalid);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(UrlError::Invalid);
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h)
    }
    .to_ascii_lowercase();
    if host.is_empty() {
        return Err(UrlError::Invalid);
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let private = match ip {
            std::net::IpAddr::V4(v) => {
                v.is_private()
                    || v.is_loopback()
                    || v.is_link_local()
                    || v.is_unspecified()
                    || v.is_broadcast()
                    || v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])
            }
            std::net::IpAddr::V6(v) => {
                v.is_loopback()
                    || v.is_unspecified()
                    || (v.segments()[0] & 0xfe00) == 0xfc00
                    || (v.segments()[0] & 0xffc0) == 0xfe80
            }
        };
        if private {
            return Err(UrlError::Private);
        }
        return Ok(());
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || !host.contains('.')
    {
        return Err(UrlError::Private);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_so_https_publico() {
        assert!(check_url("https://hooks.exemplo.com.br/mayas?x=1").is_ok());
        assert!(check_url("https://8.8.8.8/x").is_ok());
        assert_eq!(check_url("http://exemplo.com"), Err(UrlError::NotHttps));
        assert_eq!(check_url("https://localhost/x"), Err(UrlError::Private));
        assert_eq!(check_url("https://127.0.0.1:8080/"), Err(UrlError::Private));
        assert_eq!(check_url("https://10.0.0.5/"), Err(UrlError::Private));
        assert_eq!(check_url("https://192.168.1.1/"), Err(UrlError::Private));
        assert_eq!(
            check_url("https://169.254.169.254/"),
            Err(UrlError::Private)
        );
        assert_eq!(check_url("https://[::1]/"), Err(UrlError::Private));
        assert_eq!(check_url("https://servidor/"), Err(UrlError::Private));
        assert_eq!(
            check_url("https://a:b@exemplo.com/"),
            Err(UrlError::Invalid)
        );
        assert_eq!(check_url("https://"), Err(UrlError::Invalid));
    }

    #[test]
    fn reenvio_cresce_e_desiste() {
        assert_eq!(retry_after(1), Some(60));
        assert_eq!(retry_after(2), Some(300));
        assert_eq!(retry_after(6), Some(86_400));
        assert_eq!(retry_after(MAX_ATTEMPTS), None);
    }

    #[test]
    fn chave_somente_leitura_nao_escreve() {
        let m = KeyPreset::ReadOnly.matrix();
        assert!(m.allows(Module::Agenda, Action::Access));
        assert!(m.allows(Module::Finance, Action::ViewAll));
        assert!(!m.allows(Module::Agenda, Action::Create));
        let b = KeyPreset::Booking.matrix();
        assert!(b.allows(Module::Agenda, Action::Create));
        assert!(!b.allows(Module::Finance, Action::Access));
        assert!(is_event("order.billed"));
        assert!(!is_event("subscription.plan"));
    }
}
