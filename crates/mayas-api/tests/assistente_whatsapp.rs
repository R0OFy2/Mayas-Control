//! Assistente de agendamento no WhatsApp (MK-12): preços, marcar, remarcar,
//! cancelar e ver horários pela agenda real; passa para a equipe quando
//! não entende, quando pedem uma pessoa ou quando o provedor de IA falha.

mod common;

use std::sync::Arc;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":480,"end":1200}]);
    json!({"days":[day, day, day, day, day, day, day]})
}

const PHONE: &str = "(31) 98888-7777";

async fn setup(app: &TestApp, slug: &str) -> (Session, String) {
    let s = app.signup(slug).await;
    let pro = sid(s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":week()}),
        )
        .await
        .status(201));
    s.post(
        app,
        "/api/catalog/services",
        json!({"name":"Corte","duration_min":60,"price_cents":10000}),
    )
    .await
    .status(201);
    s.post(
        app,
        "/api/catalog/services",
        json!({"name":"Escova","duration_min":30,"price_cents":5000}),
    )
    .await
    .status(201);
    s.put(
        app,
        "/api/public-page",
        json!({
            "page": {"enabled": true, "about": "", "amenities": [], "photos": [], "show_reviews": false},
            "booking": {"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":0,
                        "pay_local":true,"pay_pix":false,"pay_card":false,"hold_min":30},
            "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
        }),
    )
    .await
    .ok();
    (s, pro)
}

/// Manda uma mensagem simulada e devolve (conversa, última resposta do assistente).
async fn say(app: &TestApp, s: &Session, body: &str) -> (String, Option<String>) {
    let c = s
        .post(
            app,
            "/api/inbox/simulate",
            json!({"phone": PHONE, "name": "Carla Souza", "body": body}),
        )
        .await
        .ok()
        .clone();
    let id = sid(&c);
    let d = s.get(app, &format!("/api/inbox/{id}")).await.ok().clone();
    let msgs = d["messages"].as_array().unwrap();
    let last = msgs.last().unwrap();
    let reply = (last["direction"] == "out" && last["kind"] == "assistant_reply")
        .then(|| last["body"].as_str().unwrap().to_owned());
    (id, reply)
}

async fn scalar_i64(pool: &PgPool, s: &Session, sql: &'static str) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar(sql).fetch_one(tx.conn()).await.unwrap();
    tx.commit().await.unwrap();
    n
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn assistente_marca_remarca_e_cancela(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (s, _pro) = setup(&app, "aw-a").await;

    // Desligado: a mensagem entra e ninguém responde.
    let v = s.get(&app, "/api/assistant").await.ok().clone();
    assert_eq!(v["settings"]["enabled"], false);
    assert_eq!(v["provider"], "simulado");
    assert_eq!(v["booking_enabled"], true);
    let (conv, r) = say(&app, &s, "oi").await;
    assert!(r.is_none());
    let d = s
        .get(&app, &format!("/api/inbox/{conv}"))
        .await
        .ok()
        .clone();
    assert!(d["assistant"].is_null());

    // Configuração: validação e permissão.
    let r = s
        .put(
            &app,
            "/api/assistant",
            json!({"enabled":true,"name":"  ","can_book":true,"can_reschedule":true,"can_cancel":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "name");
    let rec = app.member(&s, "reception", false).await;
    rec.put(
        &app,
        "/api/assistant",
        json!({"enabled":true,"name":"Lia","can_book":true,"can_reschedule":true,"can_cancel":true}),
    )
    .await
    .status(403);
    let pro_user = app.member(&s, "professional", false).await;
    pro_user.get(&app, "/api/assistant").await.status(403);
    let v = s
        .put(
            &app,
            "/api/assistant",
            json!({"enabled":true,"name":"Lia","can_book":true,"can_reschedule":true,"can_cancel":true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["settings"]["name"], "Lia");

    // Saudação e preços.
    let (_, r) = say(&app, &s, "Oi, bom dia").await;
    let r = r.unwrap();
    assert!(r.contains("Lia"), "{r}");
    assert!(r.contains("Carla"), "{r}");
    let (_, r) = say(&app, &s, "Quanto custa o corte?").await;
    let r = r.unwrap();
    assert!(r.contains("Corte: R$ 100,00 (1h)"), "{r}");
    assert!(!r.contains("Escova"), "{r}");

    // Marcar: o serviço ficou guardado; o quando exato vai direto para confirmar.
    let (_, r) = say(&app, &s, "depois de amanhã às 10h").await;
    let r = r.unwrap();
    assert!(r.starts_with("Posso marcar Corte"), "{r}");
    assert!(r.contains("10:00") && r.contains("Ana"), "{r}");
    let (_, r) = say(&app, &s, "Sim").await;
    let r = r.unwrap();
    assert!(r.starts_with("Pronto! Marquei Corte"), "{r}");
    assert!(r.contains("/horario/"), "{r}");
    assert_eq!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM appointments a JOIN clients c ON c.id = a.client_id
             WHERE a.origin = 'whatsapp' AND a.status = 'unconfirmed' AND c.phone = '+5531988887777'
               AND c.origin = 'whatsapp' AND c.full_name = 'Carla Souza'"
        )
        .await,
        1
    );
    // A conversa ficou ligada à cliente nova; a equipe recebeu aviso.
    let d = s
        .get(&app, &format!("/api/inbox/{conv}"))
        .await
        .ok()
        .clone();
    assert!(d["conversation"]["client_id"].is_string());
    assert_eq!(d["assistant"]["paused"], false);
    assert!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'appointment.online' AND title LIKE 'Novo horário pelo WhatsApp%'"
        )
        .await
            >= 1
    );

    // Próximos horários.
    let (_, r) = say(&app, &s, "quais são meus horários?").await;
    assert!(r.unwrap().contains("Corte"));

    // Período sem horário exato: lista numerada; escolhe pelo número.
    let (_, r) = say(&app, &s, "quero marcar escova amanhã de manhã").await;
    let r = r.unwrap();
    assert!(r.contains("1) "), "{r}");
    assert!(r.contains("Responda com o número"), "{r}");
    let (_, r) = say(&app, &s, "2").await;
    assert!(r.unwrap().starts_with("Posso marcar Escova"));
    let (_, r) = say(&app, &s, "não").await;
    assert!(r.unwrap().contains("outro dia"));
    // Volta ao início sem marcar.
    let (_, r) = say(&app, &s, "obrigada").await;
    assert!(r.unwrap().starts_with("Por nada"));

    // Remarcar com o quando na mesma frase.
    let (_, r) = say(&app, &s, "preciso remarcar para depois de amanhã às 15h").await;
    let r = r.unwrap();
    assert!(r.starts_with("Posso remarcar para Corte"), "{r}");
    let (_, r) = say(&app, &s, "pode").await;
    assert!(r.unwrap().starts_with("Pronto! Remarquei"));
    assert_eq!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM appointments WHERE origin = 'whatsapp' AND status = 'cancelled'
               AND cancel_reason = 'Remarcado pela cliente no WhatsApp'"
        )
        .await,
        1
    );

    // Cancelar (um só horário): pede confirmação.
    let (_, r) = say(&app, &s, "quero cancelar").await;
    let r = r.unwrap();
    assert!(
        r.starts_with("Cancelar Corte") && r.contains("15:00"),
        "{r}"
    );
    let (_, r) = say(&app, &s, "sim").await;
    assert!(r.unwrap().starts_with("Cancelado: Corte"));
    assert_eq!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM appointments WHERE origin = 'whatsapp' AND status <> 'cancelled'"
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action IN ('assistant.booked','assistant.rescheduled','assistant.cancelled')"
        )
        .await,
        3
    );

    // Não entendeu duas vezes: chama a equipe e fica quieto.
    let (_, r) = say(&app, &s, "xpto qwerty").await;
    assert!(r.unwrap().starts_with("Desculpe, não entendi"));
    let (_, r) = say(&app, &s, "asdf zzz").await;
    assert!(r.unwrap().contains("Já chamei alguém da equipe"));
    let (_, r) = say(&app, &s, "oi").await;
    assert!(r.is_none());
    let d = s
        .get(&app, &format!("/api/inbox/{conv}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["assistant"]["paused"], true);
    assert!(
        scalar_i64(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'assistant.handoff'"
        )
        .await
            >= 1
    );

    // Devolver ao assistente: só quem responde conversas.
    pro_user
        .post(
            &app,
            &format!("/api/inbox/{conv}/assistant"),
            json!({"paused": false}),
        )
        .await
        .status(403);
    let p = s
        .post(
            &app,
            &format!("/api/inbox/{conv}/assistant"),
            json!({"paused": false}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(p["paused"], false);
    let (_, r) = say(&app, &s, "oi").await;
    assert!(r.is_some());

    // Pedir uma pessoa passa direto.
    let (_, r) = say(&app, &s, "quero falar com atendente").await;
    assert!(r.unwrap().contains("avisei a equipe"));
    let (_, r) = say(&app, &s, "oi").await;
    assert!(r.is_none());

    // A equipe responde: a conversa fica com ela (assistente quieto).
    s.post(
        &app,
        &format!("/api/inbox/{conv}/assistant"),
        json!({"paused": false}),
    )
    .await
    .ok();
    s.post(
        &app,
        &format!("/api/inbox/{conv}/reply"),
        json!({"body":"Oi Carla, aqui é a Ana!"}),
    )
    .await
    .ok();
    let (_, r) = say(&app, &s, "oi Ana").await;
    assert!(r.is_none());
    let d = s
        .get(&app, &format!("/api/inbox/{conv}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["assistant"]["paused"], true);
    assert!(
        d["assistant"]["reason"]
            .as_str()
            .unwrap()
            .starts_with("Com ")
    );

    // Estatísticas dos últimos 30 dias.
    let v = s.get(&app, "/api/assistant").await.ok().clone();
    assert_eq!(v["stats"]["booked"], 1);
    assert_eq!(v["stats"]["rescheduled"], 1);
    assert_eq!(v["stats"]["cancelled"], 1);
    assert_eq!(v["stats"]["handoffs"], 2);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn assistente_respeita_limites(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (s, _) = setup(&app, "aw-b").await;
    // Só preços: marcar manda para a página; cancelar passa para a equipe.
    s.put(
        &app,
        "/api/assistant",
        json!({"enabled":true,"name":"Assistente","can_book":false,"can_reschedule":false,"can_cancel":false}),
    )
    .await
    .ok();
    let (_, r) = say(&app, &s, "quero marcar corte amanhã").await;
    let r = r.unwrap();
    assert!(r.contains("/s/aw-b"), "{r}");
    let (_, r) = say(&app, &s, "quero cancelar meu horário").await;
    assert!(r.unwrap().contains("Vou passar para a equipe"));

    // Com marcar ligado, mas a reserva exige pagamento antecipado: manda a página.
    s.put(
        &app,
        "/api/assistant",
        json!({"enabled":true,"name":"Assistente","can_book":true,"can_reschedule":true,"can_cancel":true}),
    )
    .await
    .ok();
    let c = s.get(&app, "/api/inbox").await.ok().clone();
    let conv = c["items"][0]["id"].as_str().unwrap().to_owned();
    s.post(
        &app,
        &format!("/api/inbox/{conv}/assistant"),
        json!({"paused": false}),
    )
    .await
    .ok();
    s.put(
        &app,
        "/api/public-page",
        json!({
            "page": {"enabled": true, "about": "", "amenities": [], "photos": [], "show_reviews": false},
            "booking": {"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":5000,
                        "pay_local":false,"pay_pix":true,"pay_card":false,"hold_min":30},
            "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
        }),
    )
    .await
    .ok();
    let (_, r) = say(&app, &s, "corte depois de amanhã às 11h").await;
    assert!(r.unwrap().starts_with("Posso marcar"));
    let (_, r) = say(&app, &s, "sim").await;
    assert!(r.unwrap().contains("sinal"));
    assert_eq!(
        scalar_i64(&pool, &s, "SELECT count(*) FROM appointments").await,
        0
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn assistente_fora_do_ar_chama_equipe(pool: PgPool) {
    let mut state = mayas_api::AppState::new(pool.clone(), "test", mayas_api::ApiConfig::default());
    state.concierge = Arc::new(mayas_api::integrations::concierge::FailingAi);
    let app = TestApp::with_state(state);
    let (s, _) = setup(&app, "aw-c").await;
    s.put(
        &app,
        "/api/assistant",
        json!({"enabled":true,"name":"Assistente","can_book":true,"can_reschedule":true,"can_cancel":true}),
    )
    .await
    .ok();
    let (conv, r) = say(&app, &s, "oi").await;
    assert!(r.unwrap().contains("instabilidade"));
    let d = s
        .get(&app, &format!("/api/inbox/{conv}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["assistant"]["paused"], true);
    let (_, r) = say(&app, &s, "oi?").await;
    assert!(r.is_none());
}
