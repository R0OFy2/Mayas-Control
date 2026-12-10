//! Clientes V1.5: termo de uso de imagem assinado e galeria de antes e
//! depois (CL-04); segmentação RFM (CL-08).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

const SIG: &str = "M10 10 L50 50 L90 20 L120 60";

fn token_of(url: &str) -> String {
    url.rsplit('/').next().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn termo_assinado_e_galeria(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("gal-a").await;
    let id = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Ana Clara Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));
    let photos = format!("/api/clients/{id}/files");
    // Sem termo, nada de antes e depois.
    app.upload(
        &photos,
        &s.token,
        Some("before"),
        "a.jpg",
        "image/jpeg",
        b"\xff\xd8a",
    )
    .await
    .status(409);
    let g = s
        .get(&app, &format!("/api/clients/{id}/gallery"))
        .await
        .ok()
        .clone();
    assert!(g["term"].is_null());

    // Link enviado por WhatsApp.
    let l = s
        .post(
            &app,
            &format!("/api/clients/{id}/image-term/link"),
            json!({"send":true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(l["queued"], true);
    let token = token_of(l["url"].as_str().unwrap());
    let page = app
        .call(
            Method::GET,
            &format!("/api/public/image-term/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(page["client_first_name"], "Ana");
    assert_eq!(page["options"].as_array().unwrap().len(), 2);
    assert!(
        page["options"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Ana Clara Souza")
    );
    // Assinatura vazia é recusada.
    let bad = app
        .call(
            Method::POST,
            &format!("/api/public/image-term/{token}"),
            None,
            Some(json!({"scope":"social","name":"Ana Clara Souza","signature":""})),
        )
        .await;
    assert_eq!(bad.status(400)["field"], "signature");
    let signed = app
        .call(
            Method::POST,
            &format!("/api/public/image-term/{token}"),
            None,
            Some(json!({"scope":"social","name":"Ana  Clara Souza","signature":SIG})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(signed["signer_name"], "Ana Clara Souza");
    assert_eq!(signed["term_hash"].as_str().unwrap().len(), 64);
    // Link usado não abre de novo.
    app.call(
        Method::GET,
        &format!("/api/public/image-term/{token}"),
        None,
        None,
    )
    .await
    .status(404);

    let g = s
        .get(&app, &format!("/api/clients/{id}/gallery"))
        .await
        .ok()
        .clone();
    assert_eq!(g["term"]["scope"], "social");
    let d = s
        .get(&app, &format!("/api/clients/{id}"))
        .await
        .ok()
        .clone();
    let image = d["consents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["purpose"] == "image")
        .unwrap()
        .clone();
    assert_eq!(image["granted"], true);

    // Fotos e par antes/depois.
    let before = app
        .upload(
            &photos,
            &s.token,
            Some("before"),
            "a.jpg",
            "image/jpeg",
            b"\xff\xd8a",
        )
        .await
        .status(201)
        .clone();
    let before = sid(&before[0]);
    let after = app
        .upload(
            &photos,
            &s.token,
            Some("after"),
            "d.jpg",
            "image/jpeg",
            b"\xff\xd8d",
        )
        .await
        .status(201)
        .clone();
    let after = sid(&after[0]);
    let other_before = app
        .upload(
            &photos,
            &s.token,
            Some("before"),
            "b.jpg",
            "image/jpeg",
            b"\xff\xd8b",
        )
        .await
        .status(201)
        .clone();
    let other_before = sid(&other_before[0]);
    // Antes com antes não forma par.
    s.put(
        &app,
        &format!("/api/clients/{id}/gallery/{before}"),
        json!({"pair_with": other_before}),
    )
    .await
    .status(409);
    let list = s
        .put(
            &app,
            &format!("/api/clients/{id}/gallery/{after}"),
            json!({"pair_with": before, "caption":"Mechas, 1ª sessão"}),
        )
        .await
        .ok()
        .clone();
    let find = |l: &Value, f: &str| {
        l.as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == f)
            .unwrap()
            .clone()
    };
    let (b, a) = (find(&list, &before), find(&list, &after));
    assert!(b["pair_id"].is_string());
    assert_eq!(a["pair_id"], b["pair_id"]);
    assert_eq!(a["caption"], "Mechas, 1ª sessão");
    // Trocar o par: o "antes" antigo fica sozinho.
    let list = s
        .put(
            &app,
            &format!("/api/clients/{id}/gallery/{after}"),
            json!({"pair_with": other_before, "caption":"Mechas"}),
        )
        .await
        .ok()
        .clone();
    assert!(find(&list, &before)["pair_id"].is_null());
    assert_eq!(
        find(&list, &after)["pair_id"],
        find(&list, &other_before)["pair_id"]
    );

    // Profissional que só vê as próprias clientes nem enxerga esta.
    let pro = app.member(&s, "professional", true).await;
    pro.delete(&app, &format!("/api/clients/{id}/image-term"))
        .await
        .status(404);

    // Revogação: fotos novas bloqueadas, histórico preservado.
    s.delete(&app, &format!("/api/clients/{id}/image-term"))
        .await
        .status(204);
    s.delete(&app, &format!("/api/clients/{id}/image-term"))
        .await
        .status(409);
    app.upload(
        &photos,
        &s.token,
        Some("after"),
        "x.jpg",
        "image/jpeg",
        b"\xff\xd8x",
    )
    .await
    .status(409);
    let g = s
        .get(&app, &format!("/api/clients/{id}/gallery"))
        .await
        .ok()
        .clone();
    assert!(g["term"].is_null());
    assert_eq!(g["history"].as_array().unwrap().len(), 1);
    assert!(g["history"][0]["revoked_at"].is_string());
    assert_eq!(g["photos"].as_array().unwrap().len(), 3);

    // Auditoria registra pedido, assinatura e revogação.
    let log = s
        .get(&app, "/api/audit?entity_type=client")
        .await
        .ok()
        .clone();
    let actions: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["action"].as_str())
        .collect();
    for a in [
        "client.image_term_requested",
        "client.image_term_signed",
        "client.image_term_revoked",
        "client.gallery_updated",
    ] {
        assert!(actions.contains(&a), "faltou {a}");
    }

    // Outro salão não vê a galeria.
    let other = app.signup("gal-b").await;
    other
        .get(&app, &format!("/api/clients/{id}/gallery"))
        .await
        .status(404);
}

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

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn segmentacao_rfm(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rfm-a").await;
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000}),
        )
        .await
        .status(201));
    let pro = s.get(&app, "/api/team/professionals").await.ok()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash = methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap();
    let mut clients = Vec::new();
    for (i, name) in ["Fiel", "Sumida", "Nova", "Média", "Outra"]
        .iter()
        .enumerate()
    {
        clients.push(sid(s
            .post(
                &app,
                "/api/clients",
                json!({"full_name":name,"phone":format!("(11) 9888{i}-0000")}),
            )
            .await
            .status(201)));
    }
    let bill = |client: String| {
        let s = &s;
        let app = &app;
        let corte = corte.clone();
        let pro = pro.clone();
        let cash = cash.clone();
        async move {
            let o = sid(s
                .post(
                    app,
                    "/api/orders",
                    json!({"client_id": client, "items":[{"kind":"service","service_id":corte,"professional_id":pro}]}),
                )
                .await
                .status(201));
            s.post(
                app,
                &format!("/api/orders/{o}/bill"),
                json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":10000}]}),
            )
            .await
            .ok();
            o
        }
    };
    // Fiel: 6 visitas recentes; Sumida: 4 visitas há 8 meses; Nova: 1 ontem;
    // Média: 2 há 3 meses; Outra: 1 há 6 meses.
    let mut plan: Vec<(usize, i64)> = Vec::new();
    for d in [1, 10, 20, 30, 40, 50] {
        plan.push((0, d));
    }
    for d in [240, 250, 260, 270] {
        plan.push((1, d));
    }
    plan.push((2, 1));
    plan.push((3, 90));
    plan.push((3, 100));
    plan.push((4, 180));
    for (c, days) in plan {
        let o = bill(clients[c].clone()).await;
        sql(
            &pool,
            &s,
            &format!(
                "UPDATE orders SET billed_at = now() - interval '{days} days' WHERE id = '{o}'"
            ),
        )
        .await;
    }
    // Comanda faturada há mais de um ano não conta.
    let old = bill(clients[4].clone()).await;
    sql(
        &pool,
        &s,
        &format!("UPDATE orders SET billed_at = now() - interval '400 days' WHERE id = '{old}'"),
    )
    .await;

    let seg = s
        .post(&app, "/api/clients/segments", json!({}))
        .await
        .ok()
        .clone();
    let rows = seg["segments"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    let total: i64 = rows.iter().map(|r| r["clients"].as_i64().unwrap()).sum();
    assert_eq!(total, 5);
    let count = |k: &str| {
        rows.iter().find(|r| r["segment"] == k).unwrap()["clients"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(count("champions"), 1);
    assert!(
        rows.iter()
            .all(|r| !r["label"].as_str().unwrap().is_empty())
    );
    assert!(
        rows.iter()
            .all(|r| !r["advice"].as_str().unwrap().is_empty())
    );

    // Filtro da lista e painel da cliente.
    let champs = s
        .get(&app, "/api/clients?segment=champions")
        .await
        .ok()
        .clone();
    assert_eq!(champs.as_array().unwrap().len(), 1);
    assert_eq!(champs[0]["full_name"], "Fiel");
    let d = s
        .get(&app, &format!("/api/clients/{}", clients[0]))
        .await
        .ok()
        .clone();
    assert_eq!(d["rfm"]["segment"], "champions");
    assert_eq!(d["rfm"]["frequency"], 6);
    assert_eq!(d["rfm"]["label"], "Campeãs");
    let sumida = s
        .get(&app, &format!("/api/clients/{}", clients[1]))
        .await
        .ok()
        .clone();
    assert!(["at_risk", "hibernating"].contains(&sumida["rfm"]["segment"].as_str().unwrap()));
    let outra = s
        .get(&app, &format!("/api/clients/{}", clients[4]))
        .await
        .ok()
        .clone();
    assert_eq!(
        outra["rfm"]["frequency"], 1,
        "a comanda de 400 dias ficou de fora"
    );

    // Profissional com escopo "só as suas" não vê segmentos nem o RFM.
    let p = app.member(&s, "professional", true).await;
    p.get(&app, "/api/clients/segments").await.status(403);

    // Auditoria do recálculo manual.
    let log = s.get(&app, "/api/audit").await.ok().clone();
    assert!(
        log.as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "client.segments_recomputed")
    );
}
