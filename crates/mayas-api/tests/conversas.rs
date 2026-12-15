//! Caixa de entrada compartilhada do WhatsApp (MK-07): mensagens chegando
//! pelo webhook, resposta dentro da janela de 24 h, respostas rápidas,
//! atribuição e permissões.

mod common;

use common::*;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn signed(secret: &str, body: &str) -> String {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

fn inbound(number: &str, from: &str, id: &str, text: &str, ts: i64) -> String {
    json!({"object":"whatsapp_business_account","entry":[{"changes":[{"value":{
        "metadata":{"phone_number_id": number},
        "contacts":[{"wa_id": from, "profile":{"name":"Bia do Insta"}}],
        "messages":[{"from": from, "id": id, "timestamp": ts.to_string(), "type":"text","text":{"body": text}}]
    }}]}]})
    .to_string()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn mensagem_chega_e_equipe_responde(pool: PgPool) {
    let secret = "segredo-meta";
    let app = TestApp::with_config(
        pool.clone(),
        mayas_api::ApiConfig {
            cookie_secure: false,
            whatsapp_app_secret: Some(secret.into()),
            ..mayas_api::ApiConfig::default()
        },
    );
    let s = app.signup("cv-a").await;
    let other = app.signup("cv-b").await;
    let bia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Beatriz Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));

    // Sem número configurado: lista vazia e mensagem do webhook ignorada.
    let l = s.get(&app, "/api/inbox").await.ok().clone();
    assert_eq!(l["items"].as_array().unwrap().len(), 0);
    assert!(l["phone_number_id"].is_null());
    s.put(
        &app,
        "/api/inbox/settings",
        json!({"phone_number_id":"abc"}),
    )
    .await
    .status(400);
    s.put(
        &app,
        "/api/inbox/settings",
        json!({"phone_number_id":"1098"}),
    )
    .await
    .ok();
    // O mesmo número não pode ir para outro salão.
    other
        .put(
            &app,
            "/api/inbox/settings",
            json!({"phone_number_id":"1098"}),
        )
        .await
        .status(409);

    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let body = inbound(
        "1098",
        "5511988887777",
        "wamid.A",
        "Oi! Tem horário sábado?",
        now - 60,
    );
    let (st, _) = app
        .hook(
            axum::http::Method::POST,
            "/api/public/messages/whatsapp",
            body.clone(),
            &[("x-hub-signature-256", &signed(secret, &body))],
        )
        .await;
    assert_eq!(st, 200);
    // Assinatura errada não entra; repetição do provedor não duplica.
    let (st, _) = app
        .hook(
            axum::http::Method::POST,
            "/api/public/messages/whatsapp",
            body.clone(),
            &[("x-hub-signature-256", "sha256=00")],
        )
        .await;
    assert_eq!(st, 401);
    app.hook(
        axum::http::Method::POST,
        "/api/public/messages/whatsapp",
        body.clone(),
        &[("x-hub-signature-256", &signed(secret, &body))],
    )
    .await;

    let l = s.get(&app, "/api/inbox").await.ok().clone();
    let items = l["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let c = &items[0];
    assert_eq!(c["client_id"], bia.as_str(), "achou a cliente pelo celular");
    assert_eq!(c["client_name"], "Beatriz Souza");
    assert_eq!(c["unread"], 1);
    assert_eq!(l["unread"], 1);
    let id = sid(c);
    // O outro salão não vê.
    assert_eq!(
        other.get(&app, "/api/inbox").await.ok()["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    other
        .get(&app, &format!("/api/inbox/{id}"))
        .await
        .status(404);
    // Contador no menu.
    assert_eq!(
        s.get(&app, "/api/auth/me").await.ok()["unread_conversations"],
        1
    );

    // Abrir marca como lida e traz respostas rápidas já preenchidas.
    let d = s.get(&app, &format!("/api/inbox/{id}")).await.ok().clone();
    assert_eq!(d["conversation"]["unread"], 0);
    assert_eq!(d["messages"].as_array().unwrap().len(), 1);
    assert!(d["window_left_secs"].as_i64().unwrap() > 23 * 3600);
    let ola = d["quick_replies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["shortcut"] == "ola")
        .unwrap()
        .clone();
    assert!(
        ola["text"].as_str().unwrap().starts_with("Olá, Beatriz!"),
        "{ola}"
    );
    let ag = d["quick_replies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["shortcut"] == "agendar")
        .unwrap()
        .clone();
    assert!(ag["text"].as_str().unwrap().contains("/s/cv-a"), "{ag}");

    // Resposta: entra na fila, atribui a quem respondeu e aparece na conversa.
    s.post(
        &app,
        &format!("/api/inbox/{id}/reply"),
        json!({"body":"  "}),
    )
    .await
    .status(400);
    let d = s
        .post(
            &app,
            &format!("/api/inbox/{id}/reply"),
            json!({"body": ola["text"], "quick_reply_id": ola["id"]}),
        )
        .await
        .ok()
        .clone();
    let msgs = d["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["direction"], "out");
    assert_eq!(msgs[1]["status"], "queued");
    assert_eq!(msgs[1]["author_name"], s.me["user"]["full_name"]);
    assert_eq!(d["conversation"]["assigned_to"], s.user_id.as_str());

    // Fora da janela de 24 horas: recusa.
    let body = inbound(
        "1098",
        "5521977776666",
        "wamid.B",
        "Vocês abrem domingo?",
        now - 25 * 3600,
    );
    app.hook(
        axum::http::Method::POST,
        "/api/public/messages/whatsapp",
        body.clone(),
        &[("x-hub-signature-256", &signed(secret, &body))],
    )
    .await;
    let l = s.get(&app, "/api/inbox?only=unassigned").await.ok().clone();
    let novo = l["items"].as_array().unwrap()[0].clone();
    assert!(novo["client_id"].is_null(), "número desconhecido");
    assert_eq!(novo["contact_name"], "Bia do Insta");
    let r = s
        .post(
            &app,
            &format!("/api/inbox/{}/reply", sid(&novo)),
            json!({"body":"Abrimos sim!"}),
        )
        .await;
    let e = r.status(409).to_string();
    assert!(e.contains("24 horas"), "{e}");

    // Ligar o número a um cadastro, encerrar e reabrir com nova mensagem.
    s.post(
        &app,
        &format!("/api/inbox/{}/client", sid(&novo)),
        json!({"client_id": bia}),
    )
    .await
    .ok();
    s.post(&app, &format!("/api/inbox/{id}/close"), json!({}))
        .await
        .ok();
    s.post(&app, &format!("/api/inbox/{id}/close"), json!({}))
        .await
        .status(409);
    assert_eq!(
        s.get(&app, "/api/inbox?status=closed").await.ok()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let body = inbound(
        "1098",
        "5511988887777",
        "wamid.C",
        "Esqueci de perguntar o preço",
        now,
    );
    app.hook(
        axum::http::Method::POST,
        "/api/public/messages/whatsapp",
        body.clone(),
        &[("x-hub-signature-256", &signed(secret, &body))],
    )
    .await;
    let d = s.get(&app, &format!("/api/inbox/{id}")).await.ok().clone();
    assert_eq!(d["conversation"]["status"], "open");
    assert_eq!(d["messages"].as_array().unwrap().len(), 3);

    // Auditoria.
    let a = s
        .get(&app, "/api/audit?entity_type=conversation")
        .await
        .ok()
        .to_string();
    for want in [
        "conversation.replied",
        "conversation.closed",
        "conversation.client_linked",
    ] {
        assert!(a.contains(want), "{want}");
    }
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn respostas_rapidas_simulacao_e_permissoes(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cv-c").await;

    // Prontas no primeiro acesso, uma vez só.
    let q = s.get(&app, "/api/quick-replies").await.ok().clone();
    assert_eq!(q["items"].as_array().unwrap().len(), 5);
    assert_eq!(
        s.get(&app, "/api/quick-replies").await.ok()["items"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let r = s
        .post(
            &app,
            "/api/quick-replies",
            json!({"shortcut":"ola","title":"Outra","body":"Oi"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "shortcut");
    let r = s
        .post(
            &app,
            "/api/quick-replies",
            json!({"shortcut":"pix","title":"Chave Pix","body":"Nossa chave é {chave}"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "body");
    let pix = s
        .post(
            &app,
            "/api/quick-replies",
            json!({"shortcut":"/Pix","title":"Chave Pix","body":"A chave Pix do {salao} é o nosso CNPJ."}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(pix["shortcut"], "pix");
    let arch = s
        .put(
            &app,
            &format!("/api/quick-replies/{}", sid(&pix)),
            json!({"shortcut":"pix","title":"Chave Pix","body":"Chave: CNPJ","active":false,"version":pix["version"]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(arch["active"], false);

    // Sem provedor: simula a mensagem da cliente.
    s.post(
        &app,
        "/api/inbox/simulate",
        json!({"phone":"123","body":"oi"}),
    )
    .await
    .status(400);
    let c = s
        .post(
            &app,
            "/api/inbox/simulate",
            json!({"phone":"(31) 99999-0000","name":"Carla","body":"Quero marcar mechas"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["phone"], "+5531999990000");
    let id = sid(&c);

    // Recepção: vê e responde, mas não gerencia respostas nem simula.
    let rec = app.member(&s, "reception", false).await;
    let l = rec.get(&app, "/api/inbox").await.ok().clone();
    assert_eq!(l["can_reply"], true);
    assert_eq!(l["can_manage"], false);
    rec.post(
        &app,
        "/api/quick-replies",
        json!({"shortcut":"x1","title":"Teste","body":"Teste"}),
    )
    .await
    .status(403);
    rec.post(
        &app,
        "/api/inbox/simulate",
        json!({"phone":"(31) 99999-0000","body":"x"}),
    )
    .await
    .status(403);
    rec.post(
        &app,
        &format!("/api/inbox/{id}/reply"),
        json!({"body":"Claro! Qual dia?"}),
    )
    .await
    .ok();
    // Profissional sem Marketing não entra.
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/inbox").await.status(403);
    assert_eq!(
        pro.get(&app, "/api/auth/me").await.ok()["unread_conversations"],
        0
    );

    // Sem "ver todos": só as suas e as sem dono.
    let limited = app.member(&s, "reception", false).await;
    let users = s.get(&app, "/api/team/users").await.ok().clone();
    let u = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == limited.user_id.as_str())
        .unwrap()
        .clone();
    s.put(
        &app,
        &format!("/api/team/users/{}", limited.user_id),
        json!({"full_name": u["full_name"], "role": "reception",
               "access_profile_id": u["access_profile_id"],
               "permissions_override": {"marketing": ["access"], "clients": ["access", "edit"]},
               "active": true, "version": u["version"]}),
    )
    .await
    .ok();
    let l = limited.get(&app, "/api/inbox").await.ok().clone();
    assert_eq!(l["can_view_all"], false);
    assert_eq!(
        l["items"].as_array().unwrap().len(),
        0,
        "a conversa já é da recepção"
    );
    limited
        .get(&app, &format!("/api/inbox/{id}"))
        .await
        .status(404);
}
