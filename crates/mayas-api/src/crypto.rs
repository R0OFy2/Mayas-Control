//! Cifra dos dados sensíveis em repouso (seção 8.3 do escopo): respostas de
//! anamnese e documentos assinados.
//!
//! AES-256-GCM (via `ring`, já usado pelo TLS). Cada valor guarda
//! `versão (1 byte) || nonce (12) || cifrado+tag`. O dado associado amarra o
//! valor ao salão e ao registro: copiar o cifrado para outra linha ou outro
//! salão faz a abertura falhar, em vez de mostrar dado alheio.

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use uuid::Uuid;

use crate::error::ApiError;

const VERSION: u8 = 1;

/// Chave usada só quando `DATA_KEY` não foi definida (desenvolvimento e testes).
const DEV_KEY: [u8; 32] = *b"mayas-dev-key-nao-use-em-prod!!!";

pub struct Sealer {
    key: LessSafeKey,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealer(..)")
    }
}

fn aad(tenant: Uuid, id: Uuid, purpose: &str) -> Vec<u8> {
    let mut a = Vec::with_capacity(40 + purpose.len());
    a.extend_from_slice(tenant.as_bytes());
    a.extend_from_slice(id.as_bytes());
    a.extend_from_slice(purpose.as_bytes());
    a
}

impl Sealer {
    /// # Panics
    /// Nunca: a chave tem sempre 32 bytes.
    #[must_use]
    pub fn new(key: Option<[u8; 32]>) -> Self {
        let raw = key.unwrap_or(DEV_KEY);
        let unbound = UnboundKey::new(&AES_256_GCM, &raw).expect("chave de 32 bytes");
        Self {
            key: LessSafeKey::new(unbound),
        }
    }

    /// Cifra `plain` amarrado a (salão, registro, finalidade).
    ///
    /// # Errors
    /// Falha do gerador aleatório do sistema.
    pub fn seal(
        &self,
        tenant: Uuid,
        id: Uuid,
        purpose: &str,
        plain: &[u8],
    ) -> Result<Vec<u8>, ApiError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce)
            .map_err(|e| internal(&format!("gerador aleatório indisponível: {e}")))?;
        let mut buf = plain.to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(tenant, id, purpose)),
                &mut buf,
            )
            .map_err(|_| internal("falha ao cifrar"))?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + buf.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&buf);
        Ok(out)
    }

    /// Abre um valor cifrado por [`Sealer::seal`].
    ///
    /// # Errors
    /// Chave errada, valor adulterado ou de outro registro.
    pub fn open(
        &self,
        tenant: Uuid,
        id: Uuid,
        purpose: &str,
        sealed: &[u8],
    ) -> Result<Vec<u8>, ApiError> {
        if sealed.len() < 1 + NONCE_LEN + 16 || sealed[0] != VERSION {
            return Err(internal("dado cifrado inválido"));
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&sealed[1..=NONCE_LEN]);
        let mut buf = sealed[1 + NONCE_LEN..].to_vec();
        let plain = self
            .key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(tenant, id, purpose)),
                &mut buf,
            )
            .map_err(|_| {
                internal("não foi possível abrir o dado cifrado (chave DATA_KEY trocada?)")
            })?;
        Ok(plain.to_vec())
    }

    /// Atalhos para JSON.
    ///
    /// # Errors
    /// Ver [`Sealer::seal`].
    pub fn seal_json<T: serde::Serialize>(
        &self,
        tenant: Uuid,
        id: Uuid,
        purpose: &str,
        v: &T,
    ) -> Result<Vec<u8>, ApiError> {
        let bytes = serde_json::to_vec(v).map_err(|e| internal(&e.to_string()))?;
        self.seal(tenant, id, purpose, &bytes)
    }

    /// # Errors
    /// Ver [`Sealer::open`].
    pub fn open_json<T: serde::de::DeserializeOwned>(
        &self,
        tenant: Uuid,
        id: Uuid,
        purpose: &str,
        sealed: &[u8],
    ) -> Result<T, ApiError> {
        let bytes = self.open(tenant, id, purpose, sealed)?;
        serde_json::from_slice(&bytes).map_err(|e| internal(&e.to_string()))
    }
}

fn internal(msg: &str) -> ApiError {
    tracing::error!(erro = msg, "cifra de dados sensíveis");
    ApiError::Internal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_e_abre_so_no_mesmo_registro() {
        let s = Sealer::new(Some([7u8; 32]));
        let (t, id) = (Uuid::now_v7(), Uuid::now_v7());
        let c = s
            .seal(t, id, "answers", "Alergia a amônia".as_bytes())
            .unwrap();
        assert!(!c.windows(7).any(|w| w == b"Alergia"));
        assert_eq!(
            s.open(t, id, "answers", &c).unwrap(),
            "Alergia a amônia".as_bytes()
        );
        // Outro registro, outro salão, outra finalidade, outra chave: falha.
        assert!(s.open(t, Uuid::now_v7(), "answers", &c).is_err());
        assert!(s.open(Uuid::now_v7(), id, "answers", &c).is_err());
        assert!(s.open(t, id, "body", &c).is_err());
        assert!(Sealer::new(None).open(t, id, "answers", &c).is_err());
        // Adulterado.
        let mut bad = c.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(s.open(t, id, "answers", &bad).is_err());
        assert!(s.open(t, id, "answers", &c[..10]).is_err());
        // Mesmo texto cifra diferente a cada vez (nonce novo).
        assert_ne!(
            c,
            s.seal(t, id, "answers", "Alergia a amônia".as_bytes())
                .unwrap()
        );
    }
}
