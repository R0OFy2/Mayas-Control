//! Anamneses e documentos (AN-01 a AN-03): construtor de modelos, link para
//! a cliente preencher e assinar no celular, documentos com variáveis, PDF,
//! cifra em repouso e LGPD.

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

async fn client(app: &TestApp, s: &Session) -> String {
    sid(s
        .post(
            app,
            "/api/clients",
            json!({"full_name": "Mariana Costa", "phone": "(11) 98765-4321", "document": "52998224725", "birthday": "1990-05-02"}),
        )
        .await
        .status(201))
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn modelos_de_anamnese(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("an-a").await;
    // Primeira abertura cria os três modelos prontos, uma vez só.
    let list = s.get(&app, "/api/form-templates").await.ok().clone();
    assert_eq!(list.as_array().unwrap().len(), 3);
    assert_eq!(
        s.get(&app, "/api/form-templates")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let vars = s
        .get(&app, "/api/form-templates/variables")
        .await
        .ok()
        .clone();
    assert!(vars.as_array().unwrap().iter().any(|v| v["key"] == "cpf"));

    // Construtor: valida pergunta vazia, opções e variáveis.
    let bad = json!({"kind":"anamnesis","name":"Sobrancelha","fields":[{"id":"a","kind":"choice","label":"Tipo","options":["Só uma"]}]});
    let e = s
        .post(&app, "/api/form-templates", bad)
        .await
        .status(400)
        .clone();
    assert_eq!(e["field"], "fields");
    assert!(e["message"].as_str().unwrap().starts_with("Item 1:"));
    s.post(
        &app,
        "/api/form-templates",
        json!({"kind":"anamnesis","name":"X","fields":[]}),
    )
    .await
    .status(400);
    s.post(&app, "/api/form-templates", json!({"kind":"x","name":"X"}))
        .await
        .status(400);
    let e = s
        .post(&app, "/api/form-templates", json!({"kind":"document","name":"Termo","body":"Eu, {cliente}, autorizo {foo} e mais texto aqui."}))
        .await
        .status(400)
        .clone();
    assert_eq!(e["field"], "body");
    let t = s
        .post(
            &app,
            "/api/form-templates",
            json!({"kind":"anamnesis","name":"Sobrancelha","description":"Design e henna","fields":[
                {"id":"s","kind":"section","label":"Saúde","required":true},
                {"id":"al","kind":"yes_no","label":"Alergia a henna?","required":true,"detail_on_yes":true,"alert":true},
                {"id":"t","kind":"choice","label":"Formato","options":["Reto","Arqueado"," arqueado "]}
            ]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(t["fields"][0]["required"], false);
    assert_eq!(t["fields"][2]["options"].as_array().unwrap().len(), 2);
    // Nome repetido entre os ativos.
    let dup = json!({"kind":"anamnesis","name":"sobrancelha","fields":[{"id":"a","kind":"text","label":"Nome"}]});
    assert_eq!(
        s.post(&app, "/api/form-templates", dup).await.status(400)["field"],
        "name"
    );
    // Editar com versão velha dá conflito; arquivar e duplicar.
    let id = sid(&t);
    let mut up = t.clone();
    up["name"] = json!("Sobrancelha e cílios");
    up["version"] = json!(t["version"]);
    let up = s
        .put(&app, &format!("/api/form-templates/{id}"), up)
        .await
        .ok()
        .clone();
    assert_eq!(up["name"], "Sobrancelha e cílios");
    s.put(
        &app,
        &format!("/api/form-templates/{id}"),
        json!({"name":"Y","fields":t["fields"],"version":t["version"]}),
    )
    .await
    .status(409);
    let copy = s
        .post(
            &app,
            &format!("/api/form-templates/{id}/duplicate"),
            json!({}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(copy["name"], "Sobrancelha e cílios (cópia)");
    let arch = s
        .put(
            &app,
            &format!("/api/form-templates/{id}"),
            json!({"name":up["name"],"fields":up["fields"],"active":false,"version":up["version"]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(arch["active"], false);
    let audit = s
        .get(&app, "/api/audit?entity_type=form_template")
        .await
        .ok()
        .to_string();
    assert!(audit.contains("form_template.archived") && audit.contains("form_template.created"));

    // Prévia com dados de exemplo e com a cliente.
    let p = s
        .post(
            &app,
            "/api/form-templates/preview",
            json!({"body":"Eu, {cliente}, CPF {cpf}, no {salao}, em {data}."}),
        )
        .await
        .ok()
        .clone();
    assert!(
        p["text"]
            .as_str()
            .unwrap()
            .starts_with("Eu, Mariana Costa, CPF 529.982.247-25")
    );
    let c = client(&app, &s).await;
    let p = s
        .post(
            &app,
            "/api/form-templates/preview",
            json!({"body":"Eu, {cliente}, de {endereco}, CPF {cpf}.","client_id": c}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(p["missing"], json!(["endereco"]));

    // Permissões: recepção lê modelos mas não edita.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/form-templates").await.ok();
    rec.post(
        &app,
        "/api/form-templates",
        json!({"kind":"anamnesis","name":"Z","fields":[{"id":"a","kind":"text","label":"Nome"}]}),
    )
    .await
    .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn ficha_preenchida_e_assinada_pelo_link(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("an-b").await;
    let c = client(&app, &s).await;
    let tpls = s.get(&app, "/api/form-templates").await.ok().clone();
    let capilar = tpls
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Anamnese capilar")
        .unwrap()
        .clone();
    let termo = tpls
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "document")
        .unwrap()
        .clone();

    // Envio por WhatsApp.
    let r = s
        .post(
            &app,
            &format!("/api/clients/{c}/forms"),
            json!({"template_id": capilar["id"], "send": true}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(r["queued"], true);
    assert_eq!(r["form"]["status"], "pending");
    assert!(r["form"]["sent_at"].is_string());
    let fid = r["form"]["id"].as_str().unwrap().to_owned();
    let token = token_of(r["url"].as_str().unwrap());
    let page = app
        .call(
            Method::GET,
            &format!("/api/public/client-form/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(page["title"], "Anamnese capilar");
    assert_eq!(page["client_name"], "Mariana Costa");
    assert!(page["fields"].as_array().unwrap().len() > 5);
    app.call(Method::GET, "/api/public/client-form/naoexiste", None, None)
        .await
        .status(404);

    // Obrigatória sem resposta, opção inválida, assinatura vazia.
    let url = format!("/api/public/client-form/{token}/sign");
    let mut answers = json!({
        "nasc": {"date": "1990-05-02"},
        "gest": {"yes": false},
        "alerg": {"yes": true, "detail": "Amônia"},
        "med": {"yes": false},
        "couro": {"yes": false},
        "quim": {"choices": ["Coloração", "Henna"]},
    });
    let e = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"answers": answers, "name": "Mariana Costa", "signature": SIG})),
        )
        .await
        .status(400)
        .clone();
    assert_eq!(e["field"], "answers");
    assert!(e["message"].as_str().unwrap().contains("Tipo de cabelo"));
    answers["tipo"] = json!({"choices": ["Liso", "Crespo"]});
    let e = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"answers": answers, "name": "Mariana Costa", "signature": SIG})),
        )
        .await
        .status(400)
        .clone();
    assert!(e["message"].as_str().unwrap().contains("só uma"));
    answers["tipo"] = json!({"choices": ["Cacheado"]});
    app.call(
        Method::POST,
        &url,
        None,
        Some(json!({"answers": answers, "name": "Mariana Costa", "signature": ""})),
    )
    .await
    .status(400);
    let signed = app
        .call(
            Method::POST,
            &url,
            None,
            Some(json!({"answers": answers, "name": "Mariana  Costa", "signature": SIG})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(signed["status"], "signed");
    assert_eq!(signed["signer_name"], "Mariana Costa");
    assert_eq!(signed["content_hash"].as_str().unwrap().len(), 64);
    assert!(
        signed["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["answer"] == "Sim. Amônia" && l["alert"] == true)
    );
    // Não assina de novo; o link ainda abre para conferir.
    app.call(
        Method::POST,
        &url,
        None,
        Some(json!({"answers": answers, "name": "Mariana Costa", "signature": SIG})),
    )
    .await
    .status(409);
    app.call(
        Method::GET,
        &format!("/api/public/client-form/{token}"),
        None,
        None,
    )
    .await
    .ok();

    // Cifrado no banco: o texto da resposta não aparece em claro.
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let raw: (Option<Vec<u8>>, i32) =
        sqlx::query_as("SELECT answers_enc, alert_count FROM client_forms WHERE id = $1::uuid")
            .bind(&fid)
            .fetch_one(tx.conn())
            .await
            .unwrap();
    let enc = raw.0.unwrap();
    assert!(
        !enc.windows(6)
            .any(|w| w == b"Am\xc3\xb4ni" || w == b"Amonia")
    );
    assert_eq!(
        raw.1, 1,
        "só a alergia é pergunta de alerta respondida com sim"
    );
    // Assinada não muda, nem por SQL direto.
    let err = sqlx::query("UPDATE client_forms SET alert_count = 0 WHERE id = $1::uuid")
        .bind(&fid)
        .execute(tx.conn())
        .await;
    assert!(err.is_err());
    drop(tx);

    // Ficha da cliente: alertas no topo, leitura auditada, consentimento registrado.
    let list = s
        .get(&app, &format!("/api/clients/{c}/forms"))
        .await
        .ok()
        .clone();
    assert_eq!(list["forms"][0]["status"], "signed");
    assert!(
        list["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str().unwrap().contains("Amônia"))
    );
    let d = s
        .get(&app, &format!("/api/client-forms/{fid}"))
        .await
        .ok()
        .clone();
    assert!(
        d["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["label"] == "Tipo de cabelo" && l["answer"] == "Cacheado")
    );
    let audit = s
        .get(&app, "/api/audit?action=client_form.viewed")
        .await
        .ok()
        .to_string();
    assert!(audit.contains("client_form.viewed"));
    let consents = s
        .get(&app, &format!("/api/clients/{c}/consents"))
        .await
        .ok()
        .to_string();
    assert!(consents.contains("health_data"));
    // Cancelar assinada não pode.
    let e = s
        .post(
            &app,
            &format!("/api/client-forms/{fid}/cancel"),
            json!({"reason":"engano"}),
        )
        .await
        .status(409)
        .clone();
    assert!(e["message"].as_str().unwrap().contains("prova"));

    // PDF da ficha assinada.
    let (st, h, pdf) = app
        .bytes(
            Method::GET,
            &format!("/api/client-forms/{fid}/pdf"),
            &s.token,
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(h["content-type"], "application/pdf");
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(
        pdf.windows(5).any(|w| w == b"Am\xf4ni"),
        "acento em WinAnsi"
    );
    let (st, _, _) = app
        .bytes(
            Method::GET,
            &format!("/api/public/client-form/{token}/pdf"),
            "x",
        )
        .await;
    assert_eq!(st, 200);

    // Documento com variáveis e atendimento escolhido.
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name": "Ana Lima"}),
        )
        .await
        .status(201));
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Coloração","duration_min":60,"price_cents":28000}),
        )
        .await
        .status(201));
    let appt = s
        .post(
            &app,
            "/api/agenda/appointments",
            json!({"client_id": c, "items":[{"service_id": svc, "professional_id": pro, "date": "2030-01-07", "start_min": 600}]}),
        )
        .await;
    let appt_id = Some(
        appt.status(201)["appointment"]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let r = s
        .post(
            &app,
            &format!("/api/clients/{c}/forms"),
            json!({"template_id": termo["id"], "appointment_id": appt_id}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(r["queued"], false);
    let missing: Vec<String> = serde_json::from_value(r["missing"].clone()).unwrap();
    if appt_id.is_some() {
        assert!(!missing.contains(&"servico".to_owned()));
    }
    assert!(
        missing.contains(&"cnpj".to_owned()),
        "salão sem CNPJ cadastrado"
    );
    let doc_id = r["form"]["id"].as_str().unwrap().to_owned();
    let d = s
        .get(&app, &format!("/api/client-forms/{doc_id}"))
        .await
        .ok()
        .clone();
    let body = d["body"].as_str().unwrap();
    assert!(body.contains("Eu, Mariana Costa, CPF 529.982.247-25"));
    if appt_id.is_some() {
        assert!(body.contains("procedimento Coloração, realizado por Ana Lima"));
        assert!(body.contains("R$ 280,00"));
    }
    // Novo link, cancelar pendente com motivo.
    let l = s
        .post(
            &app,
            &format!("/api/client-forms/{doc_id}/link"),
            json!({"send": false}),
        )
        .await
        .ok()
        .clone();
    let t2 = token_of(l["url"].as_str().unwrap());
    let pg = app
        .call(
            Method::GET,
            &format!("/api/public/client-form/{t2}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert!(pg["body"].as_str().unwrap().contains("Mariana Costa"));
    s.post(
        &app,
        &format!("/api/client-forms/{doc_id}/cancel"),
        json!({"reason":"x"}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &format!("/api/client-forms/{doc_id}/cancel"),
        json!({"reason":"Gerado por engano"}),
    )
    .await
    .ok();
    app.call(
        Method::GET,
        &format!("/api/public/client-form/{t2}"),
        None,
        None,
    )
    .await
    .status(404);

    // Modelo arquivado não gera ficha nova.
    let mut arch = capilar.clone();
    arch["active"] = json!(false);
    s.put(
        &app,
        &format!("/api/form-templates/{}", capilar["id"].as_str().unwrap()),
        arch,
    )
    .await
    .ok();
    s.post(
        &app,
        &format!("/api/clients/{c}/forms"),
        json!({"template_id": capilar["id"]}),
    )
    .await
    .status(400);

    // Cliente sem celular: envio por WhatsApp recusado, link para o tablet funciona.
    let semcel = sid(s
        .post(&app, "/api/clients", json!({"full_name": "Beatriz Souza"}))
        .await
        .status(201));
    let e = s
        .post(
            &app,
            &format!("/api/clients/{semcel}/forms"),
            json!({"template_id": termo["id"], "send": true}),
        )
        .await
        .status(409)
        .clone();
    assert!(e["message"].as_str().unwrap().contains("tablet"));

    // LGPD: anonimizar apaga o conteúdo das fichas.
    s.post(&app, &format!("/api/clients/{c}/anonymize"), json!({}))
        .await
        .ok();
    let d = s.get(&app, &format!("/api/client-forms/{fid}")).await;
    {
        let d = d.ok();
        assert!(d["form"]["erased_at"].is_string());
        assert!(
            d["lines"]
                .as_array()
                .unwrap()
                .iter()
                .all(|l| l["answer"] == "")
        );
    }
    let (st, _, _) = app
        .bytes(
            Method::GET,
            &format!("/api/client-forms/{fid}/pdf"),
            &s.token,
        )
        .await;
    assert_ne!(st, 200);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn fichas_isoladas_por_salao_e_escopo(pool: PgPool) {
    let app = TestApp::new(pool);
    let a = app.signup("an-c").await;
    let b = app.signup("an-d").await;
    let c = client(&app, &a).await;
    let tpl = a.get(&app, "/api/form-templates").await.ok()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = a
        .post(
            &app,
            &format!("/api/clients/{c}/forms"),
            json!({"template_id": tpl}),
        )
        .await
        .status(201)
        .clone();
    let fid = r["form"]["id"].as_str().unwrap().to_owned();
    // Outro salão não vê a ficha, a cliente nem o modelo.
    b.get(&app, &format!("/api/client-forms/{fid}"))
        .await
        .status(404);
    b.get(&app, &format!("/api/clients/{c}/forms"))
        .await
        .status(404);
    b.post(
        &app,
        &format!("/api/clients/{c}/forms"),
        json!({"template_id": tpl}),
    )
    .await
    .status(404);
    let theirs = b.get(&app, "/api/form-templates").await.ok().clone();
    assert!(
        theirs
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"] != tpl.as_str())
    );
}
