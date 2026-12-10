//! Ranking da equipe (CO-10): pontuação ponderada, mínimo de comandas,
//! avaliação, regras do salão e o que a profissional enxerga.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn exec(pool: &PgPool, s: &Session, q: &str) {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(q.to_owned()))
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn bill(
    app: &TestApp,
    s: &Session,
    client: Option<&str>,
    svc: &str,
    pro: &str,
    method: &str,
    price: i64,
) -> String {
    let o = s
        .post(
            app,
            "/api/orders",
            json!({"client_id": client, "items":[{"kind":"service","service_id":svc,"professional_id":pro,"unit_price_cents":price}]}),
        )
        .await
        .status(201)
        .clone();
    let d = s
        .post(
            app,
            &format!("/api/orders/{}/bill", sid(&o)),
            json!({"payments":[{"kind":"method","method_id":method,"amount_cents":price}]}),
        )
        .await
        .ok()
        .clone();
    sid(&d)
}

fn row<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["display_name"] == name)
        .unwrap()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn ranking_pesos_e_visao(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rk-a").await;
    let mut ids = Vec::new();
    for n in ["Ana", "Bia", "Carla"] {
        ids.push(sid(s
            .post(&app, "/api/team/professionals", json!({"display_name": n}))
            .await
            .status(201)));
    }
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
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
    let x = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Xênia"}))
        .await
        .status(201));
    let y = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Yara"}))
        .await
        .status(201));

    // Regras: valida pesos e mínimos.
    s.put(
        &app,
        "/api/team/ranking/settings",
        json!({"occupancy":0,"ticket":0,"retention":0,"rating":0,"min_orders":2,"min_reviews":1,"show_team":false}),
    )
    .await
    .status(400);
    s.put(
        &app,
        "/api/team/ranking/settings",
        json!({"occupancy":0,"ticket":50,"retention":25,"rating":25,"min_orders":2,"min_reviews":1,"show_team":false}),
    )
    .await
    .ok();

    // Ana: 3 comandas caras, Xênia volta. Bia: 2 baratas. Carla: 1 só.
    let a1 = bill(&app, &s, Some(&x), &svc, &ids[0], &cash, 20000).await;
    bill(&app, &s, Some(&x), &svc, &ids[0], &cash, 20000).await;
    bill(&app, &s, Some(&y), &svc, &ids[0], &cash, 20000).await;
    let b1 = bill(&app, &s, Some(&y), &svc, &ids[1], &cash, 10000).await;
    bill(&app, &s, None, &svc, &ids[1], &cash, 10000).await;
    bill(&app, &s, None, &svc, &ids[2], &cash, 30000).await;
    exec(
        &pool,
        &s,
        &format!(
            "INSERT INTO reviews (tenant_id, id, order_id, professional_id, score)
             VALUES ('{t}', gen_random_uuid(), '{a1}', '{a}', 10), ('{t}', gen_random_uuid(), '{b1}', '{b}', 6)",
            t = s.tenant_id,
            a = ids[0],
            b = ids[1]
        ),
    )
    .await;

    let r = s.get(&app, "/api/team/ranking").await.ok().clone();
    assert_eq!(r["full"], true);
    assert_eq!(r["can_configure"], true);
    let ana = row(&r, "Ana");
    let bia = row(&r, "Bia");
    let carla = row(&r, "Carla");
    assert_eq!(ana["position"], 1);
    assert_eq!(bia["position"], 2);
    assert!(carla["position"].is_null());
    assert_eq!(carla["missing_orders"], 1);
    assert_eq!(ana["ticket_cents"], 20000);
    assert_eq!(ana["retention_bp"], 5000);
    assert_eq!(ana["rating_x100"], 1000);
    // Ana: ticket 1,0×50 + retorno 0,5×25 + nota 1,0×25 = 0,875.
    assert_eq!(ana["score"], 875);
    // Bia: ticket 0,5×50 + retorno 0 + nota 0,6×25 = 0,40.
    assert_eq!(bia["score"], 400);
    let leads: Vec<&str> = ana["leads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(leads.contains(&"ticket") && leads.contains(&"rating") && leads.contains(&"retention"));
    // Ordem: ranqueadas primeiro.
    assert_eq!(r["rows"][0]["display_name"], "Ana");
    assert_eq!(r["rows"][2]["display_name"], "Carla");
    // Período anterior sem comandas: sem movimento.
    assert!(ana["movement"].is_null());

    // A profissional vê só a própria linha (salão não liberou o ranking).
    let me = app.member(&s, "professional", true).await;
    let mine = me.professional_id.clone().unwrap();
    bill(&app, &s, None, &svc, &mine, &cash, 10000).await;
    bill(&app, &s, None, &svc, &mine, &cash, 10000).await;
    let v = me.get(&app, "/api/team/ranking").await.ok().clone();
    assert_eq!(v["full"], false);
    assert_eq!(v["can_configure"], false);
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["me"], true);
    assert!(rows[0]["position"].as_u64().is_some());
    me.put(
        &app,
        "/api/team/ranking/settings",
        json!({"occupancy":25,"ticket":25,"retention":25,"rating":25,"min_orders":2,"min_reviews":1,"show_team":true}),
    )
    .await
    .status(403);

    // Liberado: vê as colegas com posição e pontuação, sem os valores.
    s.put(
        &app,
        "/api/team/ranking/settings",
        json!({"occupancy":0,"ticket":50,"retention":25,"rating":25,"min_orders":2,"min_reviews":1,"show_team":true}),
    )
    .await
    .ok();
    let v = me.get(&app, "/api/team/ranking").await.ok().clone();
    let ana = row(&v, "Ana");
    assert_eq!(ana["position"], 1);
    assert_eq!(ana["score"], 875);
    assert!(ana["ticket_cents"].is_null());
    assert!(ana["orders"].is_null());
    let own = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["me"] == true)
        .unwrap();
    assert_eq!(own["ticket_cents"], 10000);

    // Sem acesso a comissões nem relatórios: nada.
    let st = app.member(&s, "stock", false).await;
    st.get(&app, "/api/team/ranking").await.status(403);

    // Ontem só a Bia entrou no ranking: hoje ela caiu uma posição.
    let today = r["period"]["today"].as_str().unwrap().to_owned();
    let mut old = Vec::new();
    for _ in 0..3 {
        old.push(bill(&app, &s, Some(&y), &svc, &ids[1], &cash, 50000).await);
    }
    exec(
        &pool,
        &s,
        &format!(
            "UPDATE orders SET billed_at = billed_at - interval '1 day' WHERE id IN ({})",
            old.iter()
                .map(|o| format!("'{o}'"))
                .collect::<Vec<_>>()
                .join(",")
        ),
    )
    .await;
    let d = s
        .get(&app, &format!("/api/team/ranking?from={today}&to={today}"))
        .await
        .ok()
        .clone();
    assert_eq!(row(&d, "Bia")["position"], 2);
    assert_eq!(row(&d, "Bia")["movement"], -1);
    assert!(row(&d, "Ana")["movement"].is_null());
}
