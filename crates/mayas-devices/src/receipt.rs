//! Recibo da comanda na impressora térmica. Os dados chegam prontos do
//! servidor (`GET /api/orders/{id}/print`); aqui só se diagrama.

use serde::{Deserialize, Serialize};

use crate::escpos::{Align, Doc, Paper, brl};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReceiptItem {
    pub description: String,
    pub professional: Option<String>,
    /// Quantidade em milésimos (1000 = 1).
    pub qty_milli: i64,
    pub net_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReceiptPayment {
    pub label: String,
    pub amount_cents: i64,
    /// Bandeira, NSU e autorização da maquininha, quando houver.
    pub card: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
    pub salon: String,
    pub unit_name: Option<String>,
    pub unit_address: Option<String>,
    pub unit_phone: Option<String>,
    pub document: Option<String>,
    pub number: i64,
    /// Data e hora já no fuso do salão (dd/mm/aaaa hh:mm).
    pub billed_at: String,
    pub client: Option<String>,
    pub operator: Option<String>,
    pub items: Vec<ReceiptItem>,
    pub subtotal_cents: i64,
    pub discount_cents: i64,
    pub tip_cents: i64,
    pub total_cents: i64,
    pub change_cents: i64,
    pub debt_cents: i64,
    pub payments: Vec<ReceiptPayment>,
    /// Link do recibo digital e da avaliação (vira QR Code).
    pub link: Option<String>,
    pub footer: Option<String>,
}

fn qty(milli: i64) -> String {
    if milli % 1000 == 0 {
        format!("{}", milli / 1000)
    } else {
        format!("{},{:03}", milli / 1000, milli % 1000)
            .trim_end_matches('0')
            .to_string()
    }
}

/// Bytes ESC/POS do recibo. Não é documento fiscal (a nota sai pelo
/// provedor de NFS-e/NFC-e), e o rodapé diz isso.
#[must_use]
pub fn render(r: &Receipt, paper: Paper, open_drawer: bool) -> Vec<u8> {
    let mut d = Doc::new(paper);
    d.align(Align::Center)
        .bold(true)
        .big(true)
        .wrap(&r.salon)
        .big(false)
        .bold(false);
    if let Some(u) = &r.unit_name {
        d.line(u);
    }
    if let Some(a) = &r.unit_address {
        d.wrap(a);
    }
    if let Some(p) = &r.unit_phone {
        d.line(p);
    }
    if let Some(doc) = &r.document {
        d.line(doc);
    }
    d.feed(1).align(Align::Left);
    d.pair(&format!("Comanda n\u{ba} {}", r.number), &r.billed_at);
    if let Some(c) = &r.client {
        d.line(&format!("Cliente: {c}"));
    }
    if let Some(o) = &r.operator {
        d.line(&format!("Atendido por: {o}"));
    }
    d.rule();
    for i in &r.items {
        let desc = if i.qty_milli == 1000 {
            i.description.clone()
        } else {
            format!("{} x {}", qty(i.qty_milli), i.description)
        };
        d.pair(&desc, &brl(i.net_cents));
        if let Some(p) = &i.professional {
            d.line(&format!("  {p}"));
        }
    }
    d.rule();
    if r.discount_cents > 0 {
        d.pair("Subtotal", &brl(r.subtotal_cents));
        d.pair("Descontos", &format!("-{}", brl(r.discount_cents)));
    }
    if r.tip_cents > 0 {
        d.pair("Gorjeta", &brl(r.tip_cents));
    }
    d.bold(true)
        .pair("TOTAL", &brl(r.total_cents + r.tip_cents))
        .bold(false);
    for p in &r.payments {
        d.pair(&p.label, &brl(p.amount_cents));
        if let Some(c) = &p.card {
            d.line(&format!("  {c}"));
        }
    }
    if r.change_cents > 0 {
        d.pair("Troco", &brl(r.change_cents));
    }
    if r.debt_cents > 0 {
        d.pair("Em aberto", &brl(r.debt_cents));
    }
    d.feed(1).align(Align::Center);
    if let Some(l) = &r.link {
        d.line("Recibo digital e avaliação:");
        d.qr(l);
    }
    if let Some(f) = &r.footer {
        d.wrap(f);
    }
    d.line("Não é documento fiscal");
    d.feed(3).cut();
    if open_drawer {
        d.drawer();
    }
    d.into_bytes()
}

/// Página de teste (configuração da impressora).
#[must_use]
pub fn test_page(paper: Paper) -> Vec<u8> {
    let mut d = Doc::new(paper);
    d.align(Align::Center)
        .bold(true)
        .line("Mayas Control")
        .bold(false)
        .line("Teste de impressão")
        .feed(1)
        .align(Align::Left)
        .line("Acentos: ação, coloração, médio, Ótimo")
        .pair("Coluna da esquerda", "direita")
        .rule()
        .line(&format!("Papel de {} colunas", paper.columns()))
        .feed(3)
        .cut();
    d.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Receipt {
        Receipt {
            salon: "Studio Ipê".into(),
            unit_name: Some("Unidade Centro".into()),
            unit_address: Some("Rua Augusta, 1200 - São Paulo".into()),
            unit_phone: Some("(11) 3333-4444".into()),
            document: None,
            number: 42,
            billed_at: "10/12/2026 14:30".into(),
            client: Some("Maria Lima".into()),
            operator: Some("Rafa".into()),
            items: vec![
                ReceiptItem {
                    description: "Coloração".into(),
                    professional: Some("Ana".into()),
                    qty_milli: 1000,
                    net_cents: 25_000,
                },
                ReceiptItem {
                    description: "Shampoo".into(),
                    professional: None,
                    qty_milli: 2000,
                    net_cents: 10_000,
                },
            ],
            subtotal_cents: 37_000,
            discount_cents: 2_000,
            tip_cents: 1_000,
            total_cents: 35_000,
            change_cents: 0,
            debt_cents: 0,
            payments: vec![ReceiptPayment {
                label: "Crédito (2x)".into(),
                amount_cents: 36_000,
                card: Some("Visa NSU 123456 Aut. 998877".into()),
            }],
            link: Some("https://mayas.app/recibo/abc".into()),
            footer: Some("Obrigada pela visita!".into()),
        }
    }

    fn text(b: &[u8]) -> String {
        // Converte de volta só o ASCII para conferir o conteúdo.
        b.iter()
            .map(|&c| {
                if (b' '..=b'~').contains(&c) || c == b'\n' {
                    c as char
                } else {
                    '#'
                }
            })
            .collect()
    }

    #[test]
    fn recibo_completo() {
        let b = render(&sample(), Paper::Mm80, true);
        let t = text(&b);
        assert!(t.contains("Comanda n# 42"));
        assert!(t.contains("2 x Shampoo"));
        assert!(t.contains("-R$ 20,00"));
        assert!(t.contains("TOTAL"));
        assert!(t.contains("R$ 360,00"));
        assert!(t.contains("Visa NSU 123456"));
        assert!(t.contains("documento fiscal"));
        assert!(b.ends_with(&crate::escpos::DRAWER_KICK));
        // Linhas de item cabem no papel de 48 colunas.
        for l in t.lines().filter(|l| l.contains("R$") && !l.contains('#')) {
            assert!(l.chars().count() <= 48, "{l}");
        }
        let sem_gaveta = render(&sample(), Paper::Mm58, false);
        assert!(!sem_gaveta.ends_with(&crate::escpos::DRAWER_KICK));
    }

    #[test]
    fn quantidade_fracionada() {
        assert_eq!(qty(1500), "1,5");
        assert_eq!(qty(250), "0,25");
        assert_eq!(qty(3000), "3");
    }
}
