//! App Recepção (V2): recibo para a impressora térmica, dados da maquininha
//! no pagamento e abertura avulsa da gaveta auditada.

mod common;

use common::*;
use mayas_devices::escpos::{DRAWER_KICK, Paper};
use mayas_devices::receipt::{Receipt, render};
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn recibo_maquininha_e_gaveta(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("ar-a").await;
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana Ribeiro"}),
        )
        .await
        .status(201));
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Coloração","duration_min":60,"price_cents":25000}),
        )
        .await
        .status(201));
    let client = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Maria Lima"}))
        .await
        .status(201));
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let by = |k: &str| {
        methods
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["kind"] == k)
            .map(sid)
            .unwrap()
    };
    let (cash, credit) = (by("cash"), by("credit"));
    let o = s
        .post(&app, "/api/orders", json!({"client_id": client, "items":[{"kind":"service","service_id":svc,"professional_id":pro,"unit_price_cents":25000}]}))
        .await
        .status(201)
        .clone();
    let oid = sid(&o);
    // Antes de faturar não há recibo.
    s.get(&app, &format!("/api/orders/{oid}/print"))
        .await
        .status(409);

    // Dados da maquininha só em cartão, e o final tem 4 números.
    let bill = |pays: Value| json!({"payments": pays});
    s.post(
        &app,
        &format!("/api/orders/{oid}/bill"),
        bill(json!([{"kind":"method","method_id":cash,"amount_cents":25000,"card":{"nsu":"1"}}])),
    )
    .await
    .status(400);
    s.post(&app, &format!("/api/orders/{oid}/bill"), bill(json!([{"kind":"method","method_id":credit,"amount_cents":25000,"card":{"last4":"12a4"}}])))
        .await
        .status(400);
    s.post(
        &app,
        &format!("/api/orders/{oid}/bill"),
        bill(json!([
            {"kind":"method","method_id":credit,"amount_cents":20000,"installments":2,
             "card":{"brand":"Visa","nsu":"123456","auth_code":"998877","last4":"4242"}},
            {"kind":"method","method_id":cash,"amount_cents":10000}
        ])),
    )
    .await
    .ok();
    let d = s
        .get(&app, &format!("/api/orders/{oid}"))
        .await
        .ok()
        .clone();
    let card = d["payments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["method_id"] == credit.as_str())
        .unwrap();
    assert_eq!(card["card_nsu"], "123456");
    assert_eq!(card["card_last4"], "4242");

    // Recibo para a impressora: mesmo formato que o agente lê.
    let job = s
        .get(&app, &format!("/api/orders/{oid}/print"))
        .await
        .ok()
        .clone();
    assert_eq!(job["paid_cash"], true);
    let r: Receipt = serde_json::from_value(job["receipt"].clone()).unwrap();
    assert_eq!(r.salon, "Salão ar-a");
    assert!(r.unit_name.is_none(), "uma unidade só: sem nome da unidade");
    assert_eq!(r.client.as_deref(), Some("Maria Lima"));
    assert_eq!(r.items[0].description, "Coloração");
    assert_eq!(r.items[0].professional.as_deref(), Some("Ana Ribeiro"));
    assert_eq!(r.total_cents, 25000);
    assert_eq!(r.change_cents, 5000);
    assert_eq!(r.billed_at.len(), 16);
    let pay = r.payments.iter().find(|p| p.card.is_some()).unwrap();
    assert!(pay.label.ends_with("(2x)"));
    assert_eq!(
        pay.card.as_deref(),
        Some("Visa final 4242 NSU 123456 Aut. 998877")
    );
    assert!(r.link.as_deref().unwrap().contains("/recibo/"));
    let bytes = render(&r, Paper::Mm80, job["paid_cash"].as_bool().unwrap());
    assert!(bytes.ends_with(&DRAWER_KICK));

    // Gaveta sem venda: motivo obrigatório, quem não tem caixa não abre.
    s.post(&app, "/api/cash/drawer", json!({"reason":" "}))
        .await
        .status(400);
    s.post(
        &app,
        "/api/cash/drawer",
        json!({"reason":"Troco para a cliente"}),
    )
    .await
    .status(204);
    let p = app.member(&s, "professional", true).await;
    p.post(&app, "/api/cash/drawer", json!({"reason":"Quero abrir"}))
        .await
        .status(403);
    p.get(&app, &format!("/api/orders/{oid}/print"))
        .await
        .status(404);

    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let rows: Vec<(String, Option<Value>)> = sqlx::query_as(
        "SELECT action, after FROM audit_events WHERE action IN ('order.receipt_printed','cash.drawer_opened') ORDER BY occurred_at",
    )
    .fetch_all(tx.conn())
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1].1.as_ref().unwrap()["reason"],
        "Troco para a cliente"
    );
}
