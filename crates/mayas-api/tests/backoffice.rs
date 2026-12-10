//! Backoffice da equipe Mayas, feature flags, acesso de suporte e página de
//! status (seção 4.5, PL-05).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

const STAFF_PW: &str = "senha-da-equipe-2026";

async fn staff_login(app: &TestApp, email: &str) -> String {
    let r = app
        .with_cookie(
            Method::POST,
            "/api/staff/login",
            "",
            Some(json!({"email": email, "password": STAFF_PW})),
        )
        .await;
    r.status(200);
    let set = r.headers["set-cookie"].to_str().unwrap().to_owned();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"));
    set.split(';').next().unwrap().to_owned()
}

async fn add_staff(pool: &PgPool, email: &str, role: &str) {
    let hash = mayas_api::auth::hash_password(STAFF_PW).unwrap();
    mayas_db::repo::ops::upsert_staff(pool, email, "Equipe", role, &hash)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn backoffice_completo(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    add_staff(&pool, "ana@mayas.com.br", "admin").await;
    add_staff(&pool, "beto@mayas.com.br", "support").await;
    let s = app.signup("bo-a").await;
    let _outro = app.signup("bo-b").await;

    // Login próprio, separado do app.
    app.with_cookie(
        Method::POST,
        "/api/staff/login",
        "",
        Some(json!({"email":"ana@mayas.com.br","password":"errada-errada"})),
    )
    .await
    .status(400);
    app.with_cookie(Method::GET, "/api/staff/tenants", "", None)
        .await
        .status(401);
    let cookie = format!("mayas_session={}", s.token);
    app.with_cookie(Method::GET, "/api/staff/tenants", &cookie, None)
        .await
        .status(401);
    let admin = staff_login(&app, "ana@mayas.com.br").await;
    let sup = staff_login(&app, "beto@mayas.com.br").await;

    // Salões de todos, só leitura.
    let list = app
        .with_cookie(Method::GET, "/api/staff/tenants", &admin, None)
        .await
        .ok()
        .clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
    let list = app
        .with_cookie(Method::GET, "/api/staff/tenants?q=bo-a", &admin, None)
        .await
        .ok()
        .clone();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["plan"], "equipe");
    assert_eq!(list[0]["status"], "trial");
    let tid = s.tenant_id.clone();
    let ov = app
        .with_cookie(Method::GET, "/api/staff/overview", &admin, None)
        .await
        .ok()
        .clone();
    assert_eq!(ov["overview"]["tenants"], 2);
    assert_eq!(ov["overview"]["trial"], 2);
    let d = app
        .with_cookie(
            Method::GET,
            &format!("/api/staff/tenants/{tid}"),
            &sup,
            None,
        )
        .await
        .ok()
        .clone();
    assert!(d["support_until"].is_null());
    assert_eq!(d["usage"]["users"], 1);
    // A leitura entre salões não escreve.
    {
        let mut r = mayas_db::StaffRead::begin(&pool).await.unwrap();
        let w = sqlx::query("UPDATE tenants SET name = 'x'")
            .execute(r.conn())
            .await;
        assert!(w.is_err(), "transação do backoffice é somente leitura");
    }

    // Feature flags: plano, ajuste por salão e só o admin altera.
    app.with_cookie(
        Method::POST,
        "/api/staff/flags",
        &sup,
        Some(json!({"key":"agenda.nova"})),
    )
    .await
    .status(403);
    app.with_cookie(
        Method::POST,
        "/api/staff/flags",
        &admin,
        Some(json!({"key":"Agenda Nova"})),
    )
    .await
    .status(400);
    app.with_cookie(
        Method::POST,
        "/api/staff/flags",
        &admin,
        Some(json!({"key":"agenda.nova","description":"Nova agenda","plans":["salao"]})),
    )
    .await
    .ok();
    let me = s.get(&app, "/api/auth/me").await.ok().clone();
    assert_eq!(me["features"], json!([]));
    s.put(&app, "/api/subscription/plan", json!({"plan":"salao"}))
        .await
        .ok();
    let me = s.get(&app, "/api/auth/me").await.ok().clone();
    assert_eq!(
        me["features"],
        json!(["agenda.nova"]),
        "liberada pelo plano"
    );
    app.with_cookie(
        Method::PUT,
        &format!("/api/staff/tenants/{tid}/flags/agenda.nova"),
        &admin,
        Some(json!({"enabled": false})),
    )
    .await
    .status(204);
    let me = s.get(&app, "/api/auth/me").await.ok().clone();
    assert_eq!(me["features"], json!([]), "ajuste do salão vence");
    let d = app
        .with_cookie(
            Method::GET,
            &format!("/api/staff/tenants/{tid}"),
            &admin,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["flags"][0]["tenant_override"], false);
    assert_eq!(d["flags"][0]["on"], false);

    // Suporte: só com autorização do dono.
    app.with_cookie(
        Method::POST,
        &format!("/api/staff/tenants/{tid}/support-session"),
        &sup,
        None,
    )
    .await
    .status(409);
    s.post(&app, "/api/support-access", json!({"hours": 5}))
        .await
        .status(400);
    let g = s
        .post(
            &app,
            "/api/support-access",
            json!({"hours": 24, "note":"Ajuda com comissões"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(g["grants"].as_array().unwrap().len(), 1);
    let r = app
        .with_cookie(
            Method::POST,
            &format!("/api/staff/tenants/{tid}/support-session"),
            &sup,
            None,
        )
        .await;
    r.status(204);
    let token = r.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()["mayas_session=".len()..]
        .to_owned();
    let me = app
        .call(Method::GET, "/api/auth/me", Some(&token), None)
        .await
        .ok()
        .clone();
    assert_eq!(me["support_staff"], "Equipe");
    assert_eq!(me["is_owner"], false);
    app.call(Method::GET, "/api/subscription", Some(&token), None)
        .await
        .status(403);
    app.call(Method::GET, "/api/support-access", Some(&token), None)
        .await
        .status(403);
    app.call(
        Method::POST,
        "/api/clients",
        Some(&token),
        Some(json!({"full_name":"Pelo suporte"})),
    )
    .await
    .status(201);
    let audit = s.get(&app, "/api/audit").await.ok().clone();
    let text = audit.to_string();
    assert!(text.contains("support.session_started"));
    assert!(
        text.contains("\"staff_name\":\"Equipe\""),
        "o dono vê quem do suporte entrou"
    );
    {
        let tenant: uuid::Uuid = tid.parse().unwrap();
        let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
            .await
            .unwrap();
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE action = 'client.created' AND staff_id IS NOT NULL")
            .fetch_one(tx.conn())
            .await
            .unwrap();
        assert_eq!(n, 1, "ação do suporte fica marcada na auditoria");
        tx.commit().await.unwrap();
    }
    // Dono retira: sessão de suporte cai na hora.
    s.delete(&app, "/api/support-access").await.ok();
    app.call(Method::GET, "/api/auth/me", Some(&token), None)
        .await
        .status(401);
    app.with_cookie(
        Method::POST,
        &format!("/api/staff/tenants/{tid}/support-session"),
        &sup,
        None,
    )
    .await
    .status(409);
    let log = app
        .with_cookie(Method::GET, "/api/staff/log", &admin, None)
        .await
        .ok()
        .clone();
    assert!(log.to_string().contains("support.session_started"));

    // Página de status.
    let st = app
        .call(Method::GET, "/api/public/status", None, None)
        .await
        .ok()
        .clone();
    assert_eq!(st["overall"], "operational");
    assert_eq!(st["components"].as_array().unwrap().len(), 5);
    app.with_cookie(
        Method::POST,
        "/api/staff/incidents",
        &sup,
        Some(json!({"title":"","impact":"major","status":"investigating","components":["messages"],"message":"x"})),
    )
    .await
    .status(400);
    let inc = app
        .with_cookie(
            Method::POST,
            "/api/staff/incidents",
            &sup,
            Some(json!({"title":"WhatsApp com atraso","impact":"major","status":"investigating","components":["messages"],"message":"Mensagens saindo com atraso."})),
        )
        .await
        .ok()
        .clone();
    let iid = inc[0]["id"].as_str().unwrap().to_owned();
    let st = app
        .call(Method::GET, "/api/public/status", None, None)
        .await
        .ok()
        .clone();
    assert_eq!(st["overall"], "outage");
    let comp = |st: &Value, k: &str| {
        st["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == k)
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(comp(&st, "messages"), "outage");
    assert_eq!(comp(&st, "app"), "operational");
    assert_eq!(
        st["active"][0]["updates"][0]["message"],
        "Mensagens saindo com atraso."
    );
    app.with_cookie(
        Method::POST,
        &format!("/api/staff/incidents/{iid}/updates"),
        &sup,
        Some(json!({"status":"resolved","message":"Normalizado."})),
    )
    .await
    .ok();
    let st = app
        .call(Method::GET, "/api/public/status", None, None)
        .await
        .ok()
        .clone();
    assert_eq!(st["overall"], "operational");
    assert!(st["active"].as_array().unwrap().is_empty());
    assert_eq!(st["history"][0]["updates"].as_array().unwrap().len(), 2);

    // Equipe: só admin; desativar derruba a sessão.
    app.with_cookie(Method::GET, "/api/staff/team", &sup, None)
        .await
        .status(403);
    app.with_cookie(
        Method::POST,
        "/api/staff/team",
        &admin,
        Some(json!({"email":"caio@mayas.com.br","full_name":"Caio","role":"support","password":"curta"})),
    )
    .await
    .status(400);
    let team = app
        .with_cookie(Method::GET, "/api/staff/team", &admin, None)
        .await
        .ok()
        .clone();
    let beto = team
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["email"] == "beto@mayas.com.br")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    app.with_cookie(
        Method::PUT,
        &format!("/api/staff/team/{beto}/active"),
        &admin,
        Some(json!({"active": false})),
    )
    .await
    .ok();
    app.with_cookie(Method::GET, "/api/staff/me", &sup, None)
        .await
        .status(401);
    app.with_cookie(Method::POST, "/api/staff/logout", &admin, None)
        .await
        .status(204);
    app.with_cookie(Method::GET, "/api/staff/me", &admin, None)
        .await
        .status(401);
}
