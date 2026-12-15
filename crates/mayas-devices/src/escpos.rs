//! Comandos ESC/POS das impressoras térmicas (Epson, Elgin, Bematech,
//! Daruma, Tanca e compatíveis). Texto vai na página de código 860
//! (português), que tem os acentos que o salão usa.

/// Largura do papel em colunas de fonte A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Paper {
    /// 58 mm: 32 colunas.
    #[serde(rename = "58")]
    Mm58,
    /// 80 mm: 48 colunas.
    #[serde(rename = "80")]
    Mm80,
}

impl Paper {
    #[must_use]
    pub const fn columns(self) -> usize {
        match self {
            Self::Mm58 => 32,
            Self::Mm80 => 48,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Monta os bytes de um documento.
#[derive(Debug, Clone)]
pub struct Doc {
    buf: Vec<u8>,
    paper: Paper,
}

const ESC: u8 = 0x1B;
const GS: u8 = 0x1D;

impl Doc {
    #[must_use]
    pub fn new(paper: Paper) -> Self {
        // ESC @ (inicia) + ESC t 3 (página 860, português).
        Self {
            buf: vec![ESC, b'@', ESC, b't', 3],
            paper,
        }
    }

    #[must_use]
    pub const fn columns(&self) -> usize {
        self.paper.columns()
    }

    pub fn align(&mut self, a: Align) -> &mut Self {
        let n = match a {
            Align::Left => 0,
            Align::Center => 1,
            Align::Right => 2,
        };
        self.buf.extend_from_slice(&[ESC, b'a', n]);
        self
    }

    pub fn bold(&mut self, on: bool) -> &mut Self {
        self.buf.extend_from_slice(&[ESC, b'E', u8::from(on)]);
        self
    }

    /// Altura e largura dobradas (títulos e total).
    pub fn big(&mut self, on: bool) -> &mut Self {
        self.buf
            .extend_from_slice(&[GS, b'!', if on { 0x11 } else { 0x00 }]);
        self
    }

    /// Texto e quebra de linha.
    pub fn line(&mut self, text: &str) -> &mut Self {
        self.buf.extend(encode(text));
        self.buf.push(b'\n');
        self
    }

    /// Texto longo quebrado nas palavras.
    pub fn wrap(&mut self, text: &str) -> &mut Self {
        for l in wrap(text, self.columns()) {
            self.line(&l);
        }
        self
    }

    /// Esquerda e direita na mesma linha (descrição e valor).
    pub fn pair(&mut self, left: &str, right: &str) -> &mut Self {
        let cols = self.columns();
        let r = right.chars().count();
        let room = cols.saturating_sub(r + 1).max(1);
        let lines = wrap(left, room);
        let last = lines.len().saturating_sub(1);
        for (i, l) in lines.iter().enumerate() {
            if i == last {
                let pad = cols.saturating_sub(l.chars().count() + r);
                self.line(&format!("{l}{}{right}", " ".repeat(pad.max(1))));
            } else {
                self.line(l);
            }
        }
        if lines.is_empty() {
            self.line(&format!("{}{right}", " ".repeat(cols.saturating_sub(r))));
        }
        self
    }

    pub fn rule(&mut self) -> &mut Self {
        let s = "-".repeat(self.columns());
        self.line(&s)
    }

    pub fn feed(&mut self, n: u8) -> &mut Self {
        self.buf.extend_from_slice(&[ESC, b'd', n]);
        self
    }

    /// QR Code (modelo 2), para o link do recibo e da avaliação.
    pub fn qr(&mut self, data: &str) -> &mut Self {
        let bytes = data.as_bytes();
        let Ok(len) = u16::try_from(bytes.len() + 3) else {
            return self;
        };
        let [pl, ph] = len.to_le_bytes();
        self.buf
            .extend_from_slice(&[GS, b'(', b'k', 4, 0, 49, 65, 50, 0]);
        self.buf
            .extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 67, 6]);
        self.buf
            .extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 69, 49]);
        self.buf
            .extend_from_slice(&[GS, b'(', b'k', pl, ph, 49, 80, 48]);
        self.buf.extend_from_slice(bytes);
        self.buf
            .extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 81, 48]);
        self.buf.push(b'\n');
        self
    }

    /// Avança o papel e corta (corte parcial).
    pub fn cut(&mut self) -> &mut Self {
        self.buf.extend_from_slice(&[GS, b'V', 66, 0]);
        self
    }

    /// Pulso no conector da gaveta (pino 2).
    pub fn drawer(&mut self) -> &mut Self {
        self.buf.extend_from_slice(&DRAWER_KICK);
        self
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.buf
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

/// ESC p 0 25 250: abre a gaveta ligada à impressora.
pub const DRAWER_KICK: [u8; 5] = [ESC, b'p', 0, 25, 250];

/// Texto em CP860; o que não existe na página vira a letra sem acento ou `?`.
#[must_use]
pub fn encode(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| match c {
            ' '..='~' => c as u8,
            'Ç' => 0x80,
            'ü' => 0x81,
            'é' => 0x82,
            'â' => 0x83,
            'ã' => 0x84,
            'à' => 0x85,
            'Á' => 0x86,
            'ç' => 0x87,
            'ê' => 0x88,
            'Ê' => 0x89,
            'è' => 0x8A,
            'Í' => 0x8B,
            'Ô' => 0x8C,
            'ì' => 0x8D,
            'Ã' => 0x8E,
            'Â' => 0x8F,
            'É' => 0x90,
            'À' => 0x91,
            'È' => 0x92,
            'ô' => 0x93,
            'õ' => 0x94,
            'ò' => 0x95,
            'Ú' => 0x96,
            'ù' => 0x97,
            'Ì' => 0x98,
            'Õ' => 0x99,
            'Ü' => 0x9A,
            'Ù' => 0x9D,
            'Ó' => 0x9F,
            'á' => 0xA0,
            'í' => 0xA1,
            'ó' => 0xA2,
            'ú' => 0xA3,
            'ñ' => 0xA4,
            'Ñ' => 0xA5,
            'ª' => 0xA6,
            'º' => 0xA7,
            '°' => 0xF8,
            '\u{a0}' => b' ',
            '–' | '—' => b'-',
            '·' | '•' => b'-',
            _ => b'?',
        })
        .collect()
}

/// Texto legível de um documento (modo demonstração): tira os comandos,
/// volta os acentos da página 860 e marca QR Code, corte e gaveta.
#[must_use]
pub fn preview(b: &[u8]) -> String {
    const BACK: &[(u8, char)] = &[
        (0x80, 'Ç'),
        (0x81, 'ü'),
        (0x82, 'é'),
        (0x83, 'â'),
        (0x84, 'ã'),
        (0x85, 'à'),
        (0x86, 'Á'),
        (0x87, 'ç'),
        (0x88, 'ê'),
        (0x89, 'Ê'),
        (0x8A, 'è'),
        (0x8B, 'Í'),
        (0x8C, 'Ô'),
        (0x8D, 'ì'),
        (0x8E, 'Ã'),
        (0x8F, 'Â'),
        (0x90, 'É'),
        (0x91, 'À'),
        (0x92, 'È'),
        (0x93, 'ô'),
        (0x94, 'õ'),
        (0x95, 'ò'),
        (0x96, 'Ú'),
        (0x97, 'ù'),
        (0x98, 'Ì'),
        (0x99, 'Õ'),
        (0x9A, 'Ü'),
        (0x9D, 'Ù'),
        (0x9F, 'Ó'),
        (0xA0, 'á'),
        (0xA1, 'í'),
        (0xA2, 'ó'),
        (0xA3, 'ú'),
        (0xA4, 'ñ'),
        (0xA5, 'Ñ'),
        (0xA6, 'ª'),
        (0xA7, 'º'),
        (0xF8, '°'),
    ];
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            ESC => match b.get(i + 1) {
                Some(b'@') => i += 2,
                Some(b'd') => {
                    let n = b.get(i + 2).copied().unwrap_or(0);
                    out.push_str(&"\n".repeat(usize::from(n)));
                    i += 3;
                }
                Some(b'p') => {
                    out.push_str("[gaveta]\n");
                    i += 5;
                }
                _ => i += 3,
            },
            GS => match b.get(i + 1) {
                Some(b'V') => {
                    out.push_str("[corte]\n");
                    i += 4;
                }
                Some(b'(') => {
                    let pl = usize::from(b.get(i + 3).copied().unwrap_or(0));
                    let ph = usize::from(b.get(i + 4).copied().unwrap_or(0));
                    let len = pl + ph * 256;
                    if b.get(i + 6) == Some(&80) && len >= 3 {
                        out.push_str("[QR Code]");
                    }
                    i += 5 + len;
                }
                _ => i += 3,
            },
            c if c < 0x80 => {
                out.push(c as char);
                i += 1;
            }
            c => {
                out.push(BACK.iter().find(|(k, _)| *k == c).map_or('?', |(_, v)| *v));
                i += 1;
            }
        }
    }
    out
}

/// Quebra o texto em linhas de até `cols` letras, sem cortar palavras curtas.
#[must_use]
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let mut w = word.to_string();
        // Palavra maior que a linha: corta em pedaços.
        while w.chars().count() > cols {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let head: String = w.chars().take(cols).collect();
            w = w.chars().skip(cols).collect();
            out.push(head);
        }
        let need = if cur.is_empty() {
            w.chars().count()
        } else {
            cur.chars().count() + 1 + w.chars().count()
        };
        if need > cols && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&w);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// R$ 1.234,56
#[must_use]
pub fn brl(cents: i64) -> String {
    let neg = cents < 0;
    let c = cents.unsigned_abs();
    let reais = (c / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in reais.chars().enumerate() {
        if i > 0 && (reais.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    format!("{}R$ {grouped},{:02}", if neg { "-" } else { "" }, c % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acentos_na_pagina_860() {
        assert_eq!(encode("Ação"), vec![b'A', 0x87, 0x84, b'o']);
        assert_eq!(encode("Coloração"), b"Colora\x87\x84o".to_vec());
        assert_eq!(encode("ÉÓÚ"), vec![0x90, 0x9F, 0x96]);
        assert_eq!(encode("€"), b"?".to_vec());
    }

    #[test]
    fn quebra_e_colunas() {
        assert_eq!(
            wrap("Corte feminino com escova", 10),
            vec!["Corte", "feminino", "com escova"]
        );
        assert_eq!(wrap("abcdefghijkl", 5), vec!["abcde", "fghij", "kl"]);
        assert!(wrap("   ", 5).is_empty());
        let mut d = Doc::new(Paper::Mm58);
        d.pair("Corte", "R$ 120,00");
        let text = String::from_utf8_lossy(&d.bytes()[5..]).to_string();
        assert_eq!(text, format!("Corte{}R$ 120,00\n", " ".repeat(32 - 5 - 9)));
    }

    #[test]
    fn valores_em_reais() {
        assert_eq!(brl(0), "R$ 0,00");
        assert_eq!(brl(12_000), "R$ 120,00");
        assert_eq!(brl(123_456_789), "R$ 1.234.567,89");
        assert_eq!(brl(-550), "-R$ 5,50");
    }

    #[test]
    fn previa_legivel() {
        let mut d = Doc::new(Paper::Mm58);
        d.bold(true)
            .line("Coloração")
            .bold(false)
            .qr("https://a.b/c")
            .feed(2)
            .cut()
            .drawer();
        let t = preview(d.bytes());
        assert_eq!(t, "Coloração\n[QR Code]\n\n\n[corte]\n[gaveta]\n");
    }

    #[test]
    fn gaveta_corte_e_qr() {
        let mut d = Doc::new(Paper::Mm80);
        d.qr("https://x.y/recibo/abc").cut().drawer();
        let b = d.bytes();
        assert!(b.ends_with(&DRAWER_KICK));
        assert!(b.windows(4).any(|w| w == [GS, b'V', 66, 0]));
        // Tamanho do dado do QR: 22 bytes + 3.
        assert!(
            b.windows(8)
                .any(|w| w == [GS, b'(', b'k', 25, 0, 49, 80, 48])
        );
    }
}
