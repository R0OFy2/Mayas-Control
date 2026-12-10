//! Autenticação e contexto da requisição.
//!
//! - Senhas em Argon2id (seção 8.2).
//! - Sessão em cookie `HttpOnly` (`mayas_session`) ou `Authorization: Bearer`
//!   (apps e integrações). O banco guarda só o SHA-256 do token.
//! - [`Ctx`] é o extrator usado pelas rotas autenticadas: resolve a sessão,
//!   abre a [`TenantTx`] do salão e carrega as permissões efetivas.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, header};
use mayas_db::TenantTx;
use mayas_db::repo::{
    access_profiles, audit, integrations, professionals, sessions, tenants, users,
};
use mayas_domain::access::{Action, Grants, Module, PermissionMatrix, Scope, tenant_can_write};
use mayas_domain::account::TenantStatus;
use mayas_domain::people::Role;
use mayas_domain::{ProfessionalId, TenantId, UserId};
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{ApiError, AppState};

pub const COOKIE: &str = "mayas_session";
pub const SESSION_DAYS: i64 = 30;

pub fn hash_password(raw: &str) -> Result<String, ApiError> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| ApiError::Internal)?;
    let salt = SaltString::encode_b64(&salt).map_err(|_| ApiError::Internal)?;
    Argon2::default()
        .hash_password(raw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiError::Internal)
}

#[must_use]
pub fn verify_password(raw: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| {
        Argon2::default()
            .verify_password(raw.as_bytes(), &h)
            .is_ok()
    })
}

/// Hash fixo usado quando o e-mail não existe, para o tempo de resposta não
/// revelar quais e-mails têm conta.
pub fn dummy_verify(raw: &str) {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let phc = DUMMY.get_or_init(|| hash_password("mayas-dummy-password").unwrap_or_default());
    let _ = verify_password(raw, phc);
}

/// Token aleatório de 32 bytes em hexadecimal.
pub fn new_token() -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::Internal)?;
    Ok(hex::encode(bytes))
}

#[must_use]
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn session_cookie(token: &str, secure: bool) -> HeaderValue {
    let max_age = SESSION_DAYS * 24 * 3600;
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[must_use]
pub fn clear_cookie() -> HeaderValue {
    HeaderValue::from_static("mayas_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

/// Token da requisição: cookie ou cabeçalho `Authorization: Bearer`.
#[must_use]
pub fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.trim().to_owned());
    }
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
        .filter(|v| !v.is_empty())
}

#[must_use]
pub fn client_ip(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_owned())
}

/// Limitador simples de tentativas de login (força bruta, seção 8.2):
/// no máximo `max` falhas por chave numa janela.
pub struct Limiter {
    max: usize,
    window: Duration,
    hits: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Limiter {
    #[must_use]
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            hits: Mutex::new(HashMap::new()),
        }
    }

    fn prune(&self, v: &mut Vec<Instant>) {
        let now = Instant::now();
        v.retain(|t| now.duration_since(*t) < self.window);
    }

    #[must_use]
    pub fn is_blocked(&self, key: &str) -> bool {
        let mut map = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(v) = map.get_mut(key) else {
            return false;
        };
        self.prune(v);
        v.len() >= self.max
    }

    pub fn fail(&self, key: &str) {
        let mut map = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.len() > 50_000 {
            map.clear();
        }
        let v = map.entry(key.to_owned()).or_default();
        self.prune(v);
        v.push(Instant::now());
    }

    pub fn reset(&self, key: &str) {
        let mut map = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(key);
    }
}

/// Contexto autenticado de uma requisição.
pub struct Ctx {
    pub tx: TenantTx,
    pub session_id: Uuid,
    pub user: users::User,
    pub grants: Grants,
    pub tenant_status: TenantStatus,
    /// Profissional ligado ao usuário (escopo "somente os seus").
    pub professional_id: Option<ProfessionalId>,
    /// Chave de API usada, quando a requisição não vem de uma sessão.
    pub api_key_id: Option<Uuid>,
    /// Membro da equipe Mayas em sessão de suporte autorizada pelo dono.
    pub support_staff: Option<Uuid>,
    pub state: AppState,
}

impl Ctx {
    #[must_use]
    pub fn tenant(&self) -> TenantId {
        self.tx.tenant()
    }

    #[must_use]
    pub fn user_id(&self) -> UserId {
        self.user.id
    }

    /// Exige a permissão. Ações de escrita também passam pela regra de
    /// assinatura (CF-05).
    pub fn require(&self, module: Module, action: Action) -> Result<(), ApiError> {
        if !self.grants.allows(module, action) {
            return Err(ApiError::Forbidden);
        }
        if action.is_write() && !tenant_can_write(self.tenant_status, module) {
            return Err(ApiError::ReadOnly);
        }
        Ok(())
    }

    #[must_use]
    pub fn can(&self, module: Module, action: Action) -> bool {
        self.grants.allows(module, action)
    }

    #[must_use]
    pub fn scope(&self, module: Module) -> Scope {
        self.grants.scope(module)
    }

    /// Profissional a que o escopo "somente os seus" se restringe, ou `None`
    /// quando o usuário vê todos. Usuário sem profissional ligado e sem
    /// "ver todos" recebe um id que não casa com nada.
    #[must_use]
    pub fn own_professional_filter(&self, module: Module) -> Option<Uuid> {
        match self.scope(module) {
            Scope::All => None,
            Scope::Own => Some(
                self.professional_id
                    .map_or_else(Uuid::nil, ProfessionalId::into_uuid),
            ),
        }
    }

    /// Só o proprietário mexe em assinatura e permissões. O suporte Mayas,
    /// mesmo entrando pela conta do dono, nunca passa daqui.
    pub fn require_owner(&self) -> Result<(), ApiError> {
        if self.grants.is_owner() && self.support_staff.is_none() {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Grava um evento de auditoria em nome do usuário.
    pub async fn audit<B: Serialize, A: Serialize>(
        &mut self,
        action: &str,
        entity_type: &str,
        entity_id: Option<Uuid>,
        before: Option<&B>,
        after: Option<&A>,
    ) -> Result<(), ApiError> {
        let actor = Some(self.user.id);
        audit::log(
            &mut self.tx,
            actor,
            action,
            entity_type,
            entity_id,
            before,
            after,
        )
        .await?;
        Ok(())
    }

    pub async fn commit(self) -> Result<(), ApiError> {
        self.tx.commit().await?;
        Ok(())
    }
}

/// Usado como `None::<&()>` em auditorias sem "antes" ou "depois".
pub const NONE: Option<&()> = None;

impl FromRequestParts<AppState> for Ctx {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = token_from_headers(&parts.headers).ok_or(ApiError::Unauthorized)?;
        if token.starts_with(mayas_domain::integration::KEY_PREFIX) {
            // Senha, sessões e preferências são da pessoa, não da integração.
            let path = parts.uri.path().trim_start_matches("/api");
            if ["/auth", "/me", "/subscription", "/integrations"]
                .iter()
                .any(|p| path.starts_with(p))
            {
                return Err(ApiError::Forbidden);
            }
            return Self::from_api_key(&token, state).await;
        }
        let session = sessions::resolve(&state.pool, &token_hash(&token))
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let mut tx = TenantTx::begin(&state.pool, session.tenant_id.into()).await?;
        if let Some(staff) = session.staff_id {
            sessions::act_as_staff(&mut tx, staff).await?;
        }
        let user = users::get(&mut tx, session.user_id.into())
            .await?
            .filter(|u| u.active)
            .ok_or(ApiError::Unauthorized)?;
        let tenant = tenants::current(&mut tx)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let profile = match user.access_profile_id {
            Some(id) => access_profiles::get(&mut tx, id).await?.map(|p| p.matrix.0),
            None => None,
        };
        let grants = Grants::resolve(user.role, profile, user.permissions_override.clone());
        let professional_id = professionals::for_user(&mut tx, user.id)
            .await?
            .map(|p| p.id);
        Ok(Self {
            tx,
            session_id: session.id,
            user,
            grants,
            tenant_status: tenant.status,
            professional_id,
            api_key_id: None,
            support_staff: session.staff_id,
            state: state.clone(),
        })
    }
}

impl Ctx {
    /// Integração por chave de API (PL-02): age em nome de quem criou a
    /// chave, com as permissões da chave. Nunca é proprietário.
    async fn from_api_key(token: &str, state: &AppState) -> Result<Self, ApiError> {
        let (tenant_id, key_id) = integrations::key_by_hash(&state.pool, &token_hash(token))
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let bucket = key_id.to_string();
        if state.api_limiter.is_blocked(&bucket) {
            return Err(ApiError::TooManyRequests);
        }
        state.api_limiter.fail(&bucket);
        let mut tx = TenantTx::begin(&state.pool, tenant_id.into()).await?;
        let key = integrations::use_key(&mut tx, key_id)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let user = users::get(&mut tx, key.created_by.into())
            .await?
            .filter(|u| u.active)
            .ok_or(ApiError::Unauthorized)?;
        let tenant = tenants::current(&mut tx)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let matrix: PermissionMatrix =
            serde_json::from_value(key.permissions).map_err(|_| ApiError::Unauthorized)?;
        // Uma chave nunca pode mais do que quem a criou.
        let creator = {
            let profile = match user.access_profile_id {
                Some(id) => access_profiles::get(&mut tx, id).await?.map(|p| p.matrix.0),
                None => None,
            };
            Grants::resolve(user.role, profile, user.permissions_override.clone())
        };
        let mut allowed = PermissionMatrix::new();
        for module in Module::ALL {
            let actions: Vec<Action> = matrix
                .actions(module)
                .into_iter()
                .filter(|a| creator.allows(module, *a))
                .collect();
            allowed.set(module, &actions);
        }
        let role = if user.role == Role::Owner {
            Role::Manager
        } else {
            user.role
        };
        integrations::act_as_key(&mut tx, key_id).await?;
        Ok(Self {
            tx,
            session_id: Uuid::nil(),
            user,
            grants: Grants::resolve(role, Some(allowed), None),
            tenant_status: tenant.status,
            professional_id: None,
            api_key_id: Some(key_id),
            support_staff: None,
            state: state.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senha_confere_so_com_a_certa() {
        let h = hash_password("ipê roxo 2026").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("ipê roxo 2026", &h));
        assert!(!verify_password("ipe roxo 2026", &h));
        assert!(!verify_password("x", "lixo"));
    }

    #[test]
    fn token_vem_do_cookie_ou_bearer() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; mayas_session=abc; b=2"),
        );
        assert_eq!(token_from_headers(&h).as_deref(), Some("abc"));
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer xyz"),
        );
        assert_eq!(token_from_headers(&h).as_deref(), Some("xyz"));
    }

    #[test]
    fn limitador_bloqueia_depois_de_n_falhas() {
        let l = Limiter::new(3, Duration::from_secs(60));
        for _ in 0..3 {
            assert!(!l.is_blocked("k"));
            l.fail("k");
        }
        assert!(l.is_blocked("k"));
        l.reset("k");
        assert!(!l.is_blocked("k"));
    }
}
