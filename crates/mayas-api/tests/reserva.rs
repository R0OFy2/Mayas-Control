//! Página do salão (MK-01), reserva online com serviços em sequência
//! (MK-02) e sinal por Pix/cartão que vira crédito (MK-03, FN-12).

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

async fn public_get(app: &TestApp, uri: &str) -> Resp {
    app.call(Method::GET, uri, None, None).await
}

async fn public_post(app: &TestApp, uri: &str, body: Value) -> Resp {
    app.call(Method::POST, uri, None, Some(body)).await
}

/// Dia daqui a 2 dias no fuso do salão (aaaa-mm-dd).
async fn in_two_days(pool: &PgPool, s: &Session) -> String {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let d: String = sqlx::query_scalar(
        "SELECT to_char((now() AT TIME ZONE timezone)::date + 2, 'YYYY-MM-DD') FROM tenants",
    )
    .fetch_one(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    d
}

fn settings(page_on: bool, booking: Value) -> Value {
    json!({
        "page": {"enabled": page_on, "about": "Salão de bairro desde 2010.", "amenities": ["Wi-Fi", "Café e água"],
                 "instagram": "@salao.ipe", "whatsapp": "(11) 95555-4444", "photos": [], "show_reviews": true},
        "booking": booking,
        "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
    })
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn pagina_reserva_e_sinal(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rs-a").await;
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
    let escova = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Escova","duration_min":30,"price_cents":5000}),
        )
        .await
        .status(201));
    let day = in_two_days(&pool, &s).await;

    // Desligada: sem página.
    public_get(&app, "/api/public/salon/rs-a").await.status(404);
    public_get(&app, "/api/public/salon/nao-existe")
        .await
        .status(404);

    // Configuração: validação e permissão.
    let r = s
        .put(
            &app,
            "/api/public-page",
            settings(
                true,
                json!({"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":3000,
                       "pay_local":true,"pay_pix":false,"pay_card":false,"hold_min":30}),
            ),
        )
        .await;
    assert_eq!(r.status(400)["field"], "deposit_bp");
    let rec = app.member(&s, "reception", false).await;
    rec.put(
        &app,
        "/api/public-page",
        settings(true, json!({"enabled": true})),
    )
    .await
    .status(403);
    let cfg = s
        .put(
            &app,
            "/api/public-page",
            settings(
                true,
                json!({"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":0,
                       "pay_local":true,"pay_pix":false,"pay_card":false,"hold_min":30}),
            ),
        )
        .await
        .ok()
        .clone();
    assert_eq!(cfg["page"]["instagram"], "salao.ipe");
    assert_eq!(cfg["page"]["whatsapp"], "+5511955554444");
    assert_eq!(cfg["online_services"], 2);
    assert!(cfg["url"].as_str().unwrap().ends_with("/s/rs-a"));

    // Página pública.
    let p = public_get(&app, "/api/public/salon/rs-a")
        .await
        .ok()
        .clone();
    assert_eq!(p["services"].as_array().unwrap().len(), 2);
    let ana = p["professionals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == json!(pro))
        .unwrap()
        .clone();
    assert_eq!(ana["service_ids"].as_array().unwrap().len(), 2);
    assert_eq!(p["hours"][1]["open"], "08:00");
    assert_eq!(p["booking"]["options"], json!(["local"]));
    assert_eq!(p["amenities"][1], "Café e água");

    // Horários para Corte + Escova (90 min, R$ 150).
    let slots = public_get(
        &app,
        &format!("/api/public/salon/rs-a/slots?date={day}&services={corte},{escova}&professional_id={pro}"),
    )
    .await
    .ok()
    .clone();
    assert_eq!(slots[0]["duration_min"], 90);
    assert_eq!(slots[0]["price_cents"], 15000);
    let starts = slots[0]["starts"].as_array().unwrap();
    assert!(starts.contains(&json!(600)));
    assert!(!starts.contains(&json!(1140)), "90 min não cabem às 19:00");
    // Fora do limite de dias: nada.
    let far = public_get(
        &app,
        &format!("/api/public/salon/rs-a/slots?date=2099-01-01&services={corte}"),
    )
    .await
    .ok()
    .clone();
    assert_eq!(far[0]["starts"].as_array().map_or(0, Vec::len), 0);

    // Reserva pagando no local.
    let book = |start: i64, pay: &'static str, phone: &'static str| {
        json!({"services":[corte, escova],"professional_id":pro,"date":day,"start_min":start,
               "name":"Beatriz Souza","phone":phone,"email":"bia@email.com",
               "marketing_opt_in":true,"accept_terms":true,"pay":pay})
    };
    let mut no_terms = book(600, "local", "(11) 98888-7777");
    no_terms["accept_terms"] = json!(false);
    public_post(&app, "/api/public/salon/rs-a/book", no_terms)
        .await
        .status(400);
    let r = public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(600, "local", "(11) 98888-7777"),
    )
    .await
    .status(201)
    .clone();
    let token = r["token"].as_str().unwrap().to_owned();
    // Mesmo horário de novo: ocupado.
    public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(600, "local", "(11) 97777-6666"),
    )
    .await
    .status(409);
    let v = public_get(&app, &format!("/api/public/appointment/{token}"))
        .await
        .ok()
        .clone();
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    assert_eq!(v["items"][1]["local_time"], "11:00");
    assert!(v["payment"].is_null());
    assert_eq!(v["can_confirm"], true);
    // Cliente criada com origem online e consentimento de marketing.
    let cl = s.get(&app, "/api/clients?q=Beatriz").await.ok().clone();
    let bia = cl[0].clone();
    assert_eq!(bia["origin"], "online", "{cl}");
    let consents = s
        .get(&app, &format!("/api/clients/{}/consents", sid(&bia)))
        .await
        .ok()
        .clone();
    assert!(consents.to_string().contains("marketing"), "{consents}");
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(n.to_string().contains("Nova reserva online"), "{n}");
    let ag = s
        .get(&app, &format!("/api/agenda?from={day}&to={day}"))
        .await
        .ok()
        .clone();
    assert_eq!(ag["items"][0]["origin"], "online");

    // Sinal de 30% por Pix (sem pagar no local).
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":false,"backdate_days":0,"lock_checked":true,"multiple_cash":true,"blind_close":true,"pix_key":"pix@salao.com.br"}))
        .await
        .ok();
    s.put(
        &app,
        "/api/public-page",
        settings(
            true,
            json!({"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":3000,
                   "pay_local":true,"pay_pix":true,"pay_card":true,"hold_min":30}),
        ),
    )
    .await
    .ok();
    let p = public_get(&app, "/api/public/salon/rs-a")
        .await
        .ok()
        .clone();
    assert_eq!(p["booking"]["options"], json!(["pix", "card"]));
    public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(780, "local", "(11) 98888-7777"),
    )
    .await
    .status(400);
    let r = public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(780, "pix", "(11) 98888-7777"),
    )
    .await
    .status(201)
    .clone();
    let t2 = r["token"].as_str().unwrap().to_owned();
    let v = public_get(&app, &format!("/api/public/appointment/{t2}"))
        .await
        .ok()
        .clone();
    assert_eq!(v["payment"]["status"], "pending");
    assert_eq!(v["payment"]["amount_cents"], 4500);
    assert!(v["payment"]["qr_svg"].as_str().unwrap().contains("<svg"));
    assert_eq!(v["can_confirm"], false);
    let v = public_post(
        &app,
        &format!("/api/public/appointment/{t2}"),
        json!({"action":"simulate_payment"}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(v["payment"]["status"], "paid");
    assert_eq!(v["status"], "confirmed");
    // Virou crédito da cliente e entrada no financeiro.
    let c = s
        .get(&app, &format!("/api/clients/{}", sid(&bia)))
        .await
        .ok()
        .clone();
    assert_eq!(c["balances"]["credit_cents"], 4500);
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let (kind, net, cat): (String, i64, String) = sqlx::query_as(
        "SELECT t.kind, t.net_cents, c.name FROM transactions t JOIN finance_categories c ON c.id = t.category_id
         WHERE t.description = 'Sinal de reserva online'",
    )
    .fetch_one(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!((kind.as_str(), net), ("entry", 4500));
    assert_eq!(cat, "Sinais de reservas online");
    // Pagar de novo não duplica.
    public_post(
        &app,
        &format!("/api/public/appointment/{t2}"),
        json!({"action":"simulate_payment"}),
    )
    .await
    .status(409);

    // Cartão (simulado).
    let r = public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(900, "card", "(11) 96666-5555"),
    )
    .await
    .status(201)
    .clone();
    let t3 = r["token"].as_str().unwrap().to_owned();
    let v = public_post(
        &app,
        &format!("/api/public/appointment/{t3}"),
        json!({"action":"simulate_payment"}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(v["payment"]["method"], "card");
    assert_eq!(v["status"], "confirmed");

    // Sinal não pago no prazo: horário liberado.
    let r = public_post(
        &app,
        "/api/public/salon/rs-a/book",
        book(1020, "pix", "(11) 94444-3333"),
    )
    .await
    .status(201)
    .clone();
    let t4 = r["token"].as_str().unwrap().to_owned();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    sqlx::query("UPDATE online_deposits SET expires_at = now() - interval '1 minute' WHERE status = 'pending'")
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let n = mayas_api::jobs::expire_deposits(&pool, "mayascontrol.com.br")
        .await
        .unwrap();
    assert_eq!(n, 1);
    let v = public_get(&app, &format!("/api/public/appointment/{t4}"))
        .await
        .ok()
        .clone();
    assert_eq!(v["status"], "cancelled");
    assert_eq!(v["payment"]["status"], "expired");
    let slots = public_get(
        &app,
        &format!("/api/public/salon/rs-a/slots?date={day}&services={corte}&professional_id={pro}"),
    )
    .await
    .ok()
    .clone();
    assert!(
        slots[0]["starts"]
            .as_array()
            .unwrap()
            .contains(&json!(1020))
    );

    // Foto da página.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44,
    ];
    let r = app
        .upload(
            "/api/public-page/photos",
            &s.token,
            None,
            "fachada.png",
            "image/png",
            png,
        )
        .await;
    let cfg = r.status(201).clone();
    let photo = cfg["page"]["photos"][0].as_str().unwrap().to_owned();
    let r = public_get(&app, &format!("/api/public/salon/rs-a/photos/{photo}")).await;
    assert_eq!(r.status.as_u16(), 200);
    assert_eq!(r.headers["content-type"], "image/png");
    public_get(
        &app,
        &format!("/api/public/salon/rs-a/photos/{}", uuid::Uuid::now_v7()),
    )
    .await
    .status(404);
    app.upload(
        "/api/public-page/photos",
        &s.token,
        None,
        "x.pdf",
        "application/pdf",
        b"%PDF",
    )
    .await
    .status(400);
}
