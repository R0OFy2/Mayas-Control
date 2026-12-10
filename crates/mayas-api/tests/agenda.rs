//! Agenda (AG-01 a AG-12): conflitos, encaixe, pausa de processamento,
//! remarcação, status, recorrência, bloqueios, disponibilidade, lista de
//! espera com link público e escopo "somente os seus".

mod common;

use common::*;
use serde_json::{Value, json};

/// Segunda-feira no futuro, longe de "hoje".
const MON: &str = "2030-01-07";
const TUE: &str = "2030-01-08";

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":540,"end":720},{"start":780,"end":1140}]);
    json!({"days":[day, day, day, day, day, day, day]})
}

struct Setup {
    pro_a: String,
    pro_b: String,
    corte: String,
    tintura: String,
    ana: String,
}

async fn setup(app: &TestApp, s: &Session) -> Setup {
    let pa = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Ana Paula","schedule":week()}),
        )
        .await
        .status(201)
        .clone();
    let pb = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Bia","schedule":week()}),
        )
        .await
        .status(201)
        .clone();
    let corte = s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
        )
        .await
        .status(201)
        .clone();
    // 90 min com pausa de 30 min depois de 30 min (o cabelo descansa).
    let tintura = s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Tintura","duration_min":90,"price_cents":20000,
                   "processing_offset_min":30,"processing_min":30}),
        )
        .await
        .status(201)
        .clone();
    let ana = s
        .post(
            app,
            "/api/clients",
            json!({"full_name":"Ana Cliente","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201)
        .clone();
    Setup {
        pro_a: sid(&pa),
        pro_b: sid(&pb),
        corte: sid(&corte),
        tintura: sid(&tintura),
        ana: sid(&ana),
    }
}

fn appt(client: &str, service: &str, pro: &str, date: &str, start: i32) -> Value {
    json!({"client_id": client, "items":[{"service_id":service,"professional_id":pro,"date":date,"start_min":start}]})
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn conflito_encaixe_remarcacao_e_status(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ag-a").await;
    let x = setup(&app, &s).await;

    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, 600),
        )
        .await;
    let created = r.status(201).clone();
    let id = created["ids"][0].as_str().unwrap().to_owned();
    assert_eq!(created["appointment"]["total_cents"], 10000);
    assert_eq!(created["appointment"]["status"], "unconfirmed");
    let item = sid(&created["appointment"]["items"][0]);

    // Mesmo horário: conflito com código próprio para o front oferecer encaixe.
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, 630),
        )
        .await;
    let body = r.status(409);
    assert_eq!(body["error"], "clash");
    assert!(
        body["message"].as_str().unwrap().contains("Ana Paula"),
        "{body}"
    );
    // Almoço (fora do expediente) também.
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, 720),
        )
        .await;
    assert_eq!(r.status(409)["error"], "clash");
    // Encaixe aceita.
    let mut fit = appt(&x.ana, &x.corte, &x.pro_a, MON, 630);
    fit["fit_in"] = json!(true);
    let r = s.post(&app, "/api/agenda/appointments", fit).await;
    assert_eq!(r.status(201)["appointment"]["items"][0]["fit_in"], true);

    // Grade do dia com ocupação.
    let g = s
        .get(&app, &format!("/api/agenda?from={MON}&to={MON}"))
        .await;
    let g = g.ok().clone();
    assert_eq!(g["items"].as_array().unwrap().len(), 2);
    let pa = g["professionals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == x.pro_a.as_str())
        .unwrap();
    assert!(pa["days"][0]["occupancy_bp"].as_i64().unwrap() > 0);

    // Remarcar arrastando para outra profissional às 14h.
    let r = s
        .post(
            &app,
            &format!("/api/agenda/items/{item}/move"),
            json!({"professional_id":x.pro_b,"date":TUE,"start_min":840}),
        )
        .await;
    let moved = r.ok().clone();
    assert_eq!(moved["start_min"], 840);
    assert_eq!(moved["day"], TUE);
    assert_eq!(moved["professional_id"], x.pro_b.as_str());

    // Status: confirmar, faturar só pela comanda, cancelar com motivo.
    s.post(
        &app,
        &format!("/api/agenda/appointments/{id}/status"),
        json!({"status":"confirmed"}),
    )
    .await
    .ok();
    let r = s
        .post(
            &app,
            &format!("/api/agenda/appointments/{id}/status"),
            json!({"status":"billed"}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    let d = s
        .post(
            &app,
            &format!("/api/agenda/appointments/{id}/status"),
            json!({"status":"cancelled","reason":"Cliente viajou"}),
        )
        .await;
    let d = d.ok().clone();
    assert_eq!(d["cancel_reason"], "Cliente viajou");
    // Histórico (AG-09): criado, movido, confirmado, cancelado.
    let acts: Vec<&str> = d["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        acts,
        [
            "appointment.created",
            "appointment.moved",
            "appointment.status",
            "appointment.status"
        ]
    );
    // Cancelado libera o horário.
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.corte, &x.pro_b, TUE, 840),
    )
    .await
    .status(201);
    // E não volta a valer por cima do novo.
    let r = s
        .post(
            &app,
            &format!("/api/agenda/appointments/{id}/status"),
            json!({"status":"confirmed"}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "clash");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn pausa_de_processamento_e_varios_servicos(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ag-b").await;
    let x = setup(&app, &s).await;

    // Tintura às 9h: ocupa 9:00-9:30 e 10:00-10:30; a pausa (9:30-10:00) fica livre.
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.tintura, &x.pro_a, MON, 540),
    )
    .await
    .status(201);
    let mut short = appt(&x.ana, &x.corte, &x.pro_a, MON, 570);
    short["items"][0]["duration_min"] = json!(30);
    s.post(&app, "/api/agenda/appointments", short)
        .await
        .status(201);
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, 600),
        )
        .await;
    assert_eq!(r.status(409)["error"], "clash");

    // Um atendimento com dois serviços e duas profissionais; preço ajustado.
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            json!({"client_id":x.ana, "status":"confirmed", "notes":"Traz referência", "items":[
                {"service_id":x.corte,"professional_id":x.pro_b,"date":TUE,"start_min":540,"price_cents":8000},
                {"service_id":x.tintura,"professional_id":x.pro_a,"date":TUE,"start_min":600}
            ]}),
        )
        .await;
    let d = r.status(201)["appointment"].clone();
    assert_eq!(d["total_cents"], 28000);
    assert_eq!(d["items"].as_array().unwrap().len(), 2);
    // Itens do mesmo atendimento também não se sobrepõem na mesma profissional.
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            json!({"items":[
                {"service_id":x.corte,"professional_id":x.pro_b,"date":MON,"start_min":840},
                {"service_id":x.corte,"professional_id":x.pro_b,"date":MON,"start_min":870}
            ]}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "clash");

    // Editar troca os serviços.
    let id = d["id"].as_str().unwrap();
    let r = s
        .put(
            &app,
            &format!("/api/agenda/appointments/{id}"),
            json!({"client_id":x.ana,"notes":"","items":[{"service_id":x.corte,"professional_id":x.pro_b,"date":TUE,"start_min":600}]}),
        )
        .await;
    assert_eq!(r.ok()["total_cents"], 10000);

    // Profissional que não faz o serviço.
    s.put(
        &app,
        &format!("/api/catalog/services/{}", x.corte),
        json!({"name":"Corte","duration_min":60,"price_cents":10000,
               "professionals":[{"professional_id":x.pro_a,"enabled":false}]}),
    )
    .await
    .ok();
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, TUE, 900),
        )
        .await;
    assert_eq!(r.status(400)["field"], "professional_id");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn recorrencia_bloqueios_e_disponibilidade(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ag-c").await;
    let x = setup(&app, &s).await;

    // Ocupa a 3ª semana para a prévia mostrar o conflito.
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.corte, &x.pro_a, "2030-01-21", 600),
    )
    .await
    .status(201);
    let rec = json!({"frequency":"weekly","interval":1,"count":4});
    let base = appt(&x.ana, &x.corte, &x.pro_a, MON, 600);
    let p = s
        .post(
            &app,
            "/api/agenda/recurrence/preview",
            json!({"items": base["items"], "recurrence": rec}),
        )
        .await;
    let p = p.ok().as_array().unwrap().clone();
    assert_eq!(p.len(), 4);
    assert!(p[2]["clash"].is_string());
    assert!(p[0]["clash"].is_null() && p[3]["clash"].is_null());
    // Criar recorrência com conflito exige encaixe.
    let mut body = base.clone();
    body["recurrence"] = rec.clone();
    s.post(&app, "/api/agenda/appointments", body.clone())
        .await
        .status(409);
    body["items"][0]["start_min"] = json!(840);
    let r = s.post(&app, "/api/agenda/appointments", body).await;
    let ids: Vec<String> = r.status(201)["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 4);
    // Excluir "esta e as próximas" a partir da 2ª.
    s.delete(
        &app,
        &format!("/api/agenda/appointments/{}?series=true", ids[1]),
    )
    .await
    .status(204);
    s.get(&app, &format!("/api/agenda/appointments/{}", ids[0]))
        .await
        .ok();
    s.get(&app, &format!("/api/agenda/appointments/{}", ids[3]))
        .await
        .status(404);

    // Bloqueio do salão inteiro (feriado) impede agendar sem encaixe.
    let b = s
        .post(
            &app,
            "/api/agenda/blocks",
            json!({"date":TUE,"reason":"Feriado municipal"}),
        )
        .await;
    let blk = sid(&b.status(201)[0]);
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_b, TUE, 600),
        )
        .await;
    assert!(r.status(409)["message"].as_str().unwrap().contains("loque"));
    s.post(
        &app,
        "/api/agenda/blocks",
        json!({"date":TUE,"reason":"  "}),
    )
    .await
    .status(400);
    // Disponibilidade: dia bloqueado sem horários; dia normal sem o horário ocupado.
    let a = s
        .get(
            &app,
            &format!("/api/agenda/availability?date={TUE}&service_id={}", x.corte),
        )
        .await;
    assert!(
        a.ok()
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["starts"].as_array().unwrap().is_empty())
    );
    s.delete(&app, &format!("/api/agenda/blocks/{blk}"))
        .await
        .status(204);
    let a = s
        .get(
            &app,
            &format!(
                "/api/agenda/availability?date={MON}&service_id={}&professional_id={}",
                x.corte, x.pro_a
            ),
        )
        .await;
    let starts: Vec<i64> = a.ok()[0]["starts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert!(
        starts.contains(&540)
            && starts.contains(&600)
            && !starts.contains(&840)
            && !starts.contains(&810)
            && !starts.contains(&690)
    );
    assert!(starts.contains(&780));

    // Configurações da grade.
    let mut cfg = s.get(&app, "/api/agenda/settings").await.ok().clone();
    cfg["slot_min"] = json!(7);
    s.put(&app, "/api/agenda/settings", cfg.clone())
        .await
        .status(400);
    cfg["slot_min"] = json!(30);
    s.put(&app, "/api/agenda/settings", cfg).await.ok();
    assert_eq!(
        s.get(&app, "/api/agenda/settings").await.ok()["slot_min"],
        30
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn lista_de_espera_oferece_e_primeiro_leva(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("ag-d").await;
    let x = setup(&app, &s).await;
    let bea = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Bea Souza","phone":"(11) 97777-6666"}),
        )
        .await
        .status(201)
        .clone();

    // Dia todo da Ana Paula ocupado de manhã.
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, 600),
        )
        .await;
    let id = r.status(201)["ids"][0].as_str().unwrap().to_owned();
    for st in [540, 660] {
        s.post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &x.pro_a, MON, st),
        )
        .await
        .status(201);
    }
    let w = s
        .post(
            &app,
            "/api/agenda/waitlist",
            json!({"client_id": sid(&bea), "service_id": x.corte, "professional_id": x.pro_a,
                   "from_date": MON, "to_date": MON, "period": "morning"}),
        )
        .await;
    assert_eq!(w.status(201)[0]["status"], "waiting");

    // Cancelou: a lista de espera recebe a oferta por WhatsApp (simulado).
    s.post(
        &app,
        &format!("/api/agenda/appointments/{id}/status"),
        json!({"status":"cancelled"}),
    )
    .await
    .ok();
    let wl = s.get(&app, "/api/agenda/waitlist").await.ok().clone();
    assert_eq!(wl[0]["status"], "offered");

    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let body: String =
        sqlx::query_scalar("SELECT body FROM outbound_messages WHERE kind = 'waitlist_offer'")
            .fetch_one(tx.conn())
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(body.contains("Bea") && body.contains("10:00"), "{body}");
    let token = body
        .split("/espera/")
        .nth(1)
        .unwrap()
        .split('?')
        .next()
        .unwrap()
        .to_owned();

    let o = app
        .call(
            axum::http::Method::GET,
            &format!("/api/public/waitlist/{token}"),
            None,
            None,
        )
        .await;
    assert_eq!(o.ok()["state"], "open");
    assert_eq!(o.ok()["start_min"], 600);
    let o = app
        .call(
            axum::http::Method::POST,
            &format!("/api/public/waitlist/{token}"),
            None,
            None,
        )
        .await;
    assert_eq!(o.ok()["state"], "booked");
    // Link usado não vale de novo.
    app.call(
        axum::http::Method::POST,
        &format!("/api/public/waitlist/{token}"),
        None,
        None,
    )
    .await
    .status(404);
    app.call(
        axum::http::Method::GET,
        "/api/public/waitlist/abc",
        None,
        None,
    )
    .await
    .status(404);

    let g = s
        .get(
            &app,
            &format!("/api/agenda?from={MON}&to={MON}&client_id={}", sid(&bea)),
        )
        .await;
    let items = g.ok()["items"].as_array().unwrap().clone();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["origin"], "waitlist");
    assert_eq!(items[0]["status"], "confirmed");
    // Entregador da fila marca como simulado.
    let n = mayas_api::integrations::messaging::deliver_pending(
        &pool,
        &(std::sync::Arc::new(mayas_api::integrations::messaging::SimulatedMessenger) as _),
    )
    .await
    .unwrap();
    assert!(n >= 1);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_ve_e_mexe_so_na_propria_agenda(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ag-e").await;
    let x = setup(&app, &s).await;
    let pro = app.member(&s, "professional", true).await;
    let own = pro.professional_id.clone().expect("profissional ligado");
    s.put(
        &app,
        &format!("/api/team/professionals/{own}"),
        json!({"display_name":"Pro professional","schedule":week(),"version":1}),
    )
    .await;

    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.corte, &x.pro_a, MON, 600),
    )
    .await
    .status(201);
    let r = pro
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &own, MON, 600),
        )
        .await;
    let mine = r.status(201)["ids"][0].as_str().unwrap().to_owned();

    // Grade só com o que é dela; pedir outra profissional é proibido.
    let g = pro
        .get(&app, &format!("/api/agenda?from={MON}&to={MON}"))
        .await;
    let g = g.ok().clone();
    assert_eq!(g["items"].as_array().unwrap().len(), 1);
    assert_eq!(g["professionals"].as_array().unwrap().len(), 1);
    pro.get(
        &app,
        &format!("/api/agenda?from={MON}&professional_id={}", x.pro_a),
    )
    .await
    .status(403);
    pro.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.corte, &x.pro_a, MON, 840),
    )
    .await
    .status(403);
    // Sem a ação especial: nada de encaixe nem de mexer no passado; sem excluir.
    let mut fit = appt(&x.ana, &x.corte, &own, MON, 630);
    fit["fit_in"] = json!(true);
    assert_eq!(
        pro.post(&app, "/api/agenda/appointments", fit)
            .await
            .status(409)["error"],
        "rule"
    );
    let r = pro
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &x.corte, &own, "2020-01-06", 600),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    pro.delete(&app, &format!("/api/agenda/appointments/{mine}"))
        .await
        .status(403);
    pro.put(&app, "/api/agenda/settings", json!({}))
        .await
        .status(403);
    // Bloqueio do salão inteiro é só para quem vê todos.
    pro.post(
        &app,
        "/api/agenda/blocks",
        json!({"date":MON,"reason":"Folga"}),
    )
    .await
    .status(403);
    pro.post(
        &app,
        "/api/agenda/blocks",
        json!({"date":MON,"reason":"Médico","professional_id":own,"start_min":900,"end_min":960}),
    )
    .await
    .status(201);
}

/// AG-13: recurso físico com agenda própria e checagem de conflito.
#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn recursos_fisicos_sem_conflito(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ag-r").await;
    let x = setup(&app, &s).await;
    let r = s
        .post(
            &app,
            "/api/catalog/resources",
            json!({"name":"Sala de laser","kind":"room","quantity":1}),
        )
        .await
        .status(201)
        .clone();
    let sala = sid(&r[0]);
    let laser = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Depilação a laser","duration_min":60,"price_cents":15000,"resource_ids":[sala]}),
        )
        .await
        .status(201)
        .clone();
    let laser = sid(&laser);

    // Duas profissionais livres, uma sala só.
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &laser, &x.pro_a, MON, 540),
    )
    .await
    .status(201);
    let r = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &laser, &x.pro_b, MON, 570),
        )
        .await;
    let e = r.status(409).clone();
    assert_eq!(e["error"], "clash");
    assert!(
        e["message"]
            .as_str()
            .unwrap_or_default()
            .contains("Sala de laser"),
        "{e}"
    );
    // Serviço sem recurso não é afetado.
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &x.corte, &x.pro_b, MON, 570),
    )
    .await
    .status(201);
    // Encostado no fim do primeiro, pode.
    let d = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&x.ana, &laser, &x.pro_b, MON, 660),
        )
        .await
        .status(201)
        .clone();
    let item = sid(&d["appointment"]["items"][0]);
    // Arrastar para cima do outro uso da sala é recusado; com encaixe, passa.
    let r = s
        .post(
            &app,
            &format!("/api/agenda/items/{item}/move"),
            json!({"professional_id":x.pro_b,"date":MON,"start_min":780}),
        )
        .await;
    r.ok();
    s.post(
        &app,
        "/api/agenda/appointments",
        appt(&x.ana, &laser, &x.pro_a, MON, 660),
    )
    .await
    .status(201);
    let r = s
        .post(
            &app,
            &format!("/api/agenda/items/{item}/move"),
            json!({"professional_id":x.pro_b,"date":MON,"start_min":690}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "clash");
    s.post(
        &app,
        &format!("/api/agenda/items/{item}/move"),
        json!({"professional_id":x.pro_b,"date":MON,"start_min":690,"fit_in":true}),
    )
    .await
    .ok();

    // A disponibilidade já tira o horário em que a sala está tomada.
    let av = s
        .get(
            &app,
            &format!(
                "/api/agenda/availability?date={MON}&service_id={laser}&professional_id={}",
                x.pro_b
            ),
        )
        .await
        .ok()
        .clone();
    let starts: Vec<i64> = av[0]["starts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert!(!starts.contains(&540) && !starts.contains(&690));
    assert!(starts.contains(&840));
    // Agenda da sala no dia.
    let v = s
        .get(&app, &format!("/api/agenda/resources?from={MON}&to={MON}"))
        .await
        .ok()
        .clone();
    let list = v.as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|b| b["resource_id"] == sala.as_str()));
    assert_eq!(list[0]["start_min"], 540);
    assert_eq!(list[0]["professional_name"], "Ana Paula");
    assert_eq!(list[0]["service_name"], "Depilação a laser");
}
