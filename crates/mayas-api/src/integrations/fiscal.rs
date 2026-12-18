//! Emissão de notas fiscais (FN-11). O provedor real (padrão nacional da
//! NFS-e e um intermediário para as prefeituras fora dele, SEFAZ para a
//! NFC-e/NF-e) é decisão em aberto da seção 10.3; até lá, o simulado
//! autoriza em homologação e devolve um XML de exemplo.

use std::future::Future;
use std::pin::Pin;

use mayas_domain::fiscal::{DocKind, FiscalSettings};

pub struct IssueItem {
    pub description: String,
    pub qty_milli: i64,
    pub total_cents: i64,
}

pub struct IssueRequest<'a> {
    pub kind: DocKind,
    pub settings: &'a FiscalSettings,
    pub company_name: &'a str,
    pub series: &'a str,
    pub number: i32,
    pub amount_cents: i64,
    pub tax_cents: i64,
    pub taker_name: Option<&'a str>,
    pub taker_document: Option<&'a str>,
    pub items: &'a [IssueItem],
    /// Código aleatório da chave de acesso.
    pub code: u32,
    /// `aamm` da emissão.
    pub yymm: &'a str,
}

pub struct Issued {
    pub access_key: Option<String>,
    pub protocol: String,
    pub verify_code: String,
    pub xml: String,
}

pub enum IssueError {
    /// Recusada pela prefeitura/SEFAZ: mostra o motivo, permite reemitir.
    Rejected(String),
    /// Falha de comunicação: tenta de novo mais tarde.
    Unavailable(String),
}

pub type IssueFuture<'a> = Pin<Box<dyn Future<Output = Result<Issued, IssueError>> + Send + 'a>>;
pub type CancelFuture<'a> = Pin<Box<dyn Future<Output = Result<String, IssueError>> + Send + 'a>>;

pub trait FiscalProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn simulated(&self) -> bool;
    fn issue<'a>(&'a self, req: &'a IssueRequest<'a>) -> IssueFuture<'a>;
    fn cancel<'a>(&'a self, kind: DocKind, key: &'a str, reason: &'a str) -> CancelFuture<'a>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedFiscal;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn money(c: i64) -> String {
    format!("{}.{:02}", c / 100, c % 100)
}

impl FiscalProvider for SimulatedFiscal {
    fn name(&self) -> &'static str {
        "simulado"
    }
    fn simulated(&self) -> bool {
        true
    }
    fn issue<'a>(&'a self, r: &'a IssueRequest<'a>) -> IssueFuture<'a> {
        Box::pin(async move {
            // Regra de exemplo para testar a recusa: tomador "RECUSAR".
            if r.taker_name
                .is_some_and(|n| n.eq_ignore_ascii_case("recusar"))
            {
                return Err(IssueError::Rejected(
                    "Rejeição 539: duplicidade de nota com diferença na chave (simulado).".into(),
                ));
            }
            let s = r.settings;
            let key = match r.kind {
                DocKind::Nfse => None,
                k => Some(mayas_domain::fiscal::access_key(
                    &s.city_code[..2.min(s.city_code.len())],
                    r.yymm,
                    &s.cnpj,
                    k,
                    r.series,
                    r.number,
                    r.code,
                )),
            };
            let verify = format!("{:08X}", r.code);
            let items: String = r
                .items
                .iter()
                .enumerate()
                .map(|(i, it)| {
                    format!(
                        "<item n=\"{}\"><descricao>{}</descricao><quantidade>{}.{:03}</quantidade><valor>{}</valor></item>",
                        i + 1,
                        esc(&it.description),
                        it.qty_milli / 1000,
                        it.qty_milli % 1000,
                        money(it.total_cents)
                    )
                })
                .collect();
            let taker = match (r.taker_name, r.taker_document) {
                (None, None) => String::new(),
                (n, d) => format!(
                    "<tomador><nome>{}</nome><documento>{}</documento></tomador>",
                    esc(n.unwrap_or("")),
                    d.unwrap_or("")
                ),
            };
            let xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<notaSimulada tipo=\"{}\" ambiente=\"{}\">\
<prestador><cnpj>{}</cnpj><razao>{}</razao><im>{}</im><ie>{}</ie><municipio>{}</municipio></prestador>\
{taker}<numero>{}</numero><serie>{}</serie>{}<itens>{items}</itens>\
<valores><total>{}</total><imposto>{}</imposto></valores><codigoVerificacao>{verify}</codigoVerificacao>\
<observacao>Documento gerado pelo emissor simulado do Mayas Control, sem valor fiscal.</observacao></notaSimulada>\n",
                r.kind.label(),
                s.environment.as_str(),
                s.cnpj,
                esc(r.company_name),
                esc(&s.im),
                esc(&s.ie),
                s.city_code,
                r.number,
                esc(r.series),
                key.as_deref()
                    .map(|k| format!("<chave>{k}</chave>"))
                    .unwrap_or_default(),
                money(r.amount_cents),
                money(r.tax_cents),
            );
            Ok(Issued {
                access_key: key,
                protocol: format!(
                    "1{:014}",
                    u64::from(r.code) * 7 + u64::try_from(r.number).unwrap_or(0)
                ),
                verify_code: verify,
                xml,
            })
        })
    }
    fn cancel<'a>(&'a self, _kind: DocKind, _key: &'a str, _reason: &'a str) -> CancelFuture<'a> {
        Box::pin(async move { Ok("1".repeat(15)) })
    }
}
