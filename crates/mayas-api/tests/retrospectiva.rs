//! Retrospectiva anual do salão (RL-08): cartões do ano, comparação com o
//! ano anterior, permissões e link público sem valores.

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn exec(pool: &PgPool, s: &Session, sql: &'static str) {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    sqlx::query(sql).execute(tx.conn()).await.unwrap();
    tx.commit().await.unwrap();
}

fn card<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == k)
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn retrospectiva_do_ano(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rt-a").await;
    let day = json!([{"start":480,"end":1200}]);
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":{"days":[day, day, day, day, day, day, day]}}),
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
            json!({"name":"Escova","duration_min":30,"price_cents":5000}),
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

    let now =
        time::OffsetDateTime::now_utc().to_offset(time::UtcOffset::from_hms(-3, 0, 0).unwrap());
    let (y, prev, mi) = (
        now.year(),
        now.year() - 1,
        usize::from(u8::from(now.month())) - 1,
    );
    let cur = format!("/api/reports/retrospective?year={y}");
    // Sem movimento: só abertura e encerramento.
    let v = s.get(&app, &cur).await.ok().clone();
    assert_eq!(v["year"], y);
    assert_eq!(v["partial"], true);
    assert_eq!(v["cards"].as_array().unwrap().len(), 2);

    let maria = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Maria Lima"}))
        .await
        .status(201));
    let lia = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Lia Rocha"}))
        .await
        .status(201));
    for (client, svc, price) in [
        (&maria, &corte, 10000),
        (&maria, &corte, 10000),
        (&lia, &escova, 5000),
        (&lia, &corte, 10000),
    ] {
        let o = s
            .post(&app, "/api/orders", json!({"client_id": client, "items":[{"kind":"service","service_id":svc,"professional_id":pro,"unit_price_cents":price}]}))
            .await
            .status(201)
            .clone();
        s.post(
            &app,
            &format!("/api/orders/{}/bill", sid(&o)),
            json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":price}]}),
        )
        .await
        .ok();
    }
    // Uma comanda de Lia foi no ano passado (base da comparação).
    exec(
        &pool,
        &s,
        "UPDATE orders SET billed_at = billed_at - interval '1 year'
         WHERE id = (SELECT id FROM orders WHERE total_cents = 5000 LIMIT 1)",
    )
    .await;

    let v = s.get(&app, &cur).await.ok().clone();
    assert_eq!(v["years"], json!([y, prev]));
    assert_eq!(card(&v, "revenue").unwrap()["value"], "R$ 300,00");
    // Mesmo período do ano anterior: R$ 50 → R$ 300.
    assert_eq!(
        card(&v, "revenue").unwrap()["caption"],
        format!("faturados, 500% a mais que em {prev}")
    );
    assert_eq!(card(&v, "service").unwrap()["value"], "Corte");
    assert_eq!(card(&v, "service").unwrap()["caption"], "feito 3 vezes");
    assert_eq!(card(&v, "professional").unwrap()["value"], "Ana");
    // Lia já era cliente em 2025: só Maria é nova; Maria voltou.
    assert_eq!(card(&v, "clients").unwrap()["value"], "1");
    assert!(
        card(&v, "clients").unwrap()["caption"]
            .as_str()
            .unwrap()
            .contains("1 voltaram")
    );
    assert_eq!(card(&v, "thanks").unwrap()["value"], "3");
    assert_eq!(v["by_month"][mi], 30000);
    assert_eq!(v["can_share"], true);

    // Ano passado fechado.
    let v25 = s
        .get(&app, &format!("/api/reports/retrospective?year={prev}"))
        .await
        .ok()
        .clone();
    assert_eq!(v25["partial"], false);
    assert_eq!(
        card(&v25, "thanks").unwrap()["title"],
        format!("Obrigado, {prev}!")
    );
    s.get(&app, &format!("/api/reports/retrospective?year={}", y + 2))
        .await
        .status(400);

    // Profissional (só os seus) não vê; recepção sem relatórios também não.
    app.member(&s, "professional", true)
        .await
        .get(&app, "/api/reports/retrospective")
        .await
        .status(403);
    app.member(&s, "reception", false)
        .await
        .get(&app, "/api/reports/retrospective")
        .await
        .status(403);

    // Link público sem valores.
    let sh = s
        .post(
            &app,
            "/api/reports/retrospective/share",
            json!({"year": y, "show_money": false}),
        )
        .await
        .ok()
        .clone();
    let path = sh["path"].as_str().unwrap();
    assert!(path.starts_with("/retrospectiva/"));
    let token = path.trim_start_matches("/retrospectiva/");
    let p = app
        .call(
            Method::GET,
            &format!("/api/public/retrospective/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert!(card(&p, "revenue").is_none());
    assert!(p["by_month"].as_array().unwrap().is_empty());
    assert!(!p.to_string().contains("R$"));
    assert_eq!(p["can_share"], false);
    // Com valores.
    let sh = s
        .post(
            &app,
            "/api/reports/retrospective/share",
            json!({"year": y, "show_money": true}),
        )
        .await
        .ok()
        .clone();
    let token = sh["path"]
        .as_str()
        .unwrap()
        .trim_start_matches("/retrospectiva/");
    let p = app
        .call(
            Method::GET,
            &format!("/api/public/retrospective/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert!(card(&p, "revenue").is_some());
    app.call(
        Method::GET,
        "/api/public/retrospective/nao-existe",
        None,
        None,
    )
    .await
    .status(404);
}
