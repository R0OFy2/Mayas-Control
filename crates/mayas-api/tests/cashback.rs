//! Cashback por item (MK-10): geração no faturamento com validade, teto e
//! mínimo de uso por comanda, estorno na reabertura e permissões.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn gera_usa_e_estorna_cashback(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cb-a").await;
    let ana = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana"}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
        )
        .await
        .status(201));
    let escova = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Escova","duration_min":40,"price_cents":6000}),
        )
        .await
        .status(201));
    let shampoo = sid(s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","measure":"ml","content_milli":300000,"sale_price_cents":5000}),
        )
        .await
        .status(201));
    let cliente = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Mariana","phone":"(11) 98765-4321"}),
        )
        .await
        .status(201));
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let pix = methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "pix")
        .map(sid)
        .unwrap();

    // Começa desligado; regras fora da faixa são recusadas.
    let v = s.get(&app, "/api/cashback").await.ok().clone();
    assert_eq!(v["settings"]["enabled"], false);
    assert_eq!(v["items"].as_array().unwrap().len(), 3);
    let r = s
        .put(
            &app,
            "/api/cashback",
            json!({"enabled":true,"default_bp":500,"validity_days":2,"max_use_bp":5000,"min_order_cents":0}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "validity_days");
    s.put(
        &app,
        "/api/cashback",
        json!({"enabled":true,"default_bp":500,"validity_days":60,"max_use_bp":3000,"min_order_cents":6000}),
    )
    .await
    .ok();
    // Corte 10%, escova sem cashback, shampoo no padrão (5%).
    s.put(
        &app,
        &format!("/api/cashback/items/service/{corte}"),
        json!({"cashback_bp":1000}),
    )
    .await
    .ok();
    s.put(
        &app,
        &format!("/api/cashback/items/service/{escova}"),
        json!({"cashback_bp":0}),
    )
    .await
    .ok();
    s.put(
        &app,
        &format!("/api/cashback/items/service/{corte}"),
        json!({"cashback_bp":6000}),
    )
    .await
    .status(400);

    // Comanda 1: R$ 100 + R$ 60 + R$ 50 = R$ 210 → gera 10 + 0 + 2,50.
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id": cliente, "items":[
                {"kind":"service","service_id":corte,"professional_id":ana},
                {"kind":"service","service_id":escova,"professional_id":ana},
                {"kind":"product","product_id":shampoo}
            ]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(o["cashback"]["enabled"], true);
    assert_eq!(o["cashback"]["limit_cents"], 6300);
    let id1 = sid(&o);
    let b = s
        .post(
            &app,
            &format!("/api/orders/{id1}/bill"),
            json!({"payments":[{"kind":"method","method_id":pix,"amount_cents":21000}]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b["cashback"]["earned_cents"], 1250);
    assert_eq!(b["wallet"]["cashback_cents"], 1250);
    let items = b["items"].as_array().unwrap();
    assert_eq!(items[0]["cashback_cents"], 1000);
    assert_eq!(items[1]["cashback_cents"], 0);
    // Crédito com validade de 60 dias no extrato da cliente.
    let led = s
        .get(
            &app,
            &format!("/api/clients/{cliente}/ledger?wallet=cashback"),
        )
        .await
        .ok()
        .clone();
    let e = led.as_array().or_else(|| led["items"].as_array()).unwrap()[0].clone();
    assert!(e["expires_on"].is_string(), "{e}");

    // Comanda 2: shampoo, R$ 50, abaixo do mínimo de R$ 60.
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id": cliente, "items":[{"kind":"product","product_id":shampoo}]}),
        )
        .await
        .status(201)
        .clone();
    let id2 = sid(&o);
    assert_eq!(o["cashback"]["limit_cents"], 0);
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id2}/bill"),
            json!({"payments":[{"kind":"cashback","amount_cents":500},
                               {"kind":"method","method_id":pix,"amount_cents":4500}]}),
        )
        .await;
    let e = r.status(400).to_string();
    assert!(e.contains("a partir de R$ 60,00"), "{e}");
    s.post(
        &app,
        &format!("/api/orders/{id2}/items"),
        json!({"kind":"service","service_id":corte,"professional_id":ana}),
    )
    .await
    .status(201);
    // Total R$ 150 → teto R$ 45; saldo R$ 12,50.
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id2}/bill"),
            json!({"payments":[{"kind":"cashback","amount_cents":5000},
                               {"kind":"method","method_id":pix,"amount_cents":10000}]}),
        )
        .await;
    assert!(
        r.status(400)
            .to_string()
            .contains("Cashback disponível: R$ 12,50")
    );
    let b = s
        .post(
            &app,
            &format!("/api/orders/{id2}/bill"),
            json!({"payments":[{"kind":"cashback","amount_cents":1250},
                               {"kind":"method","method_id":pix,"amount_cents":13750}]}),
        )
        .await
        .ok()
        .clone();
    // Gera sobre o que não foi pago com cashback: (150 − 12,50)/150 de
    // (R$ 10 + R$ 2,50) = R$ 11,46.
    assert_eq!(b["cashback"]["earned_cents"], 1146);
    assert_eq!(b["wallet"]["cashback_cents"], 1146);

    // Reabrir: tira o que gerou e devolve o que usou (com validade).
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id2}/reopen"),
            json!({"reason":"Lançou errado"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["cashback"]["earned_cents"], 0);
    assert_eq!(r["wallet"]["cashback_cents"], 1250);

    let v = s.get(&app, "/api/cashback").await.ok().clone();
    assert_eq!(v["summary"]["outstanding_cents"], 1250);
    assert_eq!(v["summary"]["clients_with_balance"], 1);
    assert_eq!(v["summary"]["earned_month_cents"], 1250 + 1146);
    assert_eq!(v["summary"]["used_month_cents"], 0);

    let a = s
        .get(&app, "/api/audit?entity_type=tenant")
        .await
        .ok()
        .to_string();
    assert!(a.contains("cashback.settings"));
    let a = s
        .get(&app, "/api/audit?entity_type=service")
        .await
        .ok()
        .to_string();
    assert!(a.contains("cashback.item_rate"));

    // Recepção vê, mas não muda as regras.
    let rec = app.member(&s, "reception", false).await;
    assert_eq!(rec.get(&app, "/api/cashback").await.ok()["can_edit"], false);
    rec.put(&app, "/api/cashback", json!({"enabled":false}))
        .await
        .status(403);
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/cashback").await.status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn desligado_nao_gera_e_sem_cliente_nao_gera(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cb-b").await;
    let shampoo = sid(s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","measure":"ml","content_milli":300000,"sale_price_cents":5000}),
        )
        .await
        .status(201));
    let cliente = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Lia"}))
        .await
        .status(201));
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let pix = methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "pix")
        .map(sid)
        .unwrap();
    let bill = |client: Option<String>| {
        let s = &s;
        let app = &app;
        let pix = pix.clone();
        let shampoo = shampoo.clone();
        async move {
            let o = s
                .post(
                    app,
                    "/api/orders",
                    json!({"client_id": client, "items":[{"kind":"product","product_id":shampoo}]}),
                )
                .await
                .status(201)
                .clone();
            s.post(
                app,
                &format!("/api/orders/{}/bill", sid(&o)),
                json!({"payments":[{"kind":"method","method_id":pix,"amount_cents":5000}]}),
            )
            .await
            .ok()
            .clone()
        }
    };
    let b = bill(Some(cliente.clone())).await;
    assert_eq!(b["cashback"]["enabled"], false);
    assert_eq!(b["cashback"]["earned_cents"], 0);
    s.put(&app, "/api/cashback", json!({"enabled":true}))
        .await
        .ok();
    let b = bill(None).await;
    assert_eq!(b["cashback"]["earned_cents"], 0);
    let b = bill(Some(cliente)).await;
    assert_eq!(b["cashback"]["earned_cents"], 250);
}
