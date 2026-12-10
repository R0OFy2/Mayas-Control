//! Clientes (CL-01 a CL-07): cadastro, busca, escopo, duplicados, LGPD,
//! carteiras, ficha técnica, arquivos e importação.

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

async fn novo(app: &TestApp, s: &Session, body: Value) -> Value {
    s.post(app, "/api/clients", body).await.status(201).clone()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn cadastro_valida_e_normaliza(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-a").await;

    let r = s
        .post(&app, "/api/clients", json!({"full_name":"  "}))
        .await;
    assert_eq!(r.status(400)["field"], "full_name");
    let r = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Ana","phone":"123"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "phone");
    let r = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Ana","document":"111.111.111-11"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "document");
    let r = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Ana","email":"ana@"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "email");

    let c = novo(&app, &s, json!({
        "full_name":"  Ana   Paula Souza ", "phone":"(11) 98765-4321", "document":"529.982.247-25",
        "email":"Ana@Exemplo.com.br", "tags":["VIP"," vip ","VIP"], "instagram":"@ana.ps",
        "consents":[{"purpose":"marketing","granted":true}]
    })).await;
    assert_eq!(c["full_name"], "Ana Paula Souza");
    assert_eq!(c["phone"], "+5511987654321");
    assert_eq!(c["document"], "52998224725");
    assert_eq!(c["email"], "ana@exemplo.com.br");
    assert_eq!(c["instagram"], "ana.ps");
    assert_eq!(
        c["tags"].as_array().unwrap().len(),
        2,
        "VIP e vip são etiquetas distintas"
    );

    // O front manda campos vazios como null (inclusive a data).
    novo(
        &app,
        &s,
        json!({"full_name":"Com nulos","birthday":null,"phone":null,"email":null,
        "guardian_id":null,"address":{},"tags":[],"consents":[]}),
    )
    .await;
    let r = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Data ruim","birthday":"31/12/1990"}),
        )
        .await;
    r.status(400);

    // Busca por pedaço do nome sem acento e pelo final do telefone.
    let id = c["id"].as_str().unwrap();
    let found = s.get(&app, "/api/clients?q=paula").await;
    assert_eq!(found.ok().as_array().unwrap().len(), 1);
    let found = s.get(&app, "/api/clients?q=4321").await;
    assert_eq!(found.ok()[0]["id"], id);

    // Painel traz consentimento colhido no cadastro.
    let d = s.get(&app, &format!("/api/clients/{id}")).await;
    let consents = d.ok()["consents"].as_array().unwrap().clone();
    assert!(
        consents
            .iter()
            .any(|c| c["purpose"] == "marketing" && c["granted"] == true)
    );
    assert!(
        consents
            .iter()
            .any(|c| c["purpose"] == "image" && c["granted"] == false)
    );

    // Edição com versão velha é recusada.
    let ok = s
        .put(
            &app,
            &format!("/api/clients/{id}"),
            json!({"full_name":"Ana P. Souza","version":c["version"]}),
        )
        .await;
    ok.ok();
    let stale = s
        .put(
            &app,
            &format!("/api/clients/{id}"),
            json!({"full_name":"Outra","version":c["version"]}),
        )
        .await;
    stale.status(409);

    // Auditoria registra criação e edição.
    let log = s.get(&app, "/api/audit?entity_type=client").await;
    let actions: Vec<_> = log
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect();
    assert!(actions.contains(&"client.created".to_owned()));
    assert!(actions.contains(&"client.updated".to_owned()));
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_sem_ver_tudo_so_ve_os_seus(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("cli-b").await;
    let pro = app.member(&owner, "professional", true).await;
    novo(&app, &owner, json!({"full_name":"Cliente da Dona"})).await;
    let mine = novo(&app, &pro, json!({"full_name":"Cliente da Pro"})).await;

    let list = pro.get(&app, "/api/clients").await;
    let names: Vec<_> = list
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["full_name"].clone())
        .collect();
    assert_eq!(names, vec![json!("Cliente da Pro")]);
    assert_eq!(
        owner
            .get(&app, "/api/clients")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Não abre o cadastro alheio nem por id.
    let other = owner.get(&app, "/api/clients?q=dona").await.ok()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    pro.get(&app, &format!("/api/clients/{other}"))
        .await
        .status(404);
    pro.get(
        &app,
        &format!("/api/clients/{}", mine["id"].as_str().unwrap()),
    )
    .await
    .ok();

    // Ações especiais (mesclar, anonimizar, ajustar saldo) são negadas.
    pro.post(&app, &format!("/api/clients/{other}/anonymize"), json!({}))
        .await
        .status(403);
    pro.get(&app, "/api/clients/duplicates").await.status(403);
    pro.delete(&app, &format!("/api/clients/{other}"))
        .await
        .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn duplicados_e_mescla_movem_saldo_e_historico(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-c").await;
    let a = novo(
        &app,
        &s,
        json!({"full_name":"Bruna Lima","phone":"11 91234-5678"}),
    )
    .await;
    let b = novo(
        &app,
        &s,
        json!({"full_name":"Bruna L.","phone":"+55 (11) 91234-5678"}),
    )
    .await;
    novo(
        &app,
        &s,
        json!({"full_name":"Carla Dias","phone":"21 99999-0000"}),
    )
    .await;
    let (a, b) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());

    let d = s.get(&app, "/api/clients/duplicates").await;
    let pairs = d.ok().as_array().unwrap().clone();
    assert_eq!(pairs.len(), 1, "{pairs:?}");

    s.post(
        &app,
        &format!("/api/clients/{b}/ledger"),
        json!({"wallet":"credit","amount_cents":5000,"reason":"Sinal"}),
    )
    .await
    .status(201);
    s.post(
        &app,
        &format!("/api/clients/{b}/notes"),
        json!({"body":"Alergia a amônia","pinned":true}),
    )
    .await
    .status(201);

    s.post(&app, &format!("/api/clients/{b}/merge"), json!({"into": b}))
        .await
        .status(400);
    s.post(&app, &format!("/api/clients/{b}/merge"), json!({"into": a}))
        .await
        .ok();

    let da = s.get(&app, &format!("/api/clients/{a}")).await;
    let da = da.ok();
    assert_eq!(da["balances"]["credit_cents"], 5000);
    assert_eq!(da["pinned_notes"][0]["body"], "Alergia a amônia");
    s.get(&app, &format!("/api/clients/{b}")).await.status(404);
    assert!(
        s.get(&app, "/api/clients/duplicates")
            .await
            .ok()
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn carteira_nao_fica_negativa_e_exige_motivo(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-d").await;
    let c = novo(&app, &s, json!({"full_name":"Diana"})).await;
    let url = format!("/api/clients/{}/ledger", c["id"].as_str().unwrap());
    s.post(
        &app,
        &url,
        json!({"wallet":"credit","amount_cents":1000,"reason":" "}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &url,
        json!({"wallet":"credit","amount_cents":1000,"reason":"Troco"}),
    )
    .await
    .status(201);
    s.post(
        &app,
        &url,
        json!({"wallet":"credit","amount_cents":-1500,"reason":"Uso"}),
    )
    .await
    .status(409);
    let b = s.post(&app, &url, json!({"wallet":"cashback","amount_cents":300,"reason":"Campanha","expires_on":"2099-01-01"})).await;
    assert_eq!(b.status(201)["cashback_cents"], 300);
    let b = s
        .post(
            &app,
            &url,
            json!({"wallet":"debt","amount_cents":2500,"reason":"Fiado"}),
        )
        .await;
    assert_eq!(b.status(201)["debt_cents"], 2500);
    // Cashback vencido não conta.
    s.post(
        &app,
        &url,
        json!({"wallet":"cashback","amount_cents":700,"reason":"Velho","expires_on":"2000-01-01"}),
    )
    .await
    .status(201);
    let rows = s.get(&app, &url).await;
    assert_eq!(rows.ok().as_array().unwrap().len(), 4);
    let d = s
        .get(&app, &format!("/api/clients/{}", c["id"].as_str().unwrap()))
        .await;
    assert_eq!(d.ok()["balances"]["cashback_cents"], 300);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn lgpd_exporta_e_anonimiza(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-e").await;
    let c = novo(&app, &s, json!({"full_name":"Elisa Prado","phone":"11 97777-1111","email":"elisa@x.com.br","document":"529.982.247-25"})).await;
    let id = c["id"].as_str().unwrap();
    s.post(
        &app,
        &format!("/api/clients/{id}/notes"),
        json!({"body":"Prefere manhã"}),
    )
    .await
    .status(201);

    let e = s.get(&app, &format!("/api/clients/{id}/export")).await;
    let e = e.ok();
    assert_eq!(e["cliente"]["full_name"], "Elisa Prado");
    assert_eq!(e["anotacoes"][0]["body"], "Prefere manhã");

    s.post(&app, &format!("/api/clients/{id}/anonymize"), json!({}))
        .await
        .status(204);
    let d = s.get(&app, &format!("/api/clients/{id}")).await;
    let d = d.ok();
    assert_ne!(d["full_name"], "Elisa Prado");
    assert!(d["phone"].is_null() && d["email"].is_null() && d["document"].is_null());
    assert!(d["anonymized_at"].is_string());
    assert!(
        s.get(&app, "/api/clients?q=elisa")
            .await
            .ok()
            .as_array()
            .unwrap()
            .is_empty()
    );
    s.put(
        &app,
        &format!("/api/clients/{id}"),
        json!({"full_name":"Volta"}),
    )
    .await
    .status(409);

    // O registro de auditoria não guarda os dados apagados.
    let log = s.get(&app, &format!("/api/audit?entity_id={id}")).await;
    let anon = log
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "client.anonymized")
        .cloned()
        .unwrap();
    assert!(!anon.to_string().contains("Elisa"));
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn ficha_tecnica_e_dependentes(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-f").await;
    let mae = novo(&app, &s, json!({"full_name":"Fernanda Mãe"})).await;
    let mid = mae["id"].as_str().unwrap();
    novo(
        &app,
        &s,
        json!({"full_name":"Filha Pequena","guardian_id": mid}),
    )
    .await;

    s.post(
        &app,
        &format!("/api/clients/{mid}/sheets"),
        json!({"title":" "}),
    )
    .await
    .status(400);
    let r = s
        .post(
            &app,
            &format!("/api/clients/{mid}/sheets"),
            json!({
                "title":"Coloração raiz", "formula":"7.1 + 20 vol, 35 min",
                "products":[{"name":"Tinta 7.1","qty":"30 g"}], "notes":"Couro sensível"
            }),
        )
        .await;
    let sheet_id = r.status(201)[0]["id"].as_str().unwrap().to_owned();
    s.put(
        &app,
        &format!("/api/clients/{mid}/sheets/{sheet_id}"),
        json!({
            "title":"Coloração raiz", "formula":"7.1 + 20 vol, 40 min", "products":[]
        }),
    )
    .await
    .ok();

    let d = s.get(&app, &format!("/api/clients/{mid}")).await;
    let d = d.ok();
    assert_eq!(d["dependents"][0]["full_name"], "Filha Pequena");
    assert_eq!(d["last_sheet"]["formula"], "7.1 + 20 vol, 40 min");

    // Não pode ser responsável por si mesma.
    s.put(
        &app,
        &format!("/api/clients/{mid}"),
        json!({"full_name":"Fernanda Mãe","guardian_id":mid}),
    )
    .await
    .status(400);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn arquivos_respeitam_tipo_e_termo_de_imagem(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-g").await;
    let c = novo(&app, &s, json!({"full_name":"Gabi"})).await;
    let id = c["id"].as_str().unwrap();
    let url = format!("/api/clients/{id}/files");

    let r = app
        .upload(
            &url,
            &s.token,
            None,
            "x.exe",
            "application/x-msdownload",
            b"MZ",
        )
        .await;
    assert_eq!(r.status(400)["field"], "file");
    let r = app
        .upload(
            &url,
            &s.token,
            Some("before"),
            "antes.jpg",
            "image/jpeg",
            b"\xff\xd8jpeg",
        )
        .await;
    r.status(409);
    // Consentimento simples não basta: precisa do termo assinado (CL-04).
    s.post(
        &app,
        &format!("/api/clients/{id}/consents"),
        json!({"purpose":"image","granted":true}),
    )
    .await
    .status(409);
    let link = s
        .post(
            &app,
            &format!("/api/clients/{id}/image-term/link"),
            json!({}),
        )
        .await
        .ok()["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let token = link.rsplit('/').next().unwrap().to_owned();
    app.call(
        Method::POST,
        &format!("/api/public/image-term/{token}"),
        None,
        Some(json!({"scope":"internal","name":"Cliente Teste","signature":"M10 10 L50 50 L90 20 L120 60"})),
    )
    .await
    .ok();
    let r = app
        .upload(
            &url,
            &s.token,
            Some("before"),
            "antes.jpg",
            "image/jpeg",
            b"\xff\xd8jpeg",
        )
        .await;
    let fid = r.status(201)[0]["id"].as_str().unwrap().to_owned();

    let (st, bytes) = app.raw(&format!("/api/files/{fid}"), &s.token).await;
    assert_eq!(st, 200);
    assert_eq!(bytes, b"\xff\xd8jpeg");

    // Outro salão não enxerga o arquivo.
    let other = app.signup("cli-g2").await;
    let (st, _) = app.raw(&format!("/api/files/{fid}"), &other.token).await;
    assert_eq!(st, 404);

    s.delete(&app, &format!("/api/files/{fid}"))
        .await
        .status(204);
    assert!(s.get(&app, &url).await.ok().as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn importacao_pula_duplicados_e_relata_erros(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-h").await;
    novo(
        &app,
        &s,
        json!({"full_name":"Já Existe","phone":"11 95555-0000"}),
    )
    .await;
    let rows = json!([
        {"full_name":"Helena","phone":"11 95555-1111","birthday":"25/03/1990","credit_cents":2000},
        {"full_name":"Repetida","phone":"(11) 95555-0000"},
        {"full_name":"Data Ruim","birthday":"31/02/1990"},
        {"full_name":"","phone":"11 95555-2222"},
        {"full_name":"Isis","gender":"Feminino","debt_cents":1500}
    ]);
    let dry = s
        .post(
            &app,
            "/api/clients/import",
            json!({"rows": rows, "dry_run": true}),
        )
        .await;
    assert_eq!(dry.ok()["created"], 2);
    assert_eq!(
        s.get(&app, "/api/clients")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let r = s
        .post(&app, "/api/clients/import", json!({"rows": rows}))
        .await;
    let r = r.ok();
    assert_eq!(r["created"], 2);
    assert_eq!(r["skipped_duplicates"], 1);
    assert_eq!(r["errors"].as_array().unwrap().len(), 2);
    assert_eq!(r["errors"][0]["row"], 4);

    let helena = s.get(&app, "/api/clients?q=helena").await.ok()[0].clone();
    assert_eq!(helena["birthday"], "1990-03-25");
    let d = s
        .get(
            &app,
            &format!("/api/clients/{}", helena["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(d.ok()["balances"]["credit_cents"], 2000);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn etiquetas_em_massa(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cli-i").await;
    let a = novo(&app, &s, json!({"full_name":"Iara"})).await;
    let b = novo(&app, &s, json!({"full_name":"Ivone"})).await;
    let r = s
        .post(
            &app,
            "/api/clients/bulk-tag",
            json!({"ids":[a["id"], b["id"]], "tag":"Noivas", "add":true}),
        )
        .await;
    assert_eq!(r.ok(), &json!(2));
    let tags = s.get(&app, "/api/clients/tags").await;
    assert_eq!(tags.ok()[0], json!({"tag":"Noivas","count":2}));
    let f = s.get(&app, "/api/clients?tag=Noivas").await;
    assert_eq!(f.ok().as_array().unwrap().len(), 2);
    s.post(
        &app,
        "/api/clients/bulk-tag",
        json!({"ids":[a["id"]], "tag":"Noivas", "add":false}),
    )
    .await
    .ok();
    assert_eq!(
        s.get(&app, "/api/clients?tag=Noivas")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
