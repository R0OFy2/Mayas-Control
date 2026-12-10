//! Previsão de falta por cliente e exigência automática de sinal (AG-15).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":480,"end":1200}]);
    json!({"days":[day, day, day, day, day, day, day]})
}

fn appt(client: &str, service: &str, pro: &str, date: &str, start: i32) -> Value {
    json!({"client_id": client, "items":[{"service_id":service,"professional_id":pro,"date":date,"start_min":start}]})
}

/// Dia relativo a hoje no fuso do salão (aaaa-mm-dd).
async fn day(pool: &PgPool, s: &Session, offset: i32) -> String {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let d: String = sqlx::query_scalar(
        "SELECT to_char((now() AT TIME ZONE timezone)::date + $1, 'YYYY-MM-DD') FROM tenants",
    )
    .bind(offset)
    .fetch_one(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    d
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

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn previsao_e_sinal(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("pf-a").await;
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":week()}),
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
    let carla = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Carla Lima","phone":"(11) 97777-6666"}),
        )
        .await
        .status(201));

    // Histórico: Bia faltou 3 de 4; Carla veio nas 3.
    for (k, (client, status)) in [
        (&bia, "no_show"),
        (&bia, "no_show"),
        (&bia, "no_show"),
        (&bia, "billed"),
        (&carla, "billed"),
        (&carla, "billed"),
        (&carla, "billed"),
    ]
    .into_iter()
    .enumerate()
    {
        let d = day(&pool, &s, -10 - i32::try_from(k).unwrap() * 7).await;
        let id = s
            .post(
                &app,
                "/api/agenda/appointments",
                appt(client, &corte, &pro, &d, 600),
            )
            .await
            .status(201)["ids"][0]
            .as_str()
            .unwrap()
            .to_owned();
        sql(
            &pool,
            &s,
            &format!("UPDATE appointments SET status = '{status}' WHERE id = $1"),
            &id,
        )
        .await;
    }

    // Regras: desligadas por padrão, validação, permissão e auditoria.
    let v = s.get(&app, "/api/agenda/noshow").await.ok().clone();
    assert_eq!(v["settings"]["enabled"], false);
    assert_eq!(v["pix_ready"], false);
    let r = s
        .put(
            &app,
            "/api/agenda/noshow",
            json!({"enabled":true,"threshold_bp":3300,"deposit_bp":3000,"min_visits":2,"auto_request":false}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "threshold_bp");
    let rec = app.member(&s, "reception", false).await;
    rec.put(&app, "/api/agenda/noshow", json!({"enabled": true}))
        .await
        .status(403);
    let on = json!({"enabled":true,"threshold_bp":3000,"deposit_bp":3000,"min_visits":2,"auto_request":false});
    let v = s.put(&app, "/api/agenda/noshow", on).await.ok().clone();
    assert_eq!(v["settings"]["enabled"], true);
    assert_eq!(v["salon_total"], 7);
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action = 'agenda.noshow_updated'"
        )
        .await,
        1
    );

    // Agendamento futuro da Bia: a grade marca risco alto.
    let d2 = day(&pool, &s, 2).await;
    let c = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&bia, &corte, &pro, &d2, 600),
        )
        .await
        .status(201)
        .clone();
    assert!(
        c["deposit_requested_cents"].is_null(),
        "pedido automático desligado"
    );
    let a1 = c["ids"][0].as_str().unwrap().to_owned();
    let cc = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&carla, &corte, &pro, &d2, 720),
        )
        .await
        .status(201)
        .clone();
    let a_carla = cc["ids"][0].as_str().unwrap().to_owned();
    let g = s
        .get(&app, &format!("/api/agenda?from={d2}&to={d2}"))
        .await
        .ok()
        .clone();
    let marks = g["risk"].as_array().unwrap();
    assert_eq!(marks.len(), 1, "só a Bia aparece: {marks:?}");
    assert_eq!(marks[0]["appointment_id"], json!(a1));
    assert_eq!(marks[0]["band"], "high");

    // Detalhe do risco, com os motivos.
    let r = s
        .get(&app, &format!("/api/agenda/appointments/{a1}/risk"))
        .await
        .ok()
        .clone();
    assert_eq!(r["band"], "high");
    assert_eq!(r["requires_deposit"], true);
    assert_eq!(r["deposit_cents"], 3000);
    assert_eq!(r["reasons"][0], "3 faltas em 4 agendamentos");
    assert_eq!(r["history"]["no_show"], 3);
    let rc = s
        .get(&app, &format!("/api/agenda/appointments/{a_carla}/risk"))
        .await
        .ok()
        .clone();
    assert_eq!(rc["band"], "low");
    assert_eq!(rc["requires_deposit"], false);

    // Pedir sinal: sem Pix configurado não dá; com Pix, cobra e manda o link.
    let r = s
        .post(
            &app,
            &format!("/api/agenda/appointments/{a1}/deposit"),
            json!({"method":"pix"}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":false,"backdate_days":0,"lock_checked":true,"multiple_cash":true,"blind_close":true,"pix_key":"pix@salao.com.br"}))
        .await
        .ok();
    rec.post(
        &app,
        &format!("/api/agenda/appointments/{a1}/deposit"),
        json!({"method":"pix"}),
    )
    .await
    .ok();
    let r = s
        .post(
            &app,
            &format!("/api/agenda/appointments/{a1}/deposit"),
            json!({"method":"pix"}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("aberta")
    );
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM outbound_messages WHERE kind = 'deposit' AND body LIKE '%sinal de R$ 30,00%'"
        )
        .await,
        1
    );
    let r = s
        .get(&app, &format!("/api/agenda/appointments/{a1}/risk"))
        .await
        .ok()
        .clone();
    assert_eq!(r["deposit"]["status"], "pending");
    assert_eq!(r["deposit"]["amount_cents"], 3000);

    // Pedido automático ao marcar pela recepção.
    let mut on = json!({"enabled":true,"threshold_bp":3000,"deposit_bp":5000,"min_visits":2,"auto_request":true});
    s.put(&app, "/api/agenda/noshow", on.clone()).await.ok();
    let c = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&bia, &corte, &pro, &d2, 840),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(c["deposit_requested_cents"], 5000);
    let c = s
        .post(
            &app,
            "/api/agenda/appointments",
            appt(&carla, &corte, &pro, &d2, 960),
        )
        .await
        .status(201)
        .clone();
    assert!(c["deposit_requested_cents"].is_null());

    // Sinal pedido depois de marcar que vence: o horário continua e a equipe é avisada.
    sql(
        &pool,
        &s,
        "UPDATE online_deposits SET expires_at = now() - interval '1 minute' WHERE appointment_id = $1",
        &a1,
    )
    .await;
    mayas_api::jobs::expire_deposits(&pool, "mayascontrol.com.br")
        .await
        .unwrap();
    let a = s
        .get(&app, &format!("/api/agenda/appointments/{a1}"))
        .await
        .ok()
        .clone();
    assert_eq!(a["status"], "unconfirmed");
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'appointment.deposit_expired'"
        )
        .await,
        1
    );

    // Reserva online: Bia não pode escolher pagar no salão; Carla pode.
    on["auto_request"] = json!(false);
    s.put(&app, "/api/agenda/noshow", on).await.ok();
    s.put(
        &app,
        "/api/public-page",
        json!({
            "page": {"enabled": true, "about": "", "amenities": [], "photos": [], "show_reviews": false},
            "booking": {"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":0,
                        "pay_local":true,"pay_pix":true,"pay_card":false,"hold_min":30},
            "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
        }),
    )
    .await
    .ok();
    let d3 = day(&pool, &s, 3).await;
    let book = |start: i64, pay: &str, phone: &str| {
        json!({"services":[corte],"professional_id":pro,"date":d3,"start_min":start,
               "name":"Cliente","phone":phone,"marketing_opt_in":false,"accept_terms":true,"pay":pay})
    };
    let r = app
        .call(
            Method::POST,
            "/api/public/salon/pf-a/book",
            None,
            Some(book(600, "local", "(11) 98888-7777")),
        )
        .await;
    assert_eq!(r.status(400)["field"], "deposit_required");
    app.call(
        Method::POST,
        "/api/public/salon/pf-a/book",
        None,
        Some(book(600, "pix", "(11) 98888-7777")),
    )
    .await
    .status(201);
    app.call(
        Method::POST,
        "/api/public/salon/pf-a/book",
        None,
        Some(book(720, "local", "(11) 97777-6666")),
    )
    .await
    .status(201);
}
