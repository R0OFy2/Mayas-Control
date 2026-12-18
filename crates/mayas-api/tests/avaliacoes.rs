//! Avaliações (MK-09, CM-08): link no recibo, nota de 0 a 10, NPS, tarefa
//! para nota baixa e permissões.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

/// Fatura uma comanda com recibo por WhatsApp e devolve o token do link.
async fn billed_with_receipt(
    app: &TestApp,
    s: &Session,
    pool: &PgPool,
    items: Value,
    client: &str,
    cash: &str,
    amount: i64,
) -> String {
    let o = s
        .post(
            app,
            "/api/orders",
            json!({"client_id": client, "items": items}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":amount}],"send_receipt":true}),
    )
    .await
    .ok();
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let body: String = sqlx::query_scalar(
        "SELECT body FROM outbound_messages WHERE kind = 'receipt' AND ref_id = $1",
    )
    .bind(sid(&o).parse::<uuid::Uuid>().unwrap())
    .fetch_one(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(body.contains("/avaliar/"), "{body}");
    body.split("/avaliar/")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn avaliacao_nps_e_tarefa(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rv-a").await;
    let ana = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","phone":"(11) 91234-5678"}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,"commission_bp":4000}),
        )
        .await
        .status(201));
    let cliente = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Bia Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash = methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap();
    let items = json!([{"kind":"service","service_id":corte,"professional_id":ana}]);

    let t1 = billed_with_receipt(&app, &s, &pool, items.clone(), &cliente, &cash, 10000).await;
    let f = app
        .call(
            axum::http::Method::GET,
            &format!("/api/public/review/{t1}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(f["answered"], false);
    assert_eq!(f["professionals"][0], "Ana");
    assert_eq!(f["client_first_name"], "Bia");

    // Nota inválida, depois nota baixa: vira tarefa e avisa o dono.
    app.call(
        axum::http::Method::POST,
        &format!("/api/public/review/{t1}"),
        None,
        Some(json!({"score": 11})),
    )
    .await
    .status(400);
    app.call(
        axum::http::Method::POST,
        &format!("/api/public/review/{t1}"),
        None,
        Some(json!({"score": 4, "comment": "Atrasou 40 minutos"})),
    )
    .await
    .ok();
    app.call(
        axum::http::Method::POST,
        &format!("/api/public/review/{t1}"),
        None,
        Some(json!({"score": 10})),
    )
    .await
    .status(409);
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        n.as_array()
            .unwrap()
            .iter()
            .any(|x| x["event"] == "review.low" && x["title"].as_str().unwrap().contains("nota 4"))
    );

    // Segunda visita, nota 10 autorizando a página pública.
    let t2 = billed_with_receipt(&app, &s, &pool, items, &cliente, &cash, 10000).await;
    app.call(
        axum::http::Method::POST,
        &format!("/api/public/review/{t2}"),
        None,
        Some(json!({"score": 10, "comment": "Amei o corte!", "allow_public": true})),
    )
    .await
    .ok();

    let l = s.get(&app, "/api/reviews").await.ok().clone();
    assert_eq!(l["reviews"].as_array().unwrap().len(), 2);
    assert_eq!(l["nps"]["score"], 0);
    assert_eq!(l["open_followups"], 1);
    assert_eq!(l["by_professional"][0]["professional_name"], "Ana");
    let open = s.get(&app, "/api/reviews?open=true").await.ok().clone();
    let low = sid(&open["reviews"][0]);

    // Recepção vê, mas não trata a tarefa.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/reviews").await.ok();
    rec.put(
        &app,
        &format!("/api/reviews/{low}/followup"),
        json!({"status":"done","notes":"x"}),
    )
    .await
    .status(403);
    // Tratar exige anotar o que foi feito.
    s.put(
        &app,
        &format!("/api/reviews/{low}/followup"),
        json!({"status":"done"}),
    )
    .await
    .status(400);
    let r = s
        .put(
            &app,
            &format!("/api/reviews/{low}/followup"),
            json!({"status":"done","notes":"Liguei e ofereci retorno sem custo"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["followup"], "done");
    let l = s.get(&app, "/api/reviews").await.ok().clone();
    assert_eq!(l["open_followups"], 0);
    // Esconder da página pública.
    let good = l["reviews"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["score"] == 10)
        .map(sid)
        .unwrap();
    let r = s
        .put(
            &app,
            &format!("/api/reviews/{good}/visibility"),
            json!({"hidden": true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["hidden"], true);
}
