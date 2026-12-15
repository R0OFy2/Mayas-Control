//! Planos de assinatura recorrente para clientes (PC-04).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn sql(pool: &PgPool, s: &Session, q: &str, id: &str) {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(q.to_owned()))
        .bind(id.parse::<uuid::Uuid>().unwrap())
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn scalar(pool: &PgPool, s: &Session, q: &str) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(q.to_owned()))
        .fetch_one(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    n
}

fn token(link: &str) -> String {
    link.rsplit('/').next().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn plano_cobranca_e_uso(pool: PgPool) {
    let state = mayas_api::AppState::new(
        pool.clone(),
        "test",
        mayas_api::ApiConfig {
            cookie_secure: false,
            ..mayas_api::ApiConfig::default()
        },
    );
    let app = TestApp::with_state(state.clone());
    let s = app.signup("as-a").await;
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":false,"backdate_days":0,"lock_checked":true,"multiple_cash":true,"blind_close":true,"pix_key":"pix@salao.com.br"}))
        .await
        .ok();
    let escova = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Escova","duration_min":45,"price_cents":6000,"commission_bp":4000}),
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
    let bia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Beatriz Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));

    // Plano: validação, permissão e criação.
    let r = s
        .post(
            &app,
            "/api/membership-plans",
            json!({"name":"Vazio","price_cents":1000,"items":[]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "items");
    let pro = app.member(&s, "professional", true).await;
    pro.post(
        &app,
        "/api/membership-plans",
        json!({"name":"X","price_cents":1000,"items":[{"service_id":escova,"qty":1}]}),
    )
    .await
    .status(403);
    let plan = s
        .post(
            &app,
            "/api/membership-plans",
            json!({"name":"Escova semanal","price_cents":16000,"items":[{"service_id":escova,"qty":4}],
                   "service_discount_bp":1000}),
        )
        .await
        .status(201)
        .clone();
    let plan_id = sid(&plan);

    // Venda por Pix: fica pendente até pagar e manda o link.
    let sold = s
        .post(
            &app,
            "/api/memberships",
            json!({"client_id":bia,"plan_id":plan_id,"method":"pix"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(sold["status"], "pending");
    assert_eq!(sold["open_invoice"]["amount_cents"], 16000);
    let mid = sid(&sold);
    let tk = token(sold["link"].as_str().unwrap());
    // Mesmo plano de novo para a mesma cliente: recusa.
    s.post(
        &app,
        "/api/memberships",
        json!({"client_id":bia,"plan_id":plan_id,"method":"pix"}),
    )
    .await
    .status(409);
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM outbound_messages WHERE kind = 'membership'"
        )
        .await,
        1
    );
    let p = app
        .call(
            Method::GET,
            &format!("/api/public/membership/{tk}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(p["plan"], "Escova semanal");
    assert!(
        p["open_invoice"]["pix_payload"]
            .as_str()
            .unwrap()
            .starts_with("000201")
    );
    app.call(
        Method::GET,
        "/api/public/membership/token-invalido",
        None,
        None,
    )
    .await
    .status(404);
    let r = app
        .call(
            Method::POST,
            &format!("/api/public/membership/{tk}"),
            None,
            Some(json!({"action":"simulate_pix"})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["status"], "active");
    assert!(r["open_invoice"].is_null());
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM transactions t JOIN finance_categories c ON c.id = t.category_id
             WHERE c.system_key = 'memberships' AND t.gross_cents = 16000"
        )
        .await,
        1
    );

    // Uso na comanda: sessão sem cobrança, até 4 por mês; desconto nos demais.
    let o = s
        .post(&app, "/api/orders", json!({"client_id": bia}))
        .await
        .status(201)
        .clone();
    let oid = sid(&o);
    let day = json!([{"start":480,"end":1200}]);
    let owner = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":{"days":[day, day, day, day, day, day, day]}}),
        )
        .await
        .status(201));
    let line = |m: bool, svc: &str| {
        let mut v = json!({"kind":"service","service_id":svc,"professional_id":owner});
        if m {
            v["membership_id"] = json!(mid);
        }
        v
    };
    let d = s
        .post(
            &app,
            &format!("/api/orders/{oid}/items"),
            line(true, &escova),
        )
        .await
        .status(201)
        .clone();
    let it = &d["items"][0];
    assert_eq!(it["unit_price_cents"], 0);
    assert_eq!(it["membership_id"], json!(mid));
    assert!(
        it["description"]
            .as_str()
            .unwrap()
            .contains("Assinatura Escova semanal")
    );
    for _ in 0..3 {
        s.post(
            &app,
            &format!("/api/orders/{oid}/items"),
            line(true, &escova),
        )
        .await
        .status(201);
    }
    let r = s
        .post(
            &app,
            &format!("/api/orders/{oid}/items"),
            line(true, &escova),
        )
        .await;
    assert!(
        r.status(400)["message"]
            .as_str()
            .unwrap()
            .contains("já foram usadas")
    );
    // Serviço fora do plano não usa a assinatura.
    let r = s
        .post(
            &app,
            &format!("/api/orders/{oid}/items"),
            line(true, &corte),
        )
        .await;
    assert!(
        r.status(400)["message"]
            .as_str()
            .unwrap()
            .contains("não faz parte")
    );
    let d = s
        .post(
            &app,
            &format!("/api/orders/{oid}/items"),
            line(false, &corte),
        )
        .await
        .status(201)
        .clone();
    let c = d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["service_id"] == json!(corte))
        .unwrap()
        .clone();
    assert_eq!(c["discount_cents"], 1000);
    // Tirar uma sessão libera o saldo.
    let first = sid(&d["items"][0]);
    s.delete(&app, &format!("/api/orders/{oid}/items/{first}"))
        .await
        .ok();
    s.post(
        &app,
        &format!("/api/orders/{oid}/items"),
        line(true, &escova),
    )
    .await
    .status(201);
    // Faturar: R$ 90 (corte com 10%); comissão das sessões sobre R$ 40 cada.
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
    let b = s
        .post(
            &app,
            &format!("/api/orders/{oid}/bill"),
            json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":9000}]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b["total_cents"], 9000);
    let bases: Vec<i64> = b["commissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "service")
        .map(|c| c["base_cents"].as_i64().unwrap())
        .collect();
    assert_eq!(
        bases.iter().filter(|x| **x == 4000).count(),
        4,
        "{}",
        b["commissions"]
    );

    // Renovação: período acabou, nova mensalidade por Pix.
    sql(
        &pool,
        &s,
        "UPDATE memberships SET period_to = current_date - 1, period_from = current_date - 31 WHERE id = $1",
        &mid,
    )
    .await;
    sql(
        &pool,
        &s,
        "UPDATE membership_invoices SET period_from = current_date - 31, period_to = current_date - 1 WHERE membership_id = $1",
        &mid,
    )
    .await;
    sql(
        &pool,
        &s,
        "UPDATE membership_uses SET period_from = current_date - 31 WHERE membership_id = $1",
        &mid,
    )
    .await;
    mayas_api::jobs::memberships_all(&state).await.unwrap();
    let m = s
        .get(&app, &format!("/api/memberships/{mid}"))
        .await
        .ok()
        .clone();
    assert_eq!(m["invoices"].as_array().unwrap().len(), 2);
    assert_eq!(m["open_invoice"]["method"], "pix");
    assert_eq!(m["status"], "active", "dentro da tolerância");
    assert_eq!(m["usage"][0]["used"], 0, "o mês novo zera o uso");

    // Atraso de 5 dias: suspende o uso.
    sql(
        &pool,
        &s,
        "UPDATE membership_invoices SET period_from = current_date - 5 WHERE membership_id = $1 AND status = 'pending'",
        &mid,
    )
    .await;
    mayas_api::jobs::memberships_all(&state).await.unwrap();
    let m = s
        .get(&app, &format!("/api/memberships/{mid}"))
        .await
        .ok()
        .clone();
    assert_eq!(m["status"], "past_due");
    let o2 = sid(s
        .post(&app, "/api/orders", json!({"client_id": bia}))
        .await
        .status(201));
    let r = s
        .post(
            &app,
            &format!("/api/orders/{o2}/items"),
            line(true, &escova),
        )
        .await;
    assert!(
        r.status(400)["message"]
            .as_str()
            .unwrap()
            .contains("atraso")
    );
    // Pagar regulariza.
    app.call(
        Method::POST,
        &format!("/api/public/membership/{tk}"),
        None,
        Some(json!({"action":"simulate_pix"})),
    )
    .await
    .ok();
    let m = s
        .get(&app, &format!("/api/memberships/{mid}"))
        .await
        .ok()
        .clone();
    assert_eq!(m["status"], "active");

    // Cartão: recusa entra na régua; cartão bom paga.
    let carla = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Carla Lima","phone":"(11) 97777-6666"}),
        )
        .await
        .status(201));
    let sold = s
        .post(
            &app,
            "/api/memberships",
            json!({"client_id":carla,"plan_id":plan_id,"method":"card"}),
        )
        .await
        .status(201)
        .clone();
    let cid = sid(&sold);
    let tk2 = token(sold["link"].as_str().unwrap());
    let r = app
        .call(
            Method::POST,
            &format!("/api/public/membership/{tk2}"),
            None,
            Some(json!({"action":"card","decline":true})),
        )
        .await
        .ok()
        .clone();
    assert!(r["message"].as_str().unwrap().contains("recusada"));
    assert_eq!(r["status"], "pending");
    assert_eq!(r["card_last4"], "0002");
    let m = s
        .get(&app, &format!("/api/memberships/{cid}"))
        .await
        .ok()
        .clone();
    assert_eq!(m["open_invoice"]["attempts"], 1);
    assert!(m["open_invoice"]["next_attempt_at"].is_string());
    let r = app
        .call(
            Method::POST,
            &format!("/api/public/membership/{tk2}"),
            None,
            Some(json!({"action":"card"})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["status"], "active");
    assert_eq!(r["card_last4"], "4242");

    // Cancelar no fim do período, desfazer e cancelar de novo.
    let r = s
        .post(
            &app,
            &format!("/api/memberships/{cid}/cancel"),
            json!({"reason":"Mudou de cidade"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["cancel_at_period_end"], true);
    assert_eq!(r["status"], "active");
    s.post(&app, &format!("/api/memberships/{cid}/resume"), json!({}))
        .await
        .ok();
    s.post(
        &app,
        &format!("/api/memberships/{cid}/cancel"),
        json!({"reason":"Mudou de cidade"}),
    )
    .await
    .ok();
    sql(
        &pool,
        &s,
        "UPDATE memberships SET period_to = current_date - 1 WHERE id = $1",
        &cid,
    )
    .await;
    mayas_api::jobs::memberships_all(&state).await.unwrap();
    let m = s
        .get(&app, &format!("/api/memberships/{cid}"))
        .await
        .ok()
        .clone();
    assert_eq!(m["status"], "cancelled");
    assert_eq!(m["invoices"].as_array().unwrap().len(), 1, "não renova");

    // Atraso de mais de 15 dias cancela.
    sql(
        &pool,
        &s,
        "UPDATE memberships SET period_to = current_date - 1 WHERE id = $1",
        &mid,
    )
    .await;
    mayas_api::jobs::memberships_all(&state).await.unwrap();
    sql(
        &pool,
        &s,
        "UPDATE membership_invoices SET period_from = current_date - 16 WHERE membership_id = $1 AND status = 'pending'",
        &mid,
    )
    .await;
    mayas_api::jobs::memberships_all(&state).await.unwrap();
    let l = s.get(&app, "/api/memberships").await.ok().clone();
    let b = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == json!(mid))
        .unwrap()
        .clone();
    assert_eq!(b["status"], "cancelled");
    assert_eq!(b["cancel_reason"], "Cancelada por falta de pagamento");
    assert_eq!(l["numbers"]["active"], 0);
}
