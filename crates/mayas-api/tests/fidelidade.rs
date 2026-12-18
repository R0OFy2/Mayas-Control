//! Fidelidade por pontos e níveis e indicação premiada (MK-11).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn q_i64(pool: &PgPool, s: &Session, q: &str) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let v: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(q.to_owned()))
        .fetch_one(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    v
}

async fn q_str(pool: &PgPool, s: &Session, q: &str) -> String {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let v: String = sqlx::query_scalar(sqlx::AssertSqlSafe(q.to_owned()))
        .fetch_one(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    v
}

async fn bill(
    app: &TestApp,
    s: &Session,
    client: &str,
    svc: &str,
    pro: &str,
    cash: &str,
) -> String {
    let o = s
        .post(app, "/api/orders", json!({"client_id": client, "items":[{"kind":"service","service_id":svc,"professional_id":pro,"unit_price_cents":10000}]}))
        .await
        .status(201)
        .clone();
    let id = sid(&o);
    s.post(
        app,
        &format!("/api/orders/{id}/bill"),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":10000}]}),
    )
    .await
    .ok();
    id
}

async fn card(app: &TestApp, s: &Session, client: &str) -> Value {
    s.get(app, &format!("/api/clients/{client}/loyalty"))
        .await
        .ok()
        .clone()
}

fn cfg(enabled: bool) -> Value {
    json!({"enabled": enabled, "points_per_real": 1, "validity_days": 365,
           "tiers": [{"name":"Bronze","min_points":0,"bonus_bp":0},{"name":"Prata","min_points":150,"bonus_bp":1000},{"name":"Ouro","min_points":400,"bonus_bp":2000}],
           "referral_enabled": true, "referrer_points": 50, "referred_points": 20})
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn pontos_niveis_e_indicacao(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("fd-a").await;
    let day = json!([{"start":480,"end":1200}]);
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":{"days":[day, day, day, day, day, day, day]}}),
        )
        .await
        .status(201));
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
    let maria = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Maria Lima","phone":"(11) 98888-1111"}),
        )
        .await
        .status(201));

    // Desligado: comanda não dá ponto e não há link.
    bill(&app, &s, &maria, &svc, &pro, &cash).await;
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["enabled"], false);
    assert_eq!(c["balance"], 0);
    assert!(c["referral_path"].is_null());

    // Regras validadas.
    let mut bad = cfg(true);
    bad["tiers"][0]["min_points"] = json!(10);
    assert_eq!(
        s.put(&app, "/api/loyalty/settings", bad).await.status(400)["field"],
        "tiers"
    );
    s.put(&app, "/api/loyalty/settings", cfg(true)).await.ok();

    // R$ 100 = 100 pontos; com 150 em 12 meses vira Prata (+10%).
    bill(&app, &s, &maria, &svc, &pro, &cash).await;
    bill(&app, &s, &maria, &svc, &pro, &cash).await;
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["balance"], 200);
    assert_eq!(c["tier"]["name"], "Prata");
    bill(&app, &s, &maria, &svc, &pro, &cash).await;
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["balance"], 310);
    assert_eq!(c["next_tier"]["name"], "Ouro");
    assert_eq!(c["next_missing"], 90);
    let path = c["referral_path"].as_str().unwrap().to_owned();
    assert!(path.starts_with("/s/fd-a?indicacao="));
    let code = c["referral_code"].as_str().unwrap().to_owned();
    // O código não muda.
    assert_eq!(card(&app, &s, &maria).await["referral_code"], code.as_str());

    // Link público.
    let r = app
        .call(
            Method::GET,
            &format!("/api/public/salon/fd-a/referral/{code}"),
            None,
            None,
        )
        .await;
    let r = r.ok().clone();
    assert_eq!(r["referrer_first_name"], "Maria");
    assert_eq!(r["referred_points"], 20);
    app.call(
        Method::GET,
        "/api/public/salon/fd-a/referral/ZZZZZZZ",
        None,
        None,
    )
    .await
    .status(404);

    // Reserva online pelo link: nova cliente fica com a indicação pendente.
    s.put(&app, "/api/public-page", json!({
        "page": {"enabled": true, "about": "", "amenities": [], "photos": [], "show_reviews": false},
        "booking": {"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":0,"pay_local":true,"pay_pix":false,"pay_card":false,"hold_min":30},
        "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
    })).await.ok();
    let date = q_str(
        &pool,
        &s,
        "SELECT to_char((now() AT TIME ZONE timezone)::date + 2, 'YYYY-MM-DD') FROM tenants",
    )
    .await;
    app.call(Method::POST, "/api/public/salon/fd-a/book", None, Some(json!({
        "services":[svc],"professional_id":pro,"date":date,"start_min":600,"name":"Joana Prado","phone":"(11) 97777-2222",
        "accept_terms":true,"pay":"local","referral": code.to_lowercase()
    }))).await.status(201);
    let prog = s.get(&app, "/api/loyalty").await.ok().clone();
    assert_eq!(prog["referrals"][0]["status"], "pending");
    assert_eq!(prog["referrals"][0]["origin"], "link");
    assert_eq!(prog["overview"]["referrals_pending"], 1);
    let joana = prog["referrals"][0]["referred_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Primeira comanda da Joana: ela ganha 100 + 20 e a Maria ganha 50.
    let o = bill(&app, &s, &joana, &svc, &pro, &cash).await;
    assert_eq!(card(&app, &s, &joana).await["balance"], 120);
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["balance"], 360);
    assert_eq!(c["referrals"][0]["status"], "rewarded");
    assert_eq!(
        q_i64(
            &pool,
            &s,
            "SELECT count(*) FROM outbound_messages WHERE kind = 'referral_reward'"
        )
        .await,
        1
    );

    // Reabrir estorna tudo e a indicação volta a pendente; fechar de novo premia de novo.
    s.post(
        &app,
        &format!("/api/orders/{o}/reopen"),
        json!({"reason":"Valor errado"}),
    )
    .await
    .ok();
    assert_eq!(card(&app, &s, &joana).await["balance"], 0);
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["balance"], 310);
    assert_eq!(c["referrals"][0]["status"], "pending");
    s.post(
        &app,
        &format!("/api/orders/{o}/bill"),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":10000}]}),
    )
    .await
    .ok();
    assert_eq!(card(&app, &s, &maria).await["balance"], 360);
    // Segunda comanda não premia de novo.
    bill(&app, &s, &joana, &svc, &pro, &cash).await;
    assert_eq!(card(&app, &s, &maria).await["balance"], 360);

    // "Indicada por" no cadastro também vale (na 1ª comanda).
    let lia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Lia Rocha","referred_by_id": maria}),
        )
        .await
        .status(201));
    bill(&app, &s, &lia, &svc, &pro, &cash).await;
    let c = card(&app, &s, &maria).await;
    assert_eq!(c["balance"], 410);
    assert_eq!(c["referrals"].as_array().unwrap().len(), 2);

    // Prêmios e troca: vira crédito da cliente.
    s.post(&app, "/api/loyalty/rewards", json!({"name":"","points":10}))
        .await
        .status(400);
    let rw = s
        .post(
            &app,
            "/api/loyalty/rewards",
            json!({"name":"R$ 20 de crédito","points":300,"credit_cents":2000}),
        )
        .await
        .status(201)
        .clone();
    let c = s
        .post(
            &app,
            &format!("/api/clients/{maria}/loyalty/redeem"),
            json!({"reward_id": sid(&rw)}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["balance"], 110);
    assert_eq!(c["history"][0]["kind"], "redeem");
    assert_eq!(c["history"][0]["reward_name"], "R$ 20 de crédito");
    // Nível não cai com a troca.
    assert_eq!(c["tier"]["name"], "Ouro");
    let credit = q_i64(&pool, &s, &format!("SELECT COALESCE(sum(amount_cents),0)::bigint FROM client_ledger WHERE client_id = '{maria}' AND wallet = 'credit'")).await;
    assert_eq!(credit, 2000);
    let r = s
        .post(
            &app,
            &format!("/api/clients/{maria}/loyalty/redeem"),
            json!({"reward_id": sid(&rw)}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("110 pontos")
    );
    // Prêmio desativado some da cliente.
    s.put(
        &app,
        &format!("/api/loyalty/rewards/{}", sid(&rw)),
        json!({"name":"R$ 20 de crédito","points":300,"credit_cents":2000,"active":false}),
    )
    .await
    .ok();
    assert_eq!(
        card(&app, &s, &maria).await["rewards"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Ajuste manual pede motivo e não deixa negativo.
    s.post(
        &app,
        &format!("/api/clients/{maria}/loyalty/adjust"),
        json!({"points":10,"reason":" "}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &format!("/api/clients/{maria}/loyalty/adjust"),
        json!({"points":-500,"reason":"Erro"}),
    )
    .await
    .status(409);
    let c = s
        .post(
            &app,
            &format!("/api/clients/{maria}/loyalty/adjust"),
            json!({"points":15,"reason":"Aniversário"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["balance"], 125);
    assert_eq!(
        q_i64(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action LIKE 'loyalty.%'"
        )
        .await,
        5
    );

    // Profissional vê o cartão, mas não muda regras nem ajusta.
    let p = app.member(&s, "professional", true).await;
    p.put(&app, "/api/loyalty/settings", cfg(true))
        .await
        .status(403);
    p.post(
        &app,
        &format!("/api/clients/{maria}/loyalty/adjust"),
        json!({"points":15,"reason":"x"}),
    )
    .await
    .status(403);
}
