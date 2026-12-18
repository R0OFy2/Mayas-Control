//! Gerador de PDF mínimo (A4, texto e assinatura), sem dependências.
//!
//! Usa as fontes padrão Helvetica e Helvetica-Bold com codificação
//! WinAnsi, que cobre os acentos do português. O texto quebra por largura
//! real das letras (tabela de larguras da Helvetica). A assinatura é o mesmo
//! traço SVG guardado (`M x y L x y`, viewBox 600 × 200) redesenhado como
//! caminho vetorial, então sai nítida em qualquer impressão.

use std::fmt::Write as _;

const W: f32 = 595.0;
const H: f32 = 842.0;
const MARGIN: f32 = 56.0;
const FOOTER: f32 = 40.0;

/// Larguras da Helvetica (1/1000 do corpo) para ASCII 32..=126.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278,
    278, // espaço a /
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 0-9
    278, 278, 584, 584, 584, 556, 1015, // : a @
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667,
    611, 722, 667, 944, 667, 667, 611, // A-Z
    278, 278, 278, 469, 556, 333, // [ a `
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, // a-z
    334, 260, 334, 584, // { a ~
];

/// Caractere Unicode → byte WinAnsi (`?` quando não existe).
fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        '\t' => b' ',
        _ => b'?',
    }
}

/// Letra base para medir acentuadas (á mede como a).
fn base(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
        'é' | 'ê' | 'è' | 'ë' => 'e',
        'É' | 'Ê' | 'È' | 'Ë' => 'E',
        'í' | 'î' | 'ì' | 'ï' => 'i',
        'Í' | 'Î' | 'Ì' | 'Ï' => 'I',
        'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
        'Ó' | 'Ô' | 'Õ' | 'Ò' | 'Ö' => 'O',
        'ú' | 'û' | 'ù' | 'ü' => 'u',
        'Ú' | 'Û' | 'Ù' | 'Ü' => 'U',
        'ç' => 'c',
        'Ç' => 'C',
        'ñ' => 'n',
        'Ñ' => 'N',
        _ => c,
    }
}

fn char_width(c: char) -> f32 {
    let b = base(c);
    let w = match b {
        ' '..='~' => WIDTHS[(b as usize) - 32],
        'º' | 'ª' => 370,
        '–' => 556,
        '—' | '…' => 1000,
        '“' | '”' => 333,
        '‘' | '’' => 222,
        '•' => 350,
        _ => 556,
    };
    f32::from(w) / 1000.0
}

/// Largura do texto em pontos.
#[must_use]
pub fn text_width(s: &str, size: f32, bold: bool) -> f32 {
    let w: f32 = s.chars().map(char_width).sum::<f32>() * size;
    // Helvetica-Bold é cerca de 6% mais larga: medir com folga evita estouro.
    if bold { w * 1.07 } else { w }
}

/// Quebra um parágrafo em linhas que cabem em `max` pontos.
#[must_use]
pub fn wrap(text: &str, size: f32, bold: bool, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let try_line = if cur.is_empty() {
            word.to_owned()
        } else {
            format!("{cur} {word}")
        };
        if text_width(&try_line, size, bold) <= max {
            cur = try_line;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        // Palavra maior que a linha (ex.: um código): corta em pedaços.
        let mut piece = String::new();
        for c in word.chars() {
            piece.push(c);
            if text_width(&piece, size, bold) > max {
                piece.pop();
                lines.push(std::mem::take(&mut piece));
                piece.push(c);
            }
        }
        cur = piece;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn esc(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 8);
    for c in s.chars() {
        let b = win_ansi(c);
        if matches!(b, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// Documento em construção. Coordenadas em pontos, com y medido do topo.
pub struct Pdf {
    pages: Vec<Vec<u8>>,
    cur: Vec<u8>,
    y: f32,
    footer: String,
}

impl Default for Pdf {
    fn default() -> Self {
        Self::new("")
    }
}

impl Pdf {
    /// `footer` sai no rodapé de toda página, com "página x de y".
    #[must_use]
    pub fn new(footer: &str) -> Self {
        Self {
            pages: Vec::new(),
            cur: Vec::new(),
            y: MARGIN,
            footer: footer.to_owned(),
        }
    }

    fn width() -> f32 {
        W - 2.0 * MARGIN
    }

    fn ensure(&mut self, h: f32) {
        if self.y + h > H - MARGIN - FOOTER && !self.cur.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur));
            self.y = MARGIN;
        }
    }

    fn line_at(&mut self, x: f32, text: &str, size: f32, bold: bool, gray: bool) {
        let font = if bold { "F2" } else { "F1" };
        let base_y = H - self.y - size;
        let color = if gray { "0.42 g" } else { "0 g" };
        let _ = write!(
            Bytes(&mut self.cur),
            "BT {color} /{font} {size:.1} Tf {x:.2} {base_y:.2} Td ("
        );
        self.cur.extend(esc(text));
        self.cur.extend_from_slice(b") Tj ET\n");
    }

    /// Parágrafo com quebra de linha. Linhas em branco do texto viram espaço.
    pub fn paragraph(&mut self, text: &str, size: f32, bold: bool) {
        let lead = size * 1.45;
        for raw in text.split('\n') {
            if raw.trim().is_empty() {
                self.y += lead * 0.6;
                continue;
            }
            for l in wrap(raw, size, bold, Self::width()) {
                self.ensure(lead);
                self.line_at(MARGIN, &l, size, bold, false);
                self.y += lead;
            }
        }
    }

    pub fn title(&mut self, text: &str) {
        self.paragraph(text, 16.0, true);
        self.y += 4.0;
    }

    /// Texto pequeno em cinza (subtítulo, observações).
    pub fn note(&mut self, text: &str) {
        let lead = 9.0 * 1.45;
        for l in wrap(text, 9.0, false, Self::width()) {
            self.ensure(lead);
            self.line_at(MARGIN, &l, 9.0, false, true);
            self.y += lead;
        }
    }

    pub fn gap(&mut self, h: f32) {
        self.y += h;
    }

    /// Linha fina separadora.
    pub fn rule(&mut self) {
        self.ensure(10.0);
        let y = H - self.y - 4.0;
        let _ = writeln!(
            Bytes(&mut self.cur),
            "0.8 G 0.5 w {MARGIN:.2} {y:.2} m {:.2} {y:.2} l S",
            W - MARGIN
        );
        self.y += 10.0;
    }

    /// Pergunta em negrito e resposta embaixo, mantidas juntas na página.
    pub fn qa(&mut self, question: &str, answer: &str, highlight: bool) {
        let ql = wrap(question, 10.0, true, Self::width());
        let al = wrap(
            if answer.is_empty() { "—" } else { answer },
            10.0,
            false,
            Self::width() - 10.0,
        );
        let h = (ql.len() + al.len()) as f32 * 14.5 + 8.0;
        self.ensure(h.min(200.0));
        for l in ql {
            self.ensure(14.5);
            self.line_at(MARGIN, &l, 10.0, true, false);
            self.y += 14.5;
        }
        if highlight {
            let top = H - self.y + 2.0;
            let bottom = top - al.len() as f32 * 14.5 - 2.0;
            let _ = writeln!(
                Bytes(&mut self.cur),
                "0.84 0.0 0.08 RG 2 w {x:.2} {top:.2} m {x:.2} {bottom:.2} l S",
                x = MARGIN + 3.0
            );
        }
        for l in al {
            self.ensure(14.5);
            self.line_at(MARGIN + 10.0, &l, 10.0, false, false);
            self.y += 14.5;
        }
        self.y += 6.0;
    }

    /// Assinatura (traço SVG 600 × 200) num quadro de 240 × 80, com o nome embaixo.
    pub fn signature(&mut self, path_d: &str, caption: &str) {
        let (bw, bh) = (240.0_f32, 80.0_f32);
        self.ensure(bh + 40.0);
        let left = MARGIN;
        let top = H - self.y;
        let k = bw / 600.0;
        let mut ops = String::from("0 G 1.2 w 1 J 1 j\n");
        let mut tokens = path_d.split_whitespace().peekable();
        let mut cmd = 'M';
        while let Some(t) = tokens.next() {
            let (c, rest) = match t.chars().next() {
                Some(ch @ ('M' | 'L')) => (ch, &t[1..]),
                _ => (cmd, t),
            };
            cmd = c;
            let xs = if rest.is_empty() {
                tokens.next().unwrap_or("")
            } else {
                rest
            };
            let ys = tokens.next().unwrap_or("");
            let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>()) else {
                continue;
            };
            let px = left + x.clamp(0.0, 600.0) * k;
            let py = top - y.clamp(0.0, 200.0) * k;
            let op = if c == 'M' { 'm' } else { 'l' };
            let _ = writeln!(ops, "{px:.2} {py:.2} {op}");
        }
        ops.push_str("S\n");
        let line_y = top - bh + 4.0;
        let _ = writeln!(
            ops,
            "0.6 G 0.5 w {left:.2} {line_y:.2} m {:.2} {line_y:.2} l S",
            left + bw
        );
        self.cur.extend_from_slice(ops.as_bytes());
        self.y += bh + 2.0;
        for l in wrap(caption, 9.0, false, Self::width()) {
            self.line_at(MARGIN, &l, 9.0, false, true);
            self.y += 13.0;
        }
        self.y += 6.0;
    }

    /// Fecha o documento e devolve os bytes do PDF.
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        if !self.cur.is_empty() || self.pages.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur));
        }
        let total = self.pages.len();
        // Rodapé em cada página.
        let pages: Vec<Vec<u8>> = self
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, mut p)| {
                let text = if self.footer.is_empty() {
                    format!("Página {} de {total}", i + 1)
                } else {
                    format!("{} · página {} de {total}", self.footer, i + 1)
                };
                for (n, l) in wrap(&text, 7.5, false, W - 2.0 * MARGIN).iter().enumerate() {
                    let y = 28.0 - n as f32 * 10.0;
                    let _ = write!(
                        Bytes(&mut p),
                        "BT 0.42 g /F1 7.5 Tf {MARGIN:.2} {y:.2} Td ("
                    );
                    p.extend(esc(l));
                    p.extend_from_slice(b") Tj ET\n");
                }
                p
            })
            .collect();

        // Objetos: 1 catálogo, 2 páginas, 3 e 4 fontes, depois (página, conteúdo) aos pares.
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            let n = offsets.len();
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        let kids: Vec<String> = (0..total).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
        obj(
            &mut out,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {total} >>",
                kids.join(" ")
            )
            .as_bytes(),
        );
        obj(
            &mut out,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        );
        obj(
            &mut out,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
        );
        for (i, content) in pages.iter().enumerate() {
            let page = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                6 + i * 2
            );
            obj(&mut out, page.as_bytes());
            let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            stream.extend_from_slice(content);
            stream.extend_from_slice(b"\nendstream");
            obj(&mut out, &stream);
        }
        let xref = out.len();
        let n = offsets.len() + 1;
        out.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
        for o in &offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        out
    }
}

/// Adaptador para usar `write!` direto num `Vec<u8>`.
struct Bytes<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for Bytes<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quebra_por_largura() {
        let l = wrap(
            "Declaro que respondi com verdade à anamnese e que informei alergias.",
            10.0,
            false,
            200.0,
        );
        assert!(l.len() >= 2);
        assert!(l.iter().all(|x| text_width(x, 10.0, false) <= 200.0));
        assert_eq!(
            l.join(" "),
            "Declaro que respondi com verdade à anamnese e que informei alergias."
        );
        // Palavra gigante é cortada.
        let long = "a".repeat(200);
        let l = wrap(&long, 10.0, false, 100.0);
        assert!(l.len() > 1 && l.concat() == long);
        assert!(wrap("   ", 10.0, false, 100.0).is_empty());
    }

    #[test]
    fn acentos_e_escape_em_winansi() {
        assert_eq!(
            esc("ação (1) \\ – €"),
            b"a\xe7\xe3o \\(1\\) \\\\ \x96 \x80".to_vec()
        );
        assert_eq!(win_ansi('漢'), b'?');
        assert!((text_width("á", 10.0, false) - text_width("a", 10.0, false)).abs() < f32::EPSILON);
    }

    #[test]
    fn gera_pdf_valido_com_varias_paginas() {
        let mut p = Pdf::new("Código 3f9a");
        p.title("Anamnese capilar");
        p.note("Studio Lírio · Mariana Costa");
        p.rule();
        for i in 0..80 {
            p.qa(
                &format!("Pergunta {i} sobre alergias?"),
                "Sim. Amônia (coceira).",
                i % 7 == 0,
            );
        }
        p.signature(
            "M10 100 L50 120 L90 80 M100 100 L200 150",
            "Assinado por Mariana Costa em 10/12/2026 14:03",
        );
        let bytes = p.finish();
        let s = String::from_utf8_lossy(&bytes);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.trim_end().ends_with("%%EOF"));
        let pages = s.matches("/Type /Page ").count();
        assert!(pages >= 3, "{pages} páginas");
        assert!(s.contains(&format!("/Count {pages}")));
        assert!(s.contains("gina 1 de"));
        // Tabela xref aponta para os objetos certos.
        let xref_at: usize = s
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(&bytes[xref_at..xref_at + 4], b"xref");
        let tail = std::str::from_utf8(&bytes[xref_at..]).unwrap();
        let first: usize = tail.lines().nth(3).unwrap()[..10].parse().unwrap();
        assert_eq!(&bytes[first..first + 7], b"1 0 obj");
        // Traço da assinatura virou caminho.
        assert!(s.contains(" m\n") && s.contains(" l\n"));
    }

    #[test]
    fn pdf_vazio_tem_uma_pagina() {
        let b = Pdf::default().finish();
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("/Count 1"));
    }
}
