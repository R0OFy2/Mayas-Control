//! Suporte com IA (PL-06): assistente que lê a tela e o resumo da conta,
//! passagem para a equipe Mayas em um clique e resposta pelo backoffice.

mod common;

use std::sync::Arc;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

const STAFF_PW: &str = "senha-da-equipe-2026";

async fn count(pool: &PgPool, s: &Session, q: &str) -> i64 {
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

fn msgs(v: &Value) -> Vec<Value> {
    v["messages"].as_array().unwrap().clone()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn assistente_e_equipe(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("sp-a").await;
    let other = app.signup("sp-b").await;

    // Ao abrir: saudação com o nome da tela, sem conversa ainda.
    let v = s.get(&app, "/api/support?page=/agenda").await.ok().clone();
    assert!(v["conversation"].is_null());
    assert!(v["greeting"].as_str().unwrap().contains("Agenda"));
    assert_eq!(v["simulated"], true);

    // Pergunta: o assistente responde pela base e pelas dicas da conta.
    s.post(
        &app,
        "/api/support/messages",
        json!({"body":"   ","page":"/agenda"}),
    )
    .await
    .status(400);
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"Como faço o fechamento de comissão?","page":"/agenda?q=Mariana%20Souza"}),
        )
        .await
        .ok()
        .clone();
    let m = msgs(&v);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["author"], "user");
    assert_eq!(m[1]["author"], "assistant");
    assert!(m[1]["body"].as_str().unwrap().contains("fechamento"));
    assert_eq!(m[1]["links"][0]["href"], "/comissoes");
    let conv = v["conversation"].clone();
    assert_eq!(conv["status"], "bot");
    // Só o caminho da tela: a busca (que pode ter nome de cliente) fica de fora.
    assert_eq!(conv["page"], "/agenda");
    assert_eq!(conv["context"]["page_name"], "Agenda");
    assert!(!conv["context"].to_string().contains("Mariana"));
    // No cadastro a dona já vira profissional; serviços ainda não há.
    assert_eq!(conv["context"]["professionals"], 1);
    assert_eq!(conv["context"]["services"], 0);

    // Dica da conta: sem serviços, o assistente avisa antes.
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"como agendar uma cliente?","page":"/agenda"}),
        )
        .await
        .ok()
        .clone();
    let last = msgs(&v).last().unwrap().clone();
    assert!(
        last["body"]
            .as_str()
            .unwrap()
            .contains("falta cadastrar os serviços")
    );

    // Não entendeu: oferece falar com uma pessoa.
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"qual a previsão do tempo em Campinas amanhã","page":"/agenda"}),
        )
        .await
        .ok()
        .clone();
    let last = msgs(&v).last().unwrap().clone();
    assert!(
        last["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["href"] == "#handoff")
    );

    // Um clique: passa para a equipe, com a tela daquele momento.
    let v = s
        .post(&app, "/api/support/handoff", json!({"page":"/marketing"}))
        .await
        .ok()
        .clone();
    assert_eq!(v["conversation"]["status"], "waiting");
    assert_eq!(v["conversation"]["page"], "/marketing");
    assert_eq!(msgs(&v).last().unwrap()["author"], "system");
    assert!(
        msgs(&v).last().unwrap()["body"]
            .as_str()
            .unwrap()
            .contains("segunda a sábado")
    );
    assert_eq!(
        count(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action = 'support.handoff'"
        )
        .await,
        1
    );
    // Depois disso o assistente não responde mais: a mensagem vai para a fila.
    let n = msgs(&v).len();
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"Minhas mensagens de lembrete não chegam","page":"/marketing"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(msgs(&v).len(), n + 1);
    // Outro salão não vê nada.
    assert!(other.get(&app, "/api/support").await.ok()["conversation"].is_null());

    // ---- Equipe Mayas ----
    let hash = mayas_api::auth::hash_password(STAFF_PW).unwrap();
    mayas_db::repo::ops::upsert_staff(&pool, "bia@mayas.com.br", "Bia Lopes", "support", &hash)
        .await
        .unwrap();
    app.with_cookie(Method::GET, "/api/staff/support", "", None)
        .await
        .status(401);
    let r = app
        .with_cookie(
            Method::POST,
            "/api/staff/login",
            "",
            Some(json!({"email":"bia@mayas.com.br","password":STAFF_PW})),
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
    let q = app
        .with_cookie(Method::GET, "/api/staff/support", &cookie, None)
        .await
        .ok()
        .clone();
    assert_eq!(q["waiting"], 1);
    assert_eq!(q["items"].as_array().unwrap().len(), 1);
    let item = q["items"][0].clone();
    assert_eq!(item["status"], "waiting");
    assert_eq!(item["last_author"], "user");
    let path = format!(
        "/api/staff/support/{}/{}",
        item["tenant_id"].as_str().unwrap(),
        item["id"].as_str().unwrap()
    );
    let d = app
        .with_cookie(Method::GET, &path, &cookie, None)
        .await
        .ok()
        .clone();
    assert_eq!(d["conversation"]["context"]["page_name"], "Marketing");
    assert_eq!(d["tenant"]["slug"], "sp-a");
    // Caminho inexistente / de outro salão.
    let wrong = format!(
        "/api/staff/support/{}/{}",
        other.tenant_id,
        item["id"].as_str().unwrap()
    );
    app.with_cookie(Method::GET, &wrong, &cookie, None)
        .await
        .status(404);

    // Resposta: aparece para a pessoa, com notificação e selo.
    app.with_cookie(
        Method::POST,
        &format!("{path}/reply"),
        &cookie,
        Some(json!({"body":""})),
    )
    .await
    .status(400);
    let d = app
        .with_cookie(
            Method::POST,
            &format!("{path}/reply"),
            &cookie,
            Some(json!({"body":"Oi! Vi aqui que o WhatsApp ainda não está conectado. Vou te mandar o passo a passo."})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["conversation"]["status"], "staff");
    assert_eq!(
        s.get(&app, "/api/auth/me").await.ok()["support_unread"],
        true
    );
    assert_eq!(
        count(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'support.reply'"
        )
        .await,
        1
    );
    let v = s.get(&app, "/api/support?page=/agenda").await.ok().clone();
    let last = msgs(&v).last().unwrap().clone();
    assert_eq!(last["author"], "staff");
    assert_eq!(last["staff_name"], "Bia Lopes");
    assert_eq!(
        s.get(&app, "/api/auth/me").await.ok()["support_unread"],
        false
    );

    // Encerrar: a próxima pergunta começa outra conversa, com o assistente.
    let d = app
        .with_cookie(Method::POST, &format!("{path}/close"), &cookie, None)
        .await
        .ok()
        .clone();
    assert_eq!(d["conversation"]["status"], "closed");
    app.with_cookie(
        Method::POST,
        &format!("{path}/reply"),
        &cookie,
        Some(json!({"body":"oi"})),
    )
    .await
    .status(409);
    assert!(s.get(&app, "/api/support").await.ok()["conversation"].is_null());
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"como emitir nota fiscal","page":"/comandas"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["conversation"]["status"], "bot");
    assert_eq!(msgs(&v).len(), 2);
    let q = app
        .with_cookie(
            Method::GET,
            "/api/staff/support?status=closed",
            &cookie,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(q["items"].as_array().unwrap().len(), 1);
    // A pessoa também pode encerrar.
    s.post(&app, "/api/support/close", json!({}))
        .await
        .status(204);
    assert!(s.get(&app, "/api/support").await.ok()["conversation"].is_null());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn assistente_fora_do_ar(pool: PgPool) {
    let mut state = mayas_api::AppState::new(pool.clone(), "test", mayas_api::ApiConfig::default());
    state.assistant = Arc::new(mayas_api::integrations::assistant::FailingAssistant);
    let app = TestApp::with_state(state);
    let s = app.signup("sp-c").await;
    let v = s
        .post(
            &app,
            "/api/support/messages",
            json!({"body":"como agendar","page":"/agenda"}),
        )
        .await
        .ok()
        .clone();
    let last = msgs(&v).last().unwrap().clone();
    assert!(
        last["body"]
            .as_str()
            .unwrap()
            .contains("Não consegui responder agora")
    );
    assert_eq!(last["links"][0]["href"], "#handoff");
    assert_eq!(v["simulated"], false);
}
