//! Recepção (AG-14, AG-16): link da tela, fila do dia, check-in por QR com
//! aviso à profissional, limite de tentativas e revogação.

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn checkin_por_qr_e_tela_da_recepcao(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("rec-a").await;
    let pro = app.member(&s, "professional", true).await;
    let own = pro.professional_id.clone().expect("profissional ligado");
    let corte = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":30,"price_cents":8000}),
        )
        .await
        .status(201)
        .clone();
    let corte = sid(&corte);
    let ana = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Ana Clara Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));
    let bia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Bia Lima","phone":"(11) 97777-6666"}),
        )
        .await
        .status(201));
    // Hoje, no fuso do salão (encaixe: não depende do expediente nem da hora do teste).
    let g = s.get(&app, "/api/agenda").await.ok().clone();
    let today = g["today"].as_str().unwrap().to_owned();
    let start = (g["now_min"].as_i64().unwrap() / 5 * 5).min(1380);
    let mk = |client: &str, at: i64| {
        json!({"client_id": client, "fit_in": true, "status": "confirmed",
               "items":[{"service_id":corte,"professional_id":own,"date":today,"start_min":at}]})
    };
    let a1 = s
        .post(&app, "/api/agenda/appointments", mk(&ana, start))
        .await
        .status(201)["ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let a2 = s
        .post(
            &app,
            "/api/agenda/appointments",
            mk(&bia, (start + 30).min(1410)),
        )
        .await
        .status(201)["ids"][0]
        .as_str()
        .unwrap()
        .to_owned();

    // Link da tela: só quem mexe em configurações cria.
    assert_eq!(
        s.get(&app, "/api/agenda/reception").await.ok()["active"],
        false
    );
    pro.post(&app, "/api/agenda/reception", json!({}))
        .await
        .status(403);
    let l = s
        .post(&app, "/api/agenda/reception", json!({}))
        .await
        .status(201)
        .clone();
    assert_eq!(l["active"], true);
    let token = l["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/recepcao/")
        .to_owned();
    assert!(
        s.get(&app, "/api/agenda/reception").await.ok()["url"].is_null(),
        "link só aparece uma vez"
    );

    // Tela pública: nome curto, sem telefone.
    let v = app
        .call(
            Method::GET,
            &format!("/api/public/reception/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    let txt = v.to_string();
    assert!(!txt.contains("98888") && !txt.contains("Souza"), "{txt}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["client"], "Ana S.");
    assert!(items.iter().all(|i| i["state"] != "waiting"));

    // O QR leva a outro link, que só faz check-in (não abre a fila).
    let ck = v["checkin_url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    assert_ne!(ck, token);
    assert!(v["checkin_qr_svg"].as_str().unwrap().starts_with("<?xml"));
    app.call(
        Method::GET,
        &format!("/api/public/reception/{ck}"),
        None,
        None,
    )
    .await
    .status(404);
    let p = app
        .call(
            Method::GET,
            &format!("/api/public/checkin/{ck}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert!(p["salon"].is_string());
    // Check-in com o celular em qualquer formato.
    let url = format!("/api/public/checkin/{ck}");
    let r = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"phone":"+55 11 98888-7777"})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["first_name"], "Ana");
    assert_eq!(r["starts"].as_array().unwrap().len(), 1);
    assert_eq!(r["already"], false);
    let again = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"phone":"11988887777"})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(again["already"], true);
    let d = s
        .get(&app, &format!("/api/agenda/appointments/{a1}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["status"], "waiting");
    let v = app
        .call(
            Method::GET,
            &format!("/api/public/reception/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    let w = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["client"] == "Ana S.")
        .unwrap()
        .clone();
    assert_eq!(w["state"], "waiting");
    assert_eq!(w["waiting_min"], 0);

    // A profissional recebe o aviso; a auditoria registra o check-in.
    let n = pro.get(&app, "/api/me/notifications").await.ok().clone();
    let n: Vec<_> = n
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["event"] == "client_arrived")
        .collect();
    assert_eq!(n.len(), 1);
    assert_eq!(n[0]["title"], "Ana Clara Souza chegou");
    let audit = s.get(&app, "/api/audit?q=checked_in").await.ok().clone();
    assert_eq!(audit.as_array().unwrap().len(), 1);

    // Telefone sem horário hoje; formato inválido.
    let r = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"phone":"(21) 90000-0000"})),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    app.call(Method::POST, &url, None, Some(json!({"phone":"123"})))
        .await
        .status(400);

    // Chegada marcada pela recepção também avisa a profissional.
    s.post(
        &app,
        &format!("/api/agenda/appointments/{a2}/status"),
        json!({"status":"waiting"}),
    )
    .await
    .ok();
    let n = pro.get(&app, "/api/me/notifications").await.ok().clone();
    let arrivals = n
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["event"] == "client_arrived")
        .count();
    assert_eq!(arrivals, 2);

    // Trocar o link derruba o anterior; revogar derruba tudo.
    let l2 = s
        .post(&app, "/api/agenda/reception", json!({}))
        .await
        .status(201)
        .clone();
    app.call(
        Method::GET,
        &format!("/api/public/reception/{token}"),
        None,
        None,
    )
    .await
    .status(404);
    let t2 = l2["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/recepcao/")
        .to_owned();
    app.call(
        Method::GET,
        &format!("/api/public/checkin/{ck}"),
        None,
        None,
    )
    .await
    .status(404);
    s.delete(&app, "/api/agenda/reception").await.ok();
    app.call(
        Method::GET,
        &format!("/api/public/reception/{t2}"),
        None,
        None,
    )
    .await
    .status(404);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn checkin_limita_tentativas(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("rec-b").await;
    let l = s
        .post(&app, "/api/agenda/reception", json!({}))
        .await
        .status(201)
        .clone();
    let token = l["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/recepcao/")
        .to_owned();
    let v = app
        .call(
            Method::GET,
            &format!("/api/public/reception/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    let ck = v["checkin_url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    let url = format!("/api/public/checkin/{ck}");
    for i in 0..20 {
        let phone = format!("(11) 9{:04}-0000", 1000 + i);
        app.call(Method::POST, &url, None, Some(json!({"phone": phone})))
            .await
            .status(409);
    }
    app.call(
        Method::POST,
        &url,
        None,
        Some(json!({"phone":"(11) 91111-1111"})),
    )
    .await
    .status(429);
}
