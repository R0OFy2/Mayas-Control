//! Multiunidade (PL-04): limite do plano, cadastro, profissional, comanda,
//! caixa e estoque por unidade, pessoa restrita a uma unidade, relatório
//! consolidado e arquivamento com travas.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(sid).collect()
}

async fn count(pool: &PgPool, s: &Session, sql: &'static str) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar(sql).fetch_one(tx.conn()).await.unwrap();
    tx.commit().await.unwrap();
    n
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn unidades_completo(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("mu-a").await;

    // Uma unidade de saída; o plano do teste (Equipe) não deixa criar outra.
    let v = s.get(&app, "/api/units").await.ok().clone();
    assert_eq!(v["units"].as_array().unwrap().len(), 1);
    assert_eq!(v["max_units"], 1);
    assert_eq!(v["can_manage"], true);
    let main = sid(&v["units"][0]);
    let r = s
        .post(&app, "/api/units", json!({"name":"Centro"}))
        .await
        .status(409)
        .clone();
    assert!(r["message"].as_str().unwrap().contains("Rede"));

    s.put(&app, "/api/subscription/plan", json!({"plan":"rede"}))
        .await
        .ok();
    assert!(s.get(&app, "/api/units").await.ok()["max_units"].is_null());

    // Validações.
    s.post(&app, "/api/units", json!({"name":"  "}))
        .await
        .status(400);
    s.post(&app, "/api/units", json!({"name":"Centro","phone":"123"}))
        .await
        .status(400);
    let rec = app.member(&s, "reception", false).await;
    rec.post(&app, "/api/units", json!({"name":"Centro"}))
        .await
        .status(403);

    let centro = s
        .post(
            &app,
            "/api/units",
            json!({"name":"Centro","phone":"(11) 3333-4444",
                   "address":{"street":"Rua A","number":"10","city":"São Paulo","x":"ignorado"}}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(centro["address"]["city"], "São Paulo");
    assert!(centro["address"]["x"].is_null());
    let b = sid(&centro);
    s.post(&app, "/api/units", json!({"name":"centro"}))
        .await
        .status(400);
    let v = s
        .put(
            &app,
            &format!("/api/units/{b}"),
            json!({"name":"Unidade Centro","phone":"11333344445","version": centro["version"]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["name"], "Unidade Centro");
    // Versão velha = conflito.
    s.put(
        &app,
        &format!("/api/units/{b}"),
        json!({"name":"Outro","version": centro["version"]}),
    )
    .await
    .status(409);

    // Profissional na nova unidade.
    let day = json!([{"start":480,"end":1200}]);
    let ana = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana Centro","unit_id": b,
                   "schedule":{"days":[day, day, day, day, day, day, day]}}),
        )
        .await
        .status(201));
    s.post(
        &app,
        "/api/team/professionals",
        json!({"display_name":"X","unit_id": uuid::Uuid::now_v7()}),
    )
    .await
    .status(400);

    // A agenda mostra só as profissionais da unidade escolhida no topo.
    let all = s.get(&app, "/api/agenda").await.ok().clone();
    assert!(all["professionals"].as_array().unwrap().len() >= 2);
    let only_b = s.get_in(&app, &b, "/api/agenda").await.ok().clone();
    let names: Vec<&str> = only_b["professionals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Ana Centro"]);

    // Comanda e caixa gravam na unidade escolhida.
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
        )
        .await
        .status(201));
    let cash = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap();
    let ob = s
        .post_in(&app, &b, "/api/orders", json!({"items":[{"kind":"service","service_id":svc,"professional_id":ana,"unit_price_cents":10000}]}))
        .await
        .status(201)
        .clone();
    assert_eq!(ob["unit_id"], b);
    let oa = s
        .post(&app, "/api/orders", json!({"items":[{"kind":"service","service_id":svc,"professional_id":ana,"unit_price_cents":4000}]}))
        .await
        .status(201)
        .clone();
    assert_eq!(oa["unit_id"], main);
    for (o, cents) in [(&ob, 10000), (&oa, 4000)] {
        s.post(
            &app,
            &format!("/api/orders/{}/bill", sid(o)),
            json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":cents}]}),
        )
        .await
        .ok();
    }
    assert_eq!(
        ids(s.get_in(&app, &b, "/api/orders").await.ok()),
        vec![sid(&ob)]
    );
    assert_eq!(ids(s.get(&app, "/api/orders").await.ok()).len(), 2);
    let cs = s
        .post_in(
            &app,
            &b,
            "/api/cash/sessions",
            json!({"opening_cents":5000}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(cs["session"]["unit_id"], b);

    // Estoque separado por unidade.
    let sh = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Shampoo","measure":"ml","content_milli":300000,"cost_cents":3000,"sale_price_cents":5000,"min_stock_milli":600000}))
        .await
        .status(201));
    s.post_in(
        &app,
        &b,
        "/api/stock/adjustments",
        json!({"product_id":sh,"mode":"in","qty_milli":300000,"notes":"Saldo inicial"}),
    )
    .await
    .status(201);
    let pos = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .find(|p| p["product_id"] == sh.as_str())
            .unwrap()["qty_milli"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(
        pos(s.get_in(&app, &b, "/api/stock/positions").await.ok()),
        300_000
    );
    assert_eq!(
        pos(s.get_in(&app, &main, "/api/stock/positions").await.ok()),
        0
    );

    // Recepcionista só no Centro: listas presas à unidade, mesmo pedindo outra.
    let rec_id = rec.user_id.clone();
    s.put(
        &app,
        &format!("/api/team/users/{rec_id}/units"),
        json!({"unit_ids":[b]}),
    )
    .await
    .ok();
    let uu = s.get(&app, "/api/team/user-units").await.ok().clone();
    assert_eq!(uu[0]["unit_ids"], json!([b]));
    assert_eq!(ids(rec.get(&app, "/api/orders").await.ok()), vec![sid(&ob)]);
    assert_eq!(
        ids(rec.get_in(&app, &main, "/api/orders").await.ok()),
        vec![sid(&ob)]
    );
    rec.get(&app, &format!("/api/orders/{}", sid(&oa)))
        .await
        .status(404);
    rec.get(&app, &format!("/api/orders?unit_id={main}"))
        .await
        .status(400);
    let ru = rec.get(&app, "/api/units").await.ok().clone();
    assert_eq!(ru["current"], b);
    assert_eq!(ru["can_manage"], false);
    // Marcar todas = sem restrição; a dona nunca é restrita.
    s.put(
        &app,
        &format!("/api/team/users/{rec_id}/units"),
        json!({"unit_ids":[b, main]}),
    )
    .await
    .ok();
    assert_eq!(ids(rec.get(&app, "/api/orders").await.ok()).len(), 2);
    s.put(
        &app,
        &format!("/api/team/users/{}/units", s.user_id),
        json!({"unit_ids":[b]}),
    )
    .await
    .status(409);

    // Relatório consolidado.
    let r = s.get(&app, "/api/reports/units").await.ok().clone();
    let rows = r["units"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let rb = rows.iter().find(|x| x["unit_id"] == b.as_str()).unwrap();
    assert_eq!(rb["revenue_cents"], 10000);
    assert_eq!(rb["orders"], 1);
    assert_eq!(rb["ticket_cents"], 10000);
    assert_eq!(rb["share_bp"], 7142);
    assert_eq!(rb["stock_value_cents"], 3000);
    assert_eq!(rb["low_stock"], 1);
    assert_eq!(r["total"]["revenue_cents"], 14000);
    assert_eq!(r["total_ticket_cents"], 7000);
    rec.get(&app, "/api/reports/units").await.status(403);

    // Arquivar: travas e auditoria.
    let r = s
        .delete(&app, &format!("/api/units/{b}"))
        .await
        .status(409)
        .clone();
    assert!(r["message"].as_str().unwrap().contains("profissionais"));
    let c = sid(s
        .post(&app, "/api/units", json!({"name":"Shopping"}))
        .await
        .status(201));
    s.delete(&app, &format!("/api/units/{c}")).await.status(204);
    assert_eq!(
        s.get(&app, "/api/units").await.ok()["units"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    s.delete(&app, &format!("/api/units/{c}")).await.status(404);
    // Mudar a Ana de unidade libera a trava das profissionais; sobra o caixa.
    s.put(
        &app,
        &format!("/api/team/professionals/{ana}"),
        json!({"display_name":"Ana Centro","unit_id": main}),
    )
    .await
    .ok();
    let r = s
        .delete(&app, &format!("/api/units/{b}"))
        .await
        .status(409)
        .clone();
    assert!(r["message"].as_str().unwrap().contains("caixa"));

    let n = count(
        &pool,
        &s,
        "SELECT count(*) FROM audit_events WHERE action IN ('unit.created','unit.updated','unit.archived','user.units_changed')",
    )
    .await;
    assert_eq!(n, 6);
}
