//! App Profissional (V2): aparelhos, avisos push (simulados) de novo
//! agendamento, cancelamento e chegada, e a agenda própria da profissional.

mod common;

use std::sync::Arc;

use common::*;
use mayas_api::integrations::push::SimulatedPush;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn count(pool: &PgPool, tenant: &str, sql: &'static str) -> i64 {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn avisos_no_celular_da_profissional(pool: PgPool) {
    let push = Arc::new(SimulatedPush::default());
    let mut state = mayas_api::AppState::new(
        pool.clone(),
        "test",
        mayas_api::ApiConfig {
            cookie_secure: false,
            ..mayas_api::ApiConfig::default()
        },
    );
    state.push = push.clone();
    let app = TestApp::with_state(state.clone());
    let owner = app.signup("ap-a").await;
    let pro = app.member(&owner, "professional", true).await;
    let own = pro.professional_id.clone().expect("profissional ligada");
    let corte = sid(owner
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":30,"price_cents":8000}),
        )
        .await
        .status(201));
    let maria = sid(owner
        .post(&app, "/api/clients", json!({"full_name":"Maria Lima"}))
        .await
        .status(201));
    let g = owner.get(&app, "/api/agenda").await.ok().clone();
    let today = g["today"].as_str().unwrap().to_owned();
    let mk = |status: &str| {
        json!({"client_id": maria, "fit_in": true, "status": status,
               "items":[{"service_id":corte,"professional_id":own,"date":today,"start_min":600}]})
    };

    // Cadastro do aparelho: validações e repetição do mesmo token.
    pro.post(
        &app,
        "/api/me/push-devices",
        json!({"platform":"symbian","token":"tok-valido-0001"}),
    )
    .await
    .status(400);
    pro.post(
        &app,
        "/api/me/push-devices",
        json!({"platform":"android","token":"curto"}),
    )
    .await
    .status(400);
    let dev = pro
        .post(
            &app,
            "/api/me/push-devices",
            json!({"platform":"android","token":"tok-valido-0001","label":"Celular da Ana"}),
        )
        .await
        .status(201)
        .clone();
    let again = pro
        .post(
            &app,
            "/api/me/push-devices",
            json!({"platform":"android","token":"tok-valido-0001","label":"Celular da Ana"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(sid(&dev), sid(&again), "mesmo token = mesmo aparelho");
    let l = pro.get(&app, "/api/me/push-devices").await.ok().clone();
    assert_eq!(l["devices"].as_array().unwrap().len(), 1);
    assert_eq!(l["simulated"], true);
    // O aparelho é de quem cadastrou: outra pessoa não vê nem desativa.
    assert_eq!(
        owner.get(&app, "/api/me/push-devices").await.ok()["devices"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    owner
        .delete(&app, &format!("/api/me/push-devices/{}", sid(&dev)))
        .await
        .status(404);

    // A recepção marca um horário: aviso na central e na fila do celular.
    let a1 = owner
        .post(&app, "/api/agenda/appointments", mk("confirmed"))
        .await
        .status(201)["ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let n = pro.get(&app, "/api/me/notifications").await.ok().clone();
    assert_eq!(n[0]["title"], "Novo agendamento: Maria Lima");
    assert!(n[0]["body"].as_str().unwrap().contains("10:00"));
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM push_outbox WHERE status = 'pending'"
        )
        .await,
        1
    );
    assert!(push.sent().is_empty(), "nada sai antes da rotina");
    assert_eq!(mayas_api::jobs::push_all(&state).await.unwrap(), 1);
    let sent = push.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "tok-valido-0001");
    assert_eq!(sent[0].1.title, "Novo agendamento: Maria Lima");
    assert_eq!(
        sent[0].1.link.as_deref(),
        Some(format!("/minha-agenda?id={a1}").as_str())
    );
    assert_eq!(
        mayas_api::jobs::push_all(&state).await.unwrap(),
        0,
        "não envia duas vezes"
    );

    // Chegada na recepção: a profissional recebe o aviso também no celular.
    owner
        .post(
            &app,
            &format!("/api/agenda/appointments/{a1}/status"),
            json!({"status":"waiting"}),
        )
        .await
        .status(200);
    mayas_api::jobs::push_all(&state).await.unwrap();
    assert_eq!(push.sent()[1].1.title, "Maria Lima chegou");

    // Cancelamento.
    let r = owner
        .post(&app, "/api/agenda/appointments", mk("confirmed"))
        .await;
    let a2 = r.status(201)["ids"][0].as_str().unwrap().to_owned();
    mayas_api::jobs::push_all(&state).await.unwrap();
    owner
        .post(
            &app,
            &format!("/api/agenda/appointments/{a2}/status"),
            json!({"status":"cancelled"}),
        )
        .await
        .status(200);
    mayas_api::jobs::push_all(&state).await.unwrap();
    let titles: Vec<_> = push.sent().iter().map(|m| m.1.title.clone()).collect();
    assert_eq!(titles.last().unwrap(), "Maria Lima cancelou");

    // Quem marca o próprio horário não recebe aviso de si mesmo.
    let before = count(&pool, &owner.tenant_id, "SELECT count(*) FROM push_outbox").await;
    pro.post(&app, "/api/agenda/appointments", {
        // Sem encaixe (a profissional não tem essa ação): mesmo dia da semana, 7 dias depois.
        let d = time::Date::parse(
            &today,
            time::macros::format_description!("[year]-[month]-[day]"),
        )
        .unwrap()
            + time::Duration::days(7);
        let mut b = mk("confirmed");
        b["fit_in"] = json!(false);
        b["items"][0]["date"] = json!(d.to_string());
        b["items"][0]["start_min"] = json!(600);
        b
    })
    .await
    .status(201);
    assert_eq!(
        count(&pool, &owner.tenant_id, "SELECT count(*) FROM push_outbox").await,
        before
    );

    // Preferência: com o canal "app" desligado, só a central recebe.
    pro.put(
        &app,
        "/api/me/notification-prefs",
        json!([{"event":"appointment_created","channels":["web"]}]),
    )
    .await
    .status(200);
    owner
        .post(&app, "/api/agenda/appointments", {
            let mut b = mk("confirmed");
            b["items"][0]["start_min"] = json!(780);
            b
        })
        .await
        .status(201);
    assert_eq!(
        count(&pool, &owner.tenant_id, "SELECT count(*) FROM push_outbox").await,
        before
    );

    // Desativar o aparelho para os avisos.
    pro.delete(&app, &format!("/api/me/push-devices/{}", sid(&dev)))
        .await
        .status(204);
    assert_eq!(
        pro.get(&app, "/api/me/push-devices").await.ok()["devices"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM audit_events WHERE action IN ('push_device.registered','push_device.revoked')"
        )
        .await,
        3
    );

    // A agenda da profissional mostra só os horários dela.
    let mine = pro.get(&app, "/api/agenda").await.ok().clone();
    assert!(mine["items"].as_array().unwrap().len() >= 3);
    assert!(
        mine["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["professional_id"] == own.as_str())
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn token_vencido_desativa_e_falha_temporaria_tenta_de_novo(pool: PgPool) {
    let push = Arc::new(SimulatedPush::default());
    let mut state = mayas_api::AppState::new(
        pool.clone(),
        "test",
        mayas_api::ApiConfig {
            cookie_secure: false,
            ..mayas_api::ApiConfig::default()
        },
    );
    state.push = push.clone();
    let app = TestApp::with_state(state.clone());
    let owner = app.signup("ap-b").await;
    let pro = app.member(&owner, "professional", true).await;
    let own = pro.professional_id.clone().unwrap();
    let corte = sid(owner
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":30,"price_cents":8000}),
        )
        .await
        .status(201));
    let g = owner.get(&app, "/api/agenda").await.ok().clone();
    let today = g["today"].as_str().unwrap().to_owned();
    let book = |at: i64| {
        json!({"fit_in": true, "status":"confirmed",
               "items":[{"service_id":corte,"professional_id":own,"date":today,"start_min":at}]})
    };
    pro.post(
        &app,
        "/api/me/push-devices",
        json!({"platform":"ios","token":"tok-invalido-9999"}),
    )
    .await
    .status(201);
    owner
        .post(&app, "/api/agenda/appointments", book(540))
        .await
        .status(201);
    assert_eq!(mayas_api::jobs::push_all(&state).await.unwrap(), 0);
    assert_eq!(
        pro.get(&app, "/api/me/push-devices").await.ok()["devices"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "token vencido desativa o aparelho"
    );
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM push_outbox WHERE status = 'failed'"
        )
        .await,
        1
    );

    // Falha temporária: tenta cinco vezes e desiste.
    pro.post(
        &app,
        "/api/me/push-devices",
        json!({"platform":"android","token":"tok-falha-00001"}),
    )
    .await
    .status(201);
    owner
        .post(&app, "/api/agenda/appointments", book(600))
        .await
        .status(201);
    for _ in 0..4 {
        mayas_api::jobs::push_all(&state).await.unwrap();
    }
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM push_outbox WHERE status = 'pending'"
        )
        .await,
        1,
        "ainda tentando"
    );
    mayas_api::jobs::push_all(&state).await.unwrap();
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM push_outbox WHERE status = 'pending'"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &pool,
            &owner.tenant_id,
            "SELECT count(*) FROM push_outbox WHERE status = 'failed' AND attempts = 5"
        )
        .await,
        1
    );
    assert!(push.sent().is_empty());
}
