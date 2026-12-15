//! Armazenamento de arquivos (fotos, documentos, PDFs).
//!
//! A V1 grava em disco local (pasta configurável, que no Windows Server
//! pode ficar num volume com backup). A interface é a mesma de um
//! armazenamento compatível com S3, que entra quando a hospedagem for
//! definida (seção 10.3).

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::ApiError;

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
}

/// Tamanho máximo de um arquivo enviado.
pub const MAX_UPLOAD: usize = 15 * 1024 * 1024;

impl Storage {
    #[must_use]
    pub fn local(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, key: &str) -> Result<PathBuf, ApiError> {
        // Chaves são geradas por nós (`<tenant>/<uuid>`); recusa qualquer outra coisa.
        if key.contains("..") || key.starts_with('/') || key.contains('\\') {
            return Err(ApiError::bad("Chave de arquivo inválida."));
        }
        Ok(self.root.join(key))
    }

    #[must_use]
    pub fn new_key(tenant: Uuid, id: Uuid) -> String {
        format!("{tenant}/{id}")
    }

    pub async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), ApiError> {
        let path = self.path(key)?;
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(io)?;
        }
        tokio::fs::write(&path, bytes).await.map_err(io)
    }

    pub async fn get(&self, key: &str) -> Result<Vec<u8>, ApiError> {
        tokio::fs::read(self.path(key)?).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::NotFound
            } else {
                io(e)
            }
        })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

fn io(e: std::io::Error) -> ApiError {
    tracing::error!(error = %e, "armazenamento de arquivos");
    ApiError::Internal
}

/// Tipos aceitos no upload (imagens e documentos comuns).
#[must_use]
pub fn allowed_content_type(ct: &str) -> bool {
    matches!(
        ct,
        "image/jpeg"
            | "image/png"
            | "image/webp"
            | "image/avif"
            | "image/heic"
            | "application/pdf"
            | "text/plain"
            | "text/csv"
    )
}
