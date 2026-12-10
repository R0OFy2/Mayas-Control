//! Google e Instagram (MK-13): pendências para ligar cada canal, publicação
//! (simulada), links com a origem marcada e o booking server do Reserve with
//! Google (disponibilidade, reserva idempotente e cancelamento).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

const TOKEN: &str = "token-do-google-123456";

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":480,"end":1200}]);
    json!({"days":[day, day, day, day, day, day, day]})
}

fn app(pool: PgPool) -> TestApp {
    TestApp::with_config(
        pool,
        mayas_api::ApiConfig {
            cookie_secure: false,
            google_booking_token: Some(TOKEN.into()),
            ..mayas_api::ApiConfig::default()
        },
    )
}

fn page(pay_local: bool) -> Value {
    json!({
        "page": {"enabled": true, "about": "", "amenities": [], "photos": [], "show_reviews": false},
        "booking": {"enabled":true,"flow":"service_first","max_services":3,"deposit_bp":0,
                    "pay_local":pay_local,"pay_pix":!pay_local,"pay_card":false,"hold_min":30},
        "online_min_notice_min": 120, "online_max_days": 30, "online_cancel_hours": 12
    })
}

fn channel<'a>(v: &'a Value, c: &str) -> &'a Value {
    v["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["channel"] == c)
        .unwrap()
}

async fn google(app: &TestApp, method: &str, body: Value) -> Resp {
    app.call(
        Method::POST,
        &format!("/api/partners/google/v3/{method}"),
        Some(TOKEN),
        Some(body),
    )
    .await
}

/// Início (Unix) daqui a 2 dias às 10h no fuso do salão.
async fn start_in_two_days(pool: &PgPool, s: &Session, hour: i32) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let v: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM ((now() AT TIME ZONE timezone)::date + 2 + make_interval(hours => $1)) AT TIME ZONE timezone)::bigint FROM tenants",
    )
    .bind(hour)
    .fetch_one(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    v
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn canais_google_e_instagram(pool: PgPool) {
    let app = app(pool.clone());
    let s = app.signup("gi-a").await;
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

    // Tudo desligado; pendências listadas.
    let v = s.get(&app, "/api/listings").await.ok().clone();
    assert_eq!(v["merchant_id"], "gi-a");
    assert_eq!(v["booking_server"], true);
    assert_eq!(channel(&v, "instagram")["status"], "off");
    assert!(
        channel(&v, "google_booking")["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "Endereço completo com CEP")
    );
    // Sem página não liga; recepção não mexe.
    let r = s
        .put(&app, "/api/listings/settings", json!({"instagram": true}))
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("página")
    );
    app.member(&s, "reception", false)
        .await
        .put(&app, "/api/listings/settings", json!({"instagram": true}))
        .await
        .status(403);

    s.put(&app, "/api/public-page", page(true)).await.ok();
    let v = s
        .put(&app, "/api/listings/settings", json!({"instagram": true}))
        .await
        .ok()
        .clone();
    let ig = channel(&v, "instagram");
    assert_eq!(ig["status"], "live");
    assert!(
        ig["link"]
            .as_str()
            .unwrap()
            .ends_with("/s/gi-a?origem=instagram")
    );
    // Google precisa de endereço e telefone.
    let r = s
        .put(
            &app,
            "/api/listings/settings",
            json!({"instagram": true, "google_booking": true}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("endereço")
    );
    let mut c = s.get(&app, "/api/settings/company").await.ok().clone();
    c["phone"] = json!("(31) 3333-4444");
    c["address"] = json!({"cep":"30130-010","street":"Rua da Bahia","number":"1200","complement":"","district":"Centro","city":"Belo Horizonte","state":"MG"});
    s.put(&app, "/api/settings/company", c).await.ok();
    let v = s
        .put(
            &app,
            "/api/listings/settings",
            json!({"instagram": true, "google_booking": true, "google_profile": true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(channel(&v, "google_booking")["status"], "live");
    assert_eq!(channel(&v, "google_profile")["status"], "live");

    // Prévia do feed.
    let f = s.get(&app, "/api/listings/feed?days=3").await.ok().clone();
    assert_eq!(f["merchant"]["geo"]["address"]["postal_code"], "30130010");
    assert_eq!(f["services"][0]["price"]["price_micros"], 100_000_000);
    assert!(!f["availability"].as_array().unwrap().is_empty());

    // Booking server: sem token não entra.
    app.call(
        Method::POST,
        "/api/partners/google/v3/HealthCheck",
        Some("errado-errado-errado-1"),
        Some(json!({})),
    )
    .await
    .status(401);
    google(&app, "HealthCheck", json!({})).await.ok();
    let start = start_in_two_days(&pool, &s, 10).await;
    let slot = json!({"merchant_id":"gi-a","service_id":corte,"start_sec":start,"duration_sec":3600,
                      "resources":{"staff_id":pro}});
    let r = google(&app, "CheckAvailability", json!({"slot": slot}))
        .await
        .ok()
        .clone();
    assert_eq!(r["count_available"], 1);
    let r = google(
        &app,
        "BatchAvailabilityLookup",
        json!({"merchant_id":"gi-a","slot_time":[
            {"service_id":corte,"start_sec":start,"duration_sec":3600,"resource_ids":{"staff_id":pro}},
            {"service_id":corte,"start_sec":start + 7,"duration_sec":3600}
        ]}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(r["slot_time_availability"][0]["available"], true);
    assert_eq!(r["slot_time_availability"][1]["available"], false);

    // Reserva; a repetição com o mesmo token devolve a mesma.
    let req = json!({"slot": slot, "idempotency_token": "tok-1",
        "user_information": {"user_id":"g1","given_name":"Bruna","family_name":"Alves","telephone":"+5531977776666","email":"bruna@ex.com"}});
    let b1 = google(&app, "CreateBooking", req.clone())
        .await
        .ok()
        .clone();
    assert_eq!(b1["booking"]["status"], "CONFIRMED");
    let id = b1["booking"]["booking_id"].as_str().unwrap().to_owned();
    let b2 = google(&app, "CreateBooking", req).await.ok().clone();
    assert_eq!(b2["booking"]["booking_id"], json!(id));
    // Outro token no mesmo horário: ocupado.
    let b3 = google(
        &app,
        "CreateBooking",
        json!({"slot": slot, "idempotency_token": "tok-2",
               "user_information": {"given_name":"Outra","telephone":"+5531955554444"}}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(b3["booking_failure"]["cause"], "SLOT_UNAVAILABLE");
    let st = google(
        &app,
        "GetBookingStatus",
        json!({"merchant_id":"gi-a","booking_id":id}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(st["booking_status"], "CONFIRMED");
    // Aparece na agenda com origem Google; contagem por origem.
    let v = s.get(&app, "/api/listings").await.ok().clone();
    let g = v["origins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["origin"] == "google")
        .unwrap()
        .clone();
    assert_eq!(g["appointments"], 1);

    // Cancelar pelo Google (dentro do prazo).
    let u = google(
        &app,
        "UpdateBooking",
        json!({"booking":{"booking_id":id,"status":"CANCELED","slot":{"merchant_id":"gi-a"}}}),
    )
    .await
    .ok()
    .clone();
    assert_eq!(u["booking"]["status"], "CANCELED");

    // Reserva pela página vinda do Instagram fica com a origem.
    let r = app
        .call(
            Method::POST,
            "/api/public/salon/gi-a/book",
            None,
            Some(json!({"services":[corte],"professional_id":pro,
                "date": time_day(start), "start_min": 14 * 60, "name":"Carla Dias","phone":"(31) 98888-1111",
                "accept_terms": true, "pay":"local", "source":"instagram"})),
        )
        .await;
    r.status(201);
    let v = s.get(&app, "/api/listings").await.ok().clone();
    assert!(
        v["origins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["origin"] == "instagram" && o["appointments"] == 1)
    );

    // Pagamento antecipado obrigatório tira o Google do ar na próxima sincronização.
    s.put(&app, "/api/public-page", page(false)).await.ok();
    let v = s
        .post(&app, "/api/listings/sync", json!({}))
        .await
        .ok()
        .clone();
    let g = channel(&v, "google_booking");
    assert_eq!(g["status"], "error");
    assert!(g["error"].as_str().unwrap().contains("pagar no salão"));
    google(&app, "CheckAvailability", json!({"slot": slot}))
        .await
        .status(404);
    // Desligar sempre pode.
    let v = s
        .put(&app, "/api/listings/settings", json!({}))
        .await
        .ok()
        .clone();
    assert_eq!(channel(&v, "instagram")["status"], "off");
}

fn time_day(unix: i64) -> String {
    // A data local de "daqui a 2 dias" no fuso de São Paulo (UTC-3), às 10h.
    let t = time::OffsetDateTime::from_unix_timestamp(unix - 3 * 3600).unwrap();
    format!("{:04}-{:02}-{:02}", t.year(), u8::from(t.month()), t.day())
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn booking_server_desligado_sem_token(pool: PgPool) {
    let app = TestApp::new(pool);
    app.call(
        Method::POST,
        "/api/partners/google/v3/HealthCheck",
        Some(TOKEN),
        Some(json!({})),
    )
    .await
    .status(404);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn parceiro_recusa_o_cadastro(pool: PgPool) {
    let app = app(pool);
    let s = app.signup("gi-b").await;
    s.post(
        &app,
        "/api/team/professionals",
        json!({"display_name":"Ana","schedule":week()}),
    )
    .await
    .status(201);
    s.post(
        &app,
        "/api/catalog/services",
        json!({"name":"Corte","duration_min":60,"price_cents":10000}),
    )
    .await
    .status(201);
    s.put(&app, "/api/public-page", page(true)).await.ok();
    let mut c = s.get(&app, "/api/settings/company").await.ok().clone();
    c["name"] = json!("Recusar Salão");
    s.put(&app, "/api/settings/company", c).await.ok();
    let v = s
        .put(&app, "/api/listings/settings", json!({"instagram": true}))
        .await
        .ok()
        .clone();
    let ig = channel(&v, "instagram");
    assert_eq!(ig["status"], "error");
    assert!(ig["error"].as_str().unwrap().contains("recusou"));
}
