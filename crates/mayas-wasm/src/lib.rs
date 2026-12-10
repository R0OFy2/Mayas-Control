//! Fachada para o navegador. Cada função recebe e devolve JSON (texto), para
//! o lado JavaScript não precisar conhecer os tipos de Rust. O cálculo é o
//! mesmo código do servidor (`mayas-domain` e `mayas-sync`).

use mayas_domain::agenda::{self, Status};
use mayas_domain::sales::{self, Line};
use mayas_domain::schedule::Interval;
use mayas_sync::hlc::{self, Clock, Hlc};
use mayas_sync::op::{Op, sort_ops};
use mayas_sync::rules;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

fn err<E: std::fmt::Display>(e: E) -> JsError {
    JsError::new(&e.to_string())
}

/// Relógio lógico híbrido do aparelho.
#[wasm_bindgen]
pub struct SyncClock {
    inner: Clock,
}

#[wasm_bindgen]
impl SyncClock {
    /// `device` é o UUID do aparelho; `last` o último relógio gravado ("" se não houver).
    #[wasm_bindgen(constructor)]
    pub fn new(device: &str, last: &str) -> Result<SyncClock, JsError> {
        let node = hlc::node_of(device.parse().map_err(err)?);
        let inner = if last.is_empty() {
            Clock::new(node)
        } else {
            let l: Hlc = last.parse().map_err(err)?;
            Clock::resume(Hlc { node, ..l })
        };
        Ok(Self { inner })
    }

    /// Marca um evento local. `now_ms` vem de `Date.now()`.
    pub fn tick(&mut self, now_ms: f64) -> Result<String, JsError> {
        self.inner
            .tick(now_ms as u64)
            .map(|h| h.to_string())
            .map_err(err)
    }

    /// Incorpora um relógio recebido do servidor.
    pub fn recv(&mut self, now_ms: f64, remote: &str) -> Result<String, JsError> {
        let r: Hlc = remote.parse().map_err(err)?;
        self.inner
            .recv(now_ms as u64, r)
            .map(|h| h.to_string())
            .map_err(err)
    }

    pub fn last(&self) -> String {
        self.inner.last().to_string()
    }
}

/// Ordena operações (JSON de `Op[]`) na ordem em que o servidor aplica.
#[wasm_bindgen]
pub fn sort_ops_json(ops: &str) -> Result<String, JsError> {
    let mut v: Vec<Op> = serde_json::from_str(ops).map_err(err)?;
    sort_ops(&mut v);
    serde_json::to_string(&v).map_err(err)
}

#[derive(Deserialize)]
struct LineIn {
    gross_cents: i64,
    #[serde(default)]
    discount_cents: i64,
    #[serde(default)]
    courtesy: bool,
}

/// Totais da comanda (mesma conta da venda no servidor). Entrada: JSON de
/// linhas `{gross_cents, discount_cents, courtesy}`.
#[wasm_bindgen]
pub fn sale_totals_json(lines: &str, general_discount_cents: f64) -> Result<String, JsError> {
    let v: Vec<LineIn> = serde_json::from_str(lines).map_err(err)?;
    let lines: Vec<Line> = v
        .into_iter()
        .map(|l| Line {
            gross_cents: l.gross_cents,
            discount_cents: l.discount_cents,
            courtesy: l.courtesy,
        })
        .collect();
    let t = sales::totals(&lines, general_discount_cents as i64).map_err(err)?;
    serde_json::to_string(&t).map_err(err)
}

#[derive(Deserialize)]
struct Busy {
    start_min: i64,
    duration_min: i64,
    #[serde(default)]
    processing_offset_min: i64,
    #[serde(default)]
    processing_min: i64,
    #[serde(default)]
    status: String,
}

/// O horário novo bate com algum atendimento do dia da profissional?
/// `busy` = JSON dos itens dela no dia. Cancelados e faltas não ocupam.
#[wasm_bindgen]
pub fn slot_clash_json(
    busy: &str,
    start_min: f64,
    duration_min: f64,
    offset_min: f64,
    pause_min: f64,
) -> Result<bool, JsError> {
    let items: Vec<Busy> = serde_json::from_str(busy).map_err(err)?;
    let mine = agenda::busy_parts(
        start_min as i64,
        duration_min as i64,
        offset_min as i64,
        pause_min as i64,
    );
    let theirs: Vec<Interval> = items
        .iter()
        .filter(|i| Status::parse(&i.status).is_none_or(Status::occupies))
        .flat_map(|i| {
            agenda::busy_parts(
                i.start_min,
                i.duration_min,
                i.processing_offset_min,
                i.processing_min,
            )
        })
        .collect();
    Ok(mine.iter().any(|m| theirs.iter().any(|t| m.overlaps(*t))))
}

/// A mudança de status é permitida pelo fluxo da agenda?
#[wasm_bindgen]
pub fn status_can_change(from: &str, to: &str) -> bool {
    match (Status::parse(from), Status::parse(to)) {
        (Some(f), Some(t)) => f.can_change_to(t),
        _ => false,
    }
}

/// Motivo do conflito se o status do servidor já não aceita a mudança feita
/// offline; texto vazio = pode aplicar.
#[wasm_bindgen]
pub fn status_conflict_text(server: &str, wanted: &str) -> String {
    match (Status::parse(server), Status::parse(wanted)) {
        (Some(s), Some(w)) => rules::status_conflict(s, w).unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relogio_e_ordenacao_pela_fachada() {
        let dev = "018f0000-0000-7000-8000-0000000000aa";
        let mut c = SyncClock::new(dev, "").unwrap_or_else(|_| panic!("relógio"));
        let a = c.tick(1000.0).unwrap_or_else(|_| panic!());
        let b = c.tick(1000.0).unwrap_or_else(|_| panic!());
        assert!(a < b);
        let again = SyncClock::new(dev, &b).unwrap_or_else(|_| panic!());
        assert_eq!(again.last(), b);
    }

    #[test]
    fn total_da_venda_bate_com_o_dominio() {
        let t = sale_totals_json(
            r#"[{"gross_cents":6900,"discount_cents":900},{"gross_cents":5000,"courtesy":true}]"#,
            0.0,
        )
        .unwrap_or_else(|_| panic!());
        let v: serde_json::Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["total_cents"], 6000);
        assert_eq!(v["courtesy_cents"], 5000);
    }

    #[test]
    fn choque_de_horario_respeita_pausa_e_cancelados() {
        let busy = r#"[
          {"start_min":600,"duration_min":120,"processing_offset_min":30,"processing_min":60,"status":"confirmed"},
          {"start_min":900,"duration_min":60,"status":"cancelled"}
        ]"#;
        // Dentro da pausa de química (630 a 690): livre.
        assert!(!slot_clash_json(busy, 640.0, 30.0, 0.0, 0.0).unwrap_or_else(|_| panic!()));
        // Sobre a parte ocupada.
        assert!(slot_clash_json(busy, 590.0, 30.0, 0.0, 0.0).unwrap_or_else(|_| panic!()));
        // Sobre um cancelado: livre.
        assert!(!slot_clash_json(busy, 900.0, 60.0, 0.0, 0.0).unwrap_or_else(|_| panic!()));
    }

    #[test]
    fn regras_de_status() {
        assert!(status_can_change("unconfirmed", "confirmed"));
        assert!(!status_can_change("billed", "confirmed"));
        assert!(status_conflict_text("billed", "cancelled").contains("faturada"));
        assert_eq!(status_conflict_text("unconfirmed", "confirmed"), "");
    }
}
