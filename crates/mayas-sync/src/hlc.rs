//! Relógio lógico híbrido (HLC): hora de parede em milissegundos, contador
//! para desempatar no mesmo milissegundo e o aparelho de origem. Ordena os
//! lançamentos de aparelhos diferentes mesmo com os relógios um pouco
//! desencontrados, e nunca anda para trás.

use std::fmt;
use std::str::FromStr;

/// Quanto um relógio remoto pode estar à frente do local (1 hora). Acima
/// disso a operação é recusada, para um relógio errado não "puxar" o log.
pub const MAX_DRIFT_MS: u64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u16,
    /// Aparelho (derivado do id dele); só desempata.
    pub node: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HlcError {
    #[error("Relógio inválido: {0}")]
    Parse(String),
    #[error("O relógio do aparelho está adiantado demais.")]
    Drift,
    #[error("Contador do relógio esgotado.")]
    Overflow,
}

impl fmt::Display for Hlc {
    /// `0000019b0c0a0000-0003-00ab12cd`: texto que ordena igual ao valor.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:016x}-{:04x}-{:08x}",
            self.wall_ms, self.counter, self.node
        )
    }
}

impl FromStr for Hlc {
    type Err = HlcError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || HlcError::Parse(s.chars().take(40).collect());
        let mut it = s.split('-');
        let (w, c, n) = (
            it.next().ok_or_else(bad)?,
            it.next().ok_or_else(bad)?,
            it.next().ok_or_else(bad)?,
        );
        if it.next().is_some() || w.len() != 16 || c.len() != 4 || n.len() != 8 {
            return Err(bad());
        }
        Ok(Self {
            wall_ms: u64::from_str_radix(w, 16).map_err(|_| bad())?,
            counter: u16::from_str_radix(c, 16).map_err(|_| bad())?,
            node: u32::from_str_radix(n, 16).map_err(|_| bad())?,
        })
    }
}

/// Número do aparelho a partir do id (4 primeiros bytes do UUID v7 não
/// servem, são tempo: usamos os 4 últimos, que são aleatórios).
#[must_use]
pub fn node_of(device: uuid::Uuid) -> u32 {
    let b = device.as_bytes();
    u32::from_be_bytes([b[12], b[13], b[14], b[15]])
}

/// Relógio de um aparelho.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    last: Hlc,
}

impl Clock {
    #[must_use]
    pub const fn new(node: u32) -> Self {
        Self {
            last: Hlc {
                wall_ms: 0,
                counter: 0,
                node,
            },
        }
    }

    /// Continua de um valor já gravado (ao reabrir o app).
    #[must_use]
    pub const fn resume(last: Hlc) -> Self {
        Self { last }
    }

    #[must_use]
    pub const fn last(&self) -> Hlc {
        self.last
    }

    /// Marca um evento local.
    ///
    /// # Errors
    /// Contador esgotado (65 536 eventos no mesmo milissegundo).
    pub fn tick(&mut self, now_ms: u64) -> Result<Hlc, HlcError> {
        let wall = now_ms.max(self.last.wall_ms);
        let counter = if wall == self.last.wall_ms {
            self.last.counter.checked_add(1).ok_or(HlcError::Overflow)?
        } else {
            0
        };
        self.last = Hlc {
            wall_ms: wall,
            counter,
            node: self.last.node,
        };
        Ok(self.last)
    }

    /// Incorpora um relógio recebido de outro lado (resposta do servidor).
    ///
    /// # Errors
    /// Relógio remoto adiantado além de [`MAX_DRIFT_MS`] ou contador esgotado.
    pub fn recv(&mut self, now_ms: u64, remote: Hlc) -> Result<Hlc, HlcError> {
        if remote.wall_ms > now_ms.saturating_add(MAX_DRIFT_MS) {
            return Err(HlcError::Drift);
        }
        let wall = now_ms.max(self.last.wall_ms).max(remote.wall_ms);
        let counter = if wall == self.last.wall_ms && wall == remote.wall_ms {
            self.last.counter.max(remote.counter).checked_add(1)
        } else if wall == self.last.wall_ms {
            self.last.counter.checked_add(1)
        } else if wall == remote.wall_ms {
            remote.counter.checked_add(1)
        } else {
            Some(0)
        }
        .ok_or(HlcError::Overflow)?;
        self.last = Hlc {
            wall_ms: wall,
            counter,
            node: self.last.node,
        };
        Ok(self.last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_nunca_anda_para_tras_nem_repete() {
        let mut c = Clock::new(7);
        let a = c.tick(1000).unwrap();
        let b = c.tick(1000).unwrap();
        let d = c.tick(900).unwrap(); // relógio de parede voltou
        assert!(a < b && b < d);
        assert_eq!((d.wall_ms, d.counter), (1000, 2));
        let e = c.tick(2000).unwrap();
        assert_eq!((e.wall_ms, e.counter), (2000, 0));
    }

    #[test]
    fn texto_ordena_como_o_valor_e_volta_igual() {
        let mut c = Clock::new(0xab12_cd34);
        let mut v = Vec::new();
        for ms in [5, 5, 5, 70_000, 70_000, 1u64 << 40] {
            v.push(c.tick(ms).unwrap());
        }
        let mut texts: Vec<String> = v.iter().map(ToString::to_string).collect();
        let sorted = {
            let mut t = texts.clone();
            t.sort();
            t
        };
        assert_eq!(texts, sorted);
        for (h, t) in v.iter().zip(texts.drain(..)) {
            assert_eq!(t.parse::<Hlc>().unwrap(), *h);
        }
        assert!("lixo".parse::<Hlc>().is_err());
        assert!("0000000000000001-0000-0000000".parse::<Hlc>().is_err());
    }

    #[test]
    fn recv_fica_depois_dos_dois_e_recusa_relogio_adiantado() {
        let mut a = Clock::new(1);
        let mut b = Clock::new(2);
        let x = a.tick(10_000).unwrap();
        let y = b.recv(9_000, x).unwrap();
        assert!(y > x, "o que veio depois de receber vem depois");
        let z = a.recv(10_000, y).unwrap();
        assert!(z > y);
        let futuro = Hlc {
            wall_ms: 10_000 + MAX_DRIFT_MS + 1,
            counter: 0,
            node: 9,
        };
        assert_eq!(b.recv(10_000, futuro), Err(HlcError::Drift));
    }

    #[test]
    fn mesmo_milissegundo_em_aparelhos_diferentes_desempata_pelo_aparelho() {
        let mut a = Clock::new(1);
        let mut b = Clock::new(2);
        assert!(a.tick(5).unwrap() < b.tick(5).unwrap());
    }

    #[test]
    fn contador_esgotado_vira_erro() {
        let mut c = Clock::resume(Hlc {
            wall_ms: 5,
            counter: u16::MAX,
            node: 1,
        });
        assert_eq!(c.tick(5), Err(HlcError::Overflow));
        assert!(c.tick(6).is_ok());
    }

    #[test]
    fn no_do_aparelho_vem_dos_ultimos_bytes() {
        let id = uuid::Uuid::from_bytes([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]);
        assert_eq!(node_of(id), 0x0102);
    }
}
