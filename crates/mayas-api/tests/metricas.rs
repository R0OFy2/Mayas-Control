//! Métricas do negócio no backoffice (seção 4.5, V1.5): MRR, churn,
//! ativação, NPS dos donos e uso por módulo.

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

const STAFF_PW: &str = "senha-da-equipe-2026";

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn sql(pool: &PgPool, s: &Session, q: &str) {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(q.to_owned()))
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

/// Fatura paga há 40 dias na assinatura do salão.
async fn paid(pool: &PgPool, s: &Session) {
    sql(
        pool,
        s,
        &format!(
            "UPDATE subscriptions SET status = 'active', price_cents = 14900 WHERE tenant_id = '{t}';
             INSERT INTO subscription_invoices (tenant_id, id, subscription_id, kind, plan, period_start, period_end, due_on, amount_cents, status, paid_at, method)
             SELECT tenant_id, gen_random_uuid(), id, 'renewal', plan, current_date - 40, current_date - 10, current_date - 40, price_cents, 'paid', now() - interval '40 days', 'pix'
             FROM subscriptions WHERE tenant_id = '{t}'",
            t = s.tenant_id
        ),
    )
    .await;
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn metricas_do_negocio(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let hash = mayas_api::auth::hash_password(STAFF_PW).unwrap();
    mayas_db::repo::ops::upsert_staff(&pool, "ana@mayas.com.br", "Ana", "support", &hash)
        .await
        .unwrap();
    let a = app.signup("mt-a").await;
    let b = app.signup("mt-b").await;
    let c = app.signup("mt-c").await;

    // A e B pagaram; B cancelou neste mês; C está no teste.
    paid(&pool, &a).await;
    paid(&pool, &b).await;
    sql(
        &pool,
        &b,
        &format!("UPDATE subscriptions SET status = 'cancelled', cancelled_at = now() WHERE tenant_id = '{}'", b.tenant_id),
    )
    .await;

    // A ativa: primeiro agendamento e primeira comanda.
    let pro = sid(a
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana"}),
        )
        .await
        .status(201));
    let svc = sid(a
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
        )
        .await
        .status(201));
    let cli = sid(a
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Mariana","phone":"(11) 98765-4321"}),
        )
        .await
        .status(201));
    let tomorrow = (time::OffsetDateTime::now_utc().date() + time::Duration::days(1)).to_string();
    a.post(
        &app,
        "/api/agenda/appointments",
        json!({"client_id": cli, "items":[{"service_id":svc,"professional_id":pro,"date":tomorrow,"start_min":600}]}),
    )
    .await
    .status(201);
    let methods = a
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
    let o = a
        .post(&app, "/api/orders", json!({"client_id": cli, "items":[{"kind":"service","service_id":svc,"professional_id":pro}]}))
        .await
        .status(201)
        .clone();
    a.post(
        &app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":10000}]}),
    )
    .await
    .ok();

    // ---- NPS: só o dono, depois de 14 dias de casa ----
    assert_eq!(a.get(&app, "/api/me/nps").await.ok()["ask"], false);
    for s in [&a, &b, &c] {
        sql(
            &pool,
            s,
            &format!(
                "UPDATE tenants SET created_at = now() - interval '20 days' WHERE id = '{}'",
                s.tenant_id
            ),
        )
        .await;
    }
    assert_eq!(a.get(&app, "/api/me/nps").await.ok()["ask"], true);
    a.post(&app, "/api/me/nps", json!({"score": 11}))
        .await
        .status(400);
    a.post(
        &app,
        "/api/me/nps",
        json!({"score": 9, "comment": "  Ótimo, a agenda ajudou muito. "}),
    )
    .await
    .status(204);
    assert_eq!(a.get(&app, "/api/me/nps").await.ok()["ask"], false);
    a.post(&app, "/api/me/nps", json!({"score": 10}))
        .await
        .status(409);
    // Quem não é dono não é perguntado.
    let gerente = app.member(&a, "manager", false).await;
    assert_eq!(gerente.get(&app, "/api/me/nps").await.ok()["ask"], false);
    gerente
        .post(&app, "/api/me/nps", json!({"score": 10}))
        .await
        .status(403);
    // "Agora não" adia a pergunta.
    assert_eq!(b.get(&app, "/api/me/nps").await.ok()["ask"], true);
    b.post(&app, "/api/me/nps", json!({"score": null}))
        .await
        .status(204);
    assert_eq!(b.get(&app, "/api/me/nps").await.ok()["ask"], false);
    c.post(
        &app,
        "/api/me/nps",
        json!({"score": 3, "comment": "Falta integração"}),
    )
    .await
    .status(204);

    // ---- Backoffice ----
    app.with_cookie(Method::GET, "/api/staff/metrics", "", None)
        .await
        .status(401);
    let r = app
        .with_cookie(
            Method::POST,
            "/api/staff/login",
            "",
            Some(json!({"email": "ana@mayas.com.br", "password": STAFF_PW})),
        )
        .await;
    r.status(200);
    let cookie = r.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let m = app
        .with_cookie(Method::GET, "/api/staff/metrics", &cookie, None)
        .await
        .ok()
        .clone();

    // MRR e churn do mês atual.
    let months = m["months"].as_array().unwrap();
    assert_eq!(months.len(), 12);
    let cur = months.last().unwrap();
    let prev = &months[10];
    assert_eq!(cur["paying"], 1);
    assert_eq!(cur["paying_start"], 2);
    assert_eq!(cur["churned"], 1);
    assert_eq!(cur["churn_bp"], 5000);
    let price = cur["mrr_cents"].as_i64().unwrap();
    assert_eq!(price, 14900);
    assert_eq!(prev["mrr_cents"].as_i64().unwrap(), 2 * price);
    assert_eq!(cur["revenue_churn_bp"], 5000);

    // Ativação por safra.
    let cohorts = m["cohorts"].as_array().unwrap();
    assert_eq!(cohorts.len(), 6);
    let sum = |k: &str| cohorts.iter().map(|c| c[k].as_i64().unwrap()).sum::<i64>();
    assert_eq!(sum("signups"), 3);
    assert_eq!(sum("first_appointment"), 1);
    assert_eq!(sum("first_order"), 1);
    assert_eq!(sum("activated"), 1);
    assert_eq!(sum("paid"), 2);
    let with = cohorts.iter().find(|c| c["signups"] == 3).unwrap();
    assert_eq!(with["activation_bp"], 3333);
    assert_eq!(with["median_days_to_order"], 20);

    // NPS: um promotor e um detrator; o "agora não" não conta.
    assert_eq!(m["nps"]["answers"], 2);
    assert_eq!(m["nps"]["promoters"], 1);
    assert_eq!(m["nps"]["detractors"], 1);
    assert_eq!(m["nps"]["score"], 0);
    let comments = m["nps_comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert!(
        comments
            .iter()
            .any(|x| x["comment"] == "Ótimo, a agenda ajudou muito.")
    );

    // Uso por módulo (30 dias) sobre os salões ativos.
    assert_eq!(m["active_tenants_30d"], 1);
    let module = |k: &str| {
        m["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["module"] == k)
            .unwrap()
            .clone()
    };
    assert_eq!(module("agenda")["tenants"], 1);
    assert_eq!(module("agenda")["adoption_bp"], 10000);
    assert_eq!(module("orders")["events"], 1);
    assert_eq!(module("stock")["tenants"], 0);
    assert_eq!(module("orders")["name"], "Comandas");
}
