//! Integrações (PL-02) e exportação total (PL-03).

mod common;

use std::io::Read;
use std::sync::Arc;

use axum::http::Method;
use common::*;
use mayas_api::integrations::webhooks::{self, RecordingSender};
use serde_json::{Value, json};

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

async fn scalar(pool: &PgPool, s: &Session, q: &str) -> i64 {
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

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn chaves_de_api(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("int-a").await;
    let mgr = app.member(&s, "manager", false).await;
    mgr.get(&app, "/api/integrations").await.status(403);
    mgr.post(
        &app,
        "/api/integrations/keys",
        json!({"name":"x","preset":"full"}),
    )
    .await
    .status(403);
    s.post(
        &app,
        "/api/integrations/keys",
        json!({"name":" ","preset":"full"}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/integrations/keys",
        json!({"name":"x","preset":"tudo"}),
    )
    .await
    .status(400);

    // Somente leitura: lê, não escreve, não mexe na conta.
    let r = s
        .post(
            &app,
            "/api/integrations/keys",
            json!({"name":"Planilha","preset":"read_only"}),
        )
        .await;
    let ro = r.status(201)["token"].as_str().unwrap().to_owned();
    assert!(ro.starts_with("mk_"));
    let created = r.body["key"].clone();
    assert!(ro.starts_with(created["hint"].as_str().unwrap()));
    assert!(
        !created.to_string().contains(&ro),
        "o token não volta na lista"
    );
    s.post(&app, "/api/clients", json!({"full_name":"Bia Souza"}))
        .await
        .status(201);
    let r = app.call(Method::GET, "/api/clients", Some(&ro), None).await;
    assert_eq!(r.status(200).as_array().unwrap().len(), 1);
    app.call(
        Method::POST,
        "/api/clients",
        Some(&ro),
        Some(json!({"full_name":"Não"})),
    )
    .await
    .status(403);
    app.call(Method::GET, "/api/auth/me", Some(&ro), None)
        .await
        .status(403);
    app.call(Method::GET, "/api/subscription", Some(&ro), None)
        .await
        .status(403);
    app.call(Method::GET, "/api/integrations", Some(&ro), None)
        .await
        .status(403);
    app.call(Method::GET, "/api/clients", Some("mk_inexistente"), None)
        .await
        .status(401);

    // Agenda e clientes: cria cliente, fica na auditoria com a chave.
    let bk = s
        .post(
            &app,
            "/api/integrations/keys",
            json!({"name":"Site","preset":"booking"}),
        )
        .await
        .status(201)["token"]
        .as_str()
        .unwrap()
        .to_owned();
    app.call(
        Method::POST,
        "/api/clients",
        Some(&bk),
        Some(json!({"full_name":"Pela API"})),
    )
    .await
    .status(201);
    app.call(Method::GET, "/api/finance/entries", Some(&bk), None)
        .await
        .status(403);
    assert_eq!(
        scalar(&pool, &s, "SELECT count(*) FROM audit_events WHERE action = 'client.created' AND api_key_id IS NOT NULL").await,
        1
    );
    let audit = s
        .get(&app, "/api/audit?entity_type=client")
        .await
        .ok()
        .clone();
    assert!(
        audit.to_string().contains("Site"),
        "auditoria mostra a chave: {audit}"
    );

    // Chave criada por quem não pode mais do que a chave pede: corta.
    let v = s.get(&app, "/api/integrations").await.ok().clone();
    assert_eq!(v["keys"].as_array().unwrap().len(), 2);
    assert!(v["keys"][0]["last_used_at"].is_string());
    assert!(v["events"].as_array().unwrap().len() > 10);

    // Revogar corta na hora.
    let id = created["id"].as_str().unwrap();
    s.delete(&app, &format!("/api/integrations/keys/{id}"))
        .await
        .ok();
    app.call(Method::GET, "/api/clients", Some(&ro), None)
        .await
        .status(401);
    s.delete(&app, &format!("/api/integrations/keys/{id}"))
        .await
        .status(404);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn webhooks_assinados(pool: PgPool) {
    let rec = RecordingSender::new(204);
    let mut state = mayas_api::AppState::new(
        pool.clone(),
        "test",
        mayas_api::ApiConfig {
            cookie_secure: false,
            ..mayas_api::ApiConfig::default()
        },
    );
    state.webhooks = rec.clone();
    let app = TestApp::with_state(state);
    let s = app.signup("wh-a").await;
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();

    for bad in [
        "http://exemplo.com/x",
        "https://localhost/x",
        "https://10.1.1.1/x",
    ] {
        s.post(
            &app,
            "/api/integrations/webhooks",
            json!({"url": bad, "events":["client.created"]}),
        )
        .await
        .status(400);
    }
    s.post(
        &app,
        "/api/integrations/webhooks",
        json!({"url":"https://hooks.exemplo.com.br/a","events":[]}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/integrations/webhooks",
        json!({"url":"https://hooks.exemplo.com.br/a","events":["subscription.plan"]}),
    )
    .await
    .status(400);
    let r = s
        .post(
            &app,
            "/api/integrations/webhooks",
            json!({"url":"https://hooks.exemplo.com.br/a","description":"CRM","events":["client.created","client.created"]}),
        )
        .await;
    let ep = r.status(201)["endpoint"].clone();
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("whsec_"));
    assert_eq!(ep["events"], json!(["client.created"]));
    assert!(ep.get("secret").is_none());
    let ep_id = ep["id"].as_str().unwrap().to_owned();

    // Evento assinado vira entrega; o resto não.
    s.post(&app, "/api/clients", json!({"full_name":"Carla Dias"}))
        .await
        .status(201);
    s.post(
        &app,
        "/api/catalog/services",
        json!({"name":"Corte","duration_min":30,"price_cents":5000}),
    )
    .await
    .status(201);
    let n = webhooks::deliver(&pool, tenant, rec.as_ref())
        .await
        .unwrap();
    assert_eq!(n, 1);
    {
        let sent = rec.sent.lock().unwrap();
        let (url, body, headers) = &sent[0];
        assert_eq!(url, "https://hooks.exemplo.com.br/a");
        let v: Value = serde_json::from_str(body).unwrap();
        assert_eq!(v["type"], "client.created");
        assert_eq!(v["data"]["full_name"], "Carla Dias");
        let sig = &headers
            .iter()
            .find(|(k, _)| *k == "mayas-signature")
            .unwrap()
            .1;
        let t: i64 = sig.split(',').next().unwrap()[2..].parse().unwrap();
        assert_eq!(sig, &webhooks::sign(&secret, t, body), "assinatura confere");
        assert!(
            headers
                .iter()
                .any(|(k, v)| *k == "mayas-event" && v == "client.created")
        );
    }
    let d = s
        .get(
            &app,
            &format!("/api/integrations/deliveries?endpoint_id={ep_id}"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d[0]["status"], "delivered");
    assert_eq!(d[0]["response_code"], 204);
    assert_eq!(d[0]["attempts"], 1);

    // Falhou: volta para a fila com espera; esgotou: falha e avisa.
    rec.set_status(500);
    s.post(&app, "/api/clients", json!({"full_name":"Dora Lima"}))
        .await
        .status(201);
    webhooks::deliver(&pool, tenant, rec.as_ref())
        .await
        .unwrap();
    let d = s
        .get(&app, "/api/integrations/deliveries?status=pending")
        .await
        .ok()
        .clone();
    assert_eq!(d[0]["attempts"], 1);
    assert_eq!(d[0]["last_error"], "Respondeu 500");
    let did = d[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        webhooks::deliver(&pool, tenant, rec.as_ref())
            .await
            .unwrap(),
        0,
        "espera antes de tentar de novo"
    );
    s.post(
        &app,
        &format!("/api/integrations/deliveries/{did}/retry"),
        json!({}),
    )
    .await
    .status(409);
    sql(
        &pool,
        &s,
        &format!(
            "UPDATE webhook_deliveries SET attempts = 6, next_attempt_at = now() WHERE id = '{did}'"
        ),
    )
    .await;
    rec.set_status(0);
    webhooks::deliver(&pool, tenant, rec.as_ref())
        .await
        .unwrap();
    let d = s
        .get(&app, "/api/integrations/deliveries?status=failed")
        .await
        .ok()
        .clone();
    assert_eq!(d[0]["attempts"], 7);
    assert_eq!(d[0]["last_error"], "Não foi possível conectar");
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(n.to_string().contains("Webhook com falha"), "{n}");
    // Reenvio manual.
    s.post(
        &app,
        &format!("/api/integrations/deliveries/{did}/retry"),
        json!({}),
    )
    .await
    .status(204);
    rec.set_status(200);
    assert_eq!(
        webhooks::deliver(&pool, tenant, rec.as_ref())
            .await
            .unwrap(),
        1
    );

    // Teste "ping" pela tela.
    let d = s
        .post(
            &app,
            &format!("/api/integrations/webhooks/{ep_id}/test"),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["event"], "ping");
    assert_eq!(d["status"], "delivered");

    // Trocar o segredo: o novo passa a assinar.
    let old = secret.clone();
    let r = s
        .post(
            &app,
            &format!("/api/integrations/webhooks/{ep_id}/secret"),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_ne!(r["secret"], old);
    let shown = s
        .get(&app, &format!("/api/integrations/webhooks/{ep_id}/secret"))
        .await
        .ok()
        .clone();
    assert_eq!(shown["secret"], r["secret"]);

    // Dez falhas definitivas seguidas desligam o destino.
    rec.set_status(500);
    sql(
        &pool,
        &s,
        &format!(
            "INSERT INTO webhook_deliveries (tenant_id, id, endpoint_id, event, payload, status, attempts, created_at)
             SELECT tenant_id, gen_random_uuid(), id, 'client.created', '{{}}', 'failed', 7, now() + (g || ' seconds')::interval
               FROM webhook_endpoints, generate_series(1, 9) g WHERE id = '{ep_id}';"
        ),
    )
    .await;
    s.post(&app, "/api/clients", json!({"full_name":"Eva Rocha"}))
        .await
        .status(201);
    sql(&pool, &s, "UPDATE webhook_deliveries SET attempts = 6, created_at = now() + interval '1 minute' WHERE status = 'pending'").await;
    webhooks::deliver(&pool, tenant, rec.as_ref())
        .await
        .unwrap();
    let v = s.get(&app, "/api/integrations").await.ok().clone();
    assert_eq!(v["endpoints"][0]["active"], false);
    assert!(
        v["endpoints"][0]["disabled_reason"]
            .as_str()
            .unwrap()
            .contains("10")
    );
    s.post(
        &app,
        &format!("/api/integrations/webhooks/{ep_id}/test"),
        json!({}),
    )
    .await
    .status(409);
    // Desligado não gera entrega nova; ligar de novo limpa o motivo.
    let before = scalar(&pool, &s, "SELECT count(*) FROM webhook_deliveries").await;
    s.post(&app, "/api/clients", json!({"full_name":"Fê"}))
        .await
        .status(201);
    assert_eq!(
        scalar(&pool, &s, "SELECT count(*) FROM webhook_deliveries").await,
        before
    );
    let e = s
        .put(
            &app,
            &format!("/api/integrations/webhooks/{ep_id}"),
            json!({"url":"https://hooks.exemplo.com.br/b","events":["client.created","order.billed"],"active":true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(e["active"], true);
    assert!(e["disabled_reason"].is_null());
    s.delete(&app, &format!("/api/integrations/webhooks/{ep_id}"))
        .await
        .status(204);
    assert_eq!(
        scalar(&pool, &s, "SELECT count(*) FROM webhook_deliveries").await,
        0
    );
    let audit = s
        .get(&app, "/api/audit?entity_type=webhook")
        .await
        .ok()
        .clone();
    assert!(audit.to_string().contains("webhook.secret_viewed"));
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn exportacao_total(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("exp-a").await;
    let outro = app.signup("exp-b").await;
    s.post(&app, "/api/clients", json!({"full_name":"Gabi; \"Aspas\""}))
        .await
        .status(201);
    outro
        .post(&app, "/api/clients", json!({"full_name":"De outro salão"}))
        .await
        .status(201);
    let mgr = app.member(&s, "manager", false).await;
    let (st, _, _) = app
        .bytes(Method::POST, "/api/integrations/export", &mgr.token)
        .await;
    assert_eq!(st, 403);

    let (st, h, bytes) = app
        .bytes(Method::POST, "/api/integrations/export", &s.token)
        .await;
    assert_eq!(st, 200);
    assert_eq!(h["content-type"], "application/zip");
    assert!(h["content-disposition"].to_str().unwrap().contains(".zip"));
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    for t in [
        "clients.csv",
        "appointments.csv",
        "orders.csv",
        "transactions.csv",
        "users.csv",
        "LEIA-ME.txt",
    ] {
        assert!(names.contains(&t.to_owned()), "{t} em {names:?}");
    }
    for t in [
        "tenant_directory.csv",
        "sessions.csv",
        "login_index.csv",
        "api_key_directory.csv",
    ] {
        assert!(!names.contains(&t.to_owned()), "tabela global {t} não sai");
    }
    let mut clients = String::new();
    zip.by_name("clients.csv")
        .unwrap()
        .read_to_string(&mut clients)
        .unwrap();
    assert!(clients.starts_with('\u{feff}'));
    assert!(clients.contains("\"Gabi; \"\"Aspas\"\"\""), "{clients}");
    assert!(!clients.contains("De outro salão"));
    let mut users = String::new();
    zip.by_name("users.csv")
        .unwrap()
        .read_to_string(&mut users)
        .unwrap();
    assert!(!users.contains("password_hash") && !users.contains("$argon2"));

    let v = s.get(&app, "/api/integrations").await.ok().clone();
    assert_eq!(v["exports"].as_array().unwrap().len(), 1);
    assert!(v["exports"][0]["rows"].as_i64().unwrap() > 0);
    let audit = s.get(&app, "/api/audit").await.ok().clone();
    assert!(audit.to_string().contains("data.exported"));
    let _ = Arc::new(());
}
