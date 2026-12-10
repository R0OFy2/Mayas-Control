//! Agente local da recepção: origem permitida, configuração salva,
//! recibo com gaveta, gaveta avulsa e cobrança na maquininha.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use mayas_devices::agent::{Agent, router};
use mayas_devices::escpos::DRAWER_KICK;
use serde_json::{Value, json};
use tower::ServiceExt;

const SITE: &str = "https://studio.mayascontrol.com.br";

async fn call(
    a: &Agent,
    method: &str,
    uri: &str,
    origin: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value, axum::http::HeaderMap) {
    let mut r = Request::builder().method(method).uri(uri);
    if let Some(o) = origin {
        r = r.header("origin", o);
    }
    let req = match body {
        Some(b) => r
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => r.body(Body::empty()),
    }
    .unwrap();
    let res = router(a.clone()).oneshot(req).await.unwrap();
    let st = res.status();
    let h = res.headers().clone();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&b).unwrap_or(Value::Null), h)
}

fn receipt() -> Value {
    json!({
        "salon": "Studio Ipê", "unit_name": null, "unit_address": null, "unit_phone": null, "document": null,
        "number": 7, "billed_at": "10/12/2026 15:00", "client": "Maria", "operator": null,
        "items": [{"description":"Corte","professional":"Ana","qty_milli":1000,"net_cents":12000}],
        "subtotal_cents": 12000, "discount_cents": 0, "tip_cents": 0, "total_cents": 12000,
        "change_cents": 3000, "debt_cents": 0,
        "payments": [{"label":"Dinheiro","amount_cents":15000,"card":null}],
        "link": null, "footer": null
    })
}

#[tokio::test]
async fn agente_completo() {
    let dir = std::env::temp_dir().join(format!("agente-{}", uuid::Uuid::now_v7()));
    let path = dir.join("config.json");
    let a = Agent::load(Some(path.clone()), "mayascontrol.com.br");

    // Site estranho não chama; o domínio do Mayas e localhost chamam.
    let (st, v, _) = call(
        &a,
        "POST",
        "/drawer",
        Some("https://golpe.example.com"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v["error"], "origin");
    let (st, _, _) = call(
        &a,
        "GET",
        "/status",
        Some("https://mayascontrol.com.br.golpe.com"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, h) = call(&a, "OPTIONS", "/print/receipt", Some(SITE), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(h["access-control-allow-origin"], SITE);
    assert_eq!(h["access-control-allow-private-network"], "true");
    let (st, v, _) = call(&a, "GET", "/status", Some("http://localhost:5173"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["printer"], false);
    assert!(v["terminal"].is_null());

    // Sem impressora: 409 com a explicação.
    let (st, v, _) = call(
        &a,
        "POST",
        "/print/receipt",
        Some(SITE),
        Some(json!({"receipt": receipt(), "paid_cash": true})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert!(v["message"].as_str().unwrap().contains("impressora"));
    let (st, _, _) = call(&a, "PUT", "/config", Some(SITE), Some(json!({"printer":{"kind":"network","address":" ","paper":"80"},"drawer_on_cash":true,"print_on_bill":false,"terminal":"none"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Configura impressora (memória) e maquininha simulada; fica salvo.
    let cfg = json!({"printer":{"kind":"memory","paper":"58"},"drawer_on_cash":true,"print_on_bill":true,"terminal":"simulated"});
    let (st, _, _) = call(&a, "PUT", "/config", Some(SITE), Some(cfg.clone())).await;
    assert_eq!(st, StatusCode::OK);
    let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["printer"]["paper"], "58");
    let again = Agent::load(Some(path.clone()), "mayascontrol.com.br");
    let (_, v, _) = call(&again, "GET", "/status", None, None).await;
    assert_eq!(v["printer"], true);
    assert_eq!(v["paper"], "58");
    assert_eq!(v["terminal"], "Maquininha simulada");

    // Recibo pago em dinheiro abre a gaveta; com cartão, não.
    let (st, _, _) = call(
        &a,
        "POST",
        "/print/receipt",
        Some(SITE),
        Some(json!({"receipt": receipt(), "paid_cash": true})),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _, _) = call(
        &a,
        "POST",
        "/print/receipt",
        Some(SITE),
        Some(json!({"receipt": receipt(), "paid_cash": false})),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    call(&a, "POST", "/drawer", Some(SITE), None).await;
    call(&a, "POST", "/print/test", Some(SITE), None).await;
    let (_, v, _) = call(&a, "GET", "/print/spool", Some(SITE), None).await;
    assert_eq!(v["count"], 4);
    assert!(v["last"].as_str().unwrap().contains("Teste de impressão"));
    let docs = a.spool.take();
    assert_eq!(docs.len(), 4);
    assert!(docs[0].ends_with(&DRAWER_KICK));
    assert!(!docs[1].ends_with(&DRAWER_KICK));
    assert_eq!(docs[2], DRAWER_KICK.to_vec());
    assert!(String::from_utf8_lossy(&docs[3]).contains("Teste de impress"));

    // Maquininha: aguarda, aprova; recusa e cancelamento.
    let (st, c, _) = call(
        &a,
        "POST",
        "/card/charges",
        Some(SITE),
        Some(json!({"amount_cents": 12000, "kind": "credit", "installments": 2, "reference": "7"})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(c["status"], "pending");
    let id = c["id"].as_str().unwrap().to_owned();
    let (st, _, _) = call(
        &a,
        "POST",
        "/card/charges",
        Some(SITE),
        Some(json!({"amount_cents": 100, "kind": "debit"})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    let mut last = Value::Null;
    for _ in 0..3 {
        last = call(&a, "GET", &format!("/card/charges/{id}"), Some(SITE), None)
            .await
            .1;
    }
    assert_eq!(last["status"], "approved");
    assert_eq!(last["brand"], "Visa");
    assert_eq!(last["request"]["installments"], 2);
    let (st, _, _) = call(
        &a,
        "POST",
        "/card/charges",
        Some(SITE),
        Some(json!({"amount_cents": 100, "kind": "debit", "installments": 3})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, c, _) = call(
        &a,
        "POST",
        "/card/charges",
        Some(SITE),
        Some(json!({"amount_cents": 100, "kind": "debit"})),
    )
    .await;
    let (st, v, _) = call(
        &a,
        "POST",
        &format!("/card/charges/{}/cancel", c["id"].as_str().unwrap()),
        Some(SITE),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["status"], "cancelled");
    let (st, _, _) = call(
        &a,
        "GET",
        &format!("/card/charges/{}", uuid::Uuid::now_v7()),
        Some(SITE),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let _ = std::fs::remove_dir_all(dir);
}
