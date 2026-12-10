//! Pix com QR dinâmico (FN-07). O PSP do salão cria a cobrança e avisa o
//! pagamento por webhook no formato da API Pix do Banco Central
//! (`{"pix": [{"txid", "valor", "endToEndId", "horario"}]}`).
//!
//! Enquanto o salão não escolhe o banco (seção 10.3), o provedor simulado
//! monta o "copia e cola" com a chave Pix cadastrada e o pagamento é
//! confirmado pelo botão "Simular pagamento".

use std::future::Future;
use std::pin::Pin;

use serde::Deserialize;
use time::OffsetDateTime;

pub struct ChargeRequest<'a> {
    pub txid: &'a str,
    pub amount_cents: i64,
    pub key: &'a str,
    pub merchant: &'a str,
    pub city: &'a str,
    /// Validade pedida para a cobrança (o provedor pode encurtar).
    pub expires_in_secs: i64,
}

pub struct ChargeCreated {
    pub payload: String,
    pub expires_in_secs: i64,
}

pub type PixFuture<'a> = Pin<Box<dyn Future<Output = Result<ChargeCreated, String>> + Send + 'a>>;

pub trait PixProvider: Send + Sync {
    fn name(&self) -> &'static str;
    /// Sem banco real: libera o "Simular pagamento".
    fn simulated(&self) -> bool;
    fn create<'a>(&'a self, req: &'a ChargeRequest<'a>) -> PixFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedPix;

impl PixProvider for SimulatedPix {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn create<'a>(&'a self, req: &'a ChargeRequest<'a>) -> PixFuture<'a> {
        Box::pin(async move {
            Ok(ChargeCreated {
                payload: mayas_domain::pix::brcode(
                    mayas_domain::pix::Locator::Key(req.key),
                    req.amount_cents,
                    req.merchant,
                    req.city,
                    req.txid,
                ),
                expires_in_secs: req.expires_in_secs,
            })
        })
    }
}

/// Aviso de pagamento recebido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paid {
    pub txid: String,
    pub amount_cents: i64,
    pub end_to_end_id: String,
    pub payer_name: Option<String>,
    pub at: OffsetDateTime,
}

#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    pix: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    txid: Option<String>,
    valor: String,
    #[serde(rename = "endToEndId")]
    end_to_end_id: String,
    horario: Option<String>,
    #[serde(rename = "infoPagador")]
    info_pagador: Option<String>,
    pagador: Option<Payer>,
}

#[derive(Deserialize)]
struct Payer {
    nome: Option<String>,
}

/// "123.45" → 12345.
fn cents(v: &str) -> Option<i64> {
    let (int, frac) = v.trim().split_once('.').unwrap_or((v.trim(), "0"));
    let frac = format!("{frac:0<2}");
    if frac.len() != 2 {
        return None;
    }
    Some(int.parse::<i64>().ok()? * 100 + frac.parse::<i64>().ok()?)
}

/// Lê o corpo do webhook. Itens sem `txid` (Pix por chave sem cobrança) são ignorados.
#[must_use]
pub fn parse_webhook(body: &[u8]) -> Vec<Paid> {
    let Ok(b) = serde_json::from_slice::<Body>(body) else {
        return Vec::new();
    };
    b.pix
        .into_iter()
        .filter_map(|i| {
            Some(Paid {
                txid: i.txid.filter(|t| !t.is_empty())?,
                amount_cents: cents(&i.valor)?,
                end_to_end_id: i.end_to_end_id,
                payer_name: i.pagador.and_then(|p| p.nome).or(i.info_pagador),
                at: i
                    .horario
                    .and_then(|h| {
                        OffsetDateTime::parse(&h, &time::format_description::well_known::Rfc3339)
                            .ok()
                    })
                    .unwrap_or_else(OffsetDateTime::now_utc),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_webhook_no_formato_do_banco_central() {
        let body = br#"{"pix":[
            {"endToEndId":"E1234","txid":"MC01ABC","valor":"110.50","horario":"2026-12-10T13:20:00-03:00","pagador":{"nome":"Mariana A"}},
            {"endToEndId":"E999","valor":"5.00"},
            {"endToEndId":"E77","txid":"X","valor":"7.5"}]}"#;
        let v = parse_webhook(body);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].txid, "MC01ABC");
        assert_eq!(v[0].amount_cents, 11_050);
        assert_eq!(v[0].payer_name.as_deref(), Some("Mariana A"));
        assert_eq!(v[1].amount_cents, 750);
        assert!(parse_webhook(b"lixo").is_empty());
        assert_eq!(cents("12"), Some(1200));
        assert_eq!(cents("1.234"), None);
    }
}
