//! Saída para a impressora: rede (porta 9100), arquivo de dispositivo
//! (USB/serial no Linux e macOS, compartilhamento no Windows) ou memória
//! (testes e modo demonstração).

use std::io::Write;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::escpos::Paper;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrinterConfig {
    /// Sem impressora: as telas escondem o botão de imprimir.
    None,
    /// Impressora de rede (Ethernet/Wi-Fi), ex.: `192.168.0.50:9100`.
    Network { address: String, paper: Paper },
    /// Caminho do dispositivo: `/dev/usb/lp0`, `COM3` ou `\\\\PC\\Termica`.
    Device { path: String, paper: Paper },
    /// Guarda os bytes na memória (demonstração e testes).
    Memory { paper: Paper },
}

impl PrinterConfig {
    #[must_use]
    pub const fn paper(&self) -> Option<Paper> {
        match self {
            Self::None => None,
            Self::Network { paper, .. } | Self::Device { paper, .. } | Self::Memory { paper } => {
                Some(*paper)
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PrintError {
    #[error("Nenhuma impressora configurada.")]
    NotConfigured,
    #[error("Endereço da impressora inválido: {0}")]
    BadAddress(String),
    #[error("A impressora não respondeu: {0}")]
    Io(#[from] std::io::Error),
}

/// Últimos documentos do modo memória (para conferir na tela e nos testes).
#[derive(Debug, Clone, Default)]
pub struct Spool(pub Arc<Mutex<Vec<Vec<u8>>>>);

impl Spool {
    #[must_use]
    pub fn take(&self) -> Vec<Vec<u8>> {
        self.0
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
    #[must_use]
    pub fn last(&self) -> Option<Vec<u8>> {
        self.0.lock().ok().and_then(|v| v.last().cloned())
    }
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.lock().map(|v| v.len()).unwrap_or(0)
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Envia os bytes; bloqueia (chame em `spawn_blocking`).
///
/// # Errors
/// Impressora não configurada, endereço inválido ou falha de E/S.
pub fn send(cfg: &PrinterConfig, spool: &Spool, bytes: &[u8]) -> Result<(), PrintError> {
    match cfg {
        PrinterConfig::None => Err(PrintError::NotConfigured),
        PrinterConfig::Network { address, .. } => {
            let addr = resolve(address)?;
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
            s.set_write_timeout(Some(Duration::from_secs(5)))?;
            s.write_all(bytes)?;
            s.flush()?;
            Ok(())
        }
        PrinterConfig::Device { path, .. } => {
            let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
            f.write_all(bytes)?;
            f.flush()?;
            Ok(())
        }
        PrinterConfig::Memory { .. } => {
            if let Ok(mut v) = spool.0.lock() {
                v.push(bytes.to_vec());
                let n = v.len();
                if n > 20 {
                    v.drain(..n - 20);
                }
            }
            Ok(())
        }
    }
}

fn resolve(address: &str) -> Result<SocketAddr, PrintError> {
    let a = if address.contains(':') {
        address.to_string()
    } else {
        format!("{address}:9100")
    };
    a.to_socket_addrs()
        .map_err(|_| PrintError::BadAddress(address.into()))?
        .next()
        .ok_or_else(|| PrintError::BadAddress(address.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn rede_porta_9100() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut b = Vec::new();
            c.read_to_end(&mut b).unwrap();
            b
        });
        let cfg = PrinterConfig::Network {
            address: format!("127.0.0.1:{port}"),
            paper: Paper::Mm80,
        };
        send(&cfg, &Spool::default(), b"ola").unwrap();
        assert_eq!(h.join().unwrap(), b"ola");
    }

    #[test]
    fn erros_e_memoria() {
        assert!(matches!(
            send(&PrinterConfig::None, &Spool::default(), b"x"),
            Err(PrintError::NotConfigured)
        ));
        let bad = PrinterConfig::Network {
            address: "nao existe".into(),
            paper: Paper::Mm58,
        };
        assert!(send(&bad, &Spool::default(), b"x").is_err());
        let s = Spool::default();
        let m = PrinterConfig::Memory { paper: Paper::Mm58 };
        for _ in 0..25 {
            send(&m, &s, b"x").unwrap();
        }
        assert_eq!(s.len(), 20);
        let dev = PrinterConfig::Device {
            path: "/caminho/que/nao/existe".into(),
            paper: Paper::Mm58,
        };
        assert!(matches!(send(&dev, &s, b"x"), Err(PrintError::Io(_))));
    }
}
