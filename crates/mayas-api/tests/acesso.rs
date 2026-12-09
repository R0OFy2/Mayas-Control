//! Cadastro, login, sessões, permissões (CF-02), configurações (CF-01/03),
//! equipe (CO-01) e auditoria (PL-01).

mod common;

use common::*;
use serde_json::json;

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn cadastro_cria_salao_em_teste_e_ja_entra(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("ipe-roxo").await;
    assert_eq!(s.me["tenant"]["status"], "trial");
    assert_eq!(s.me["user"]["role"], "owner");
    assert_eq!(s.me["is_owner"], true);
    assert!(s.professional_id.is_some(), "o dono também atende");
    let me = s.get(&app, "/api/auth/me").await;
    assert_eq!(me.ok()["tenant"]["slug"], "ipe-roxo");

    // Endereço repetido é recusado com o campo certo.
    let r = app
        .call(
            axum::http::Method::POST,
            "/api/auth/signup",
            None,
            Some(
                json!({"salon_name":"Outro","slug":"ipe-roxo","owner_name":"X",
                "email":"x@x.com.br","password":PASSWORD,"accept_terms":true}),
            ),
        )
        .await;
    assert_eq!(r.status(400)["field"], "slug");
    let avail = app
        .call(
            axum::http::Method::GET,
            "/api/auth/slug-available?slug=ipe-roxo",
            None,
            None,
        )
        .await;
    assert_eq!(avail.ok()["available"], false);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn cadastro_exige_termos_e_senha_forte(pool: PgPool) {
    let app = TestApp::new(pool);
    let base = json!({"salon_name":"S","slug":"salao-s","owner_name":"X","email":"x@x.com.br",
        "password":"12345678","accept_terms":true});
    let r = app
        .call(
            axum::http::Method::POST,
            "/api/auth/signup",
            None,
            Some(base.clone()),
        )
        .await;
    assert_eq!(r.status(400)["field"], "password");
    let mut b = base;
    b["password"] = json!(PASSWORD);
    b["accept_terms"] = json!(false);
    let r = app
        .call(axum::http::Method::POST, "/api/auth/signup", None, Some(b))
        .await;
    assert_eq!(r.status(400)["field"], "accept_terms");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn login_logout_e_forca_bruta(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signup("salao-a").await;
    app.login("dona@salao-a.com.br", "errada-123")
        .await
        .status(400);
    let ok = app.login("DONA@salao-a.com.br", PASSWORD).await;
    ok.status(200);
    let cookie = ok.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Lax"));
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("mayas_session=");
    app.call(axum::http::Method::GET, "/api/auth/me", Some(token), None)
        .await
        .status(200);
    app.call(
        axum::http::Method::POST,
        "/api/auth/logout",
        Some(token),
        None,
    )
    .await
    .status(204);
    app.call(axum::http::Method::GET, "/api/auth/me", Some(token), None)
        .await
        .status(401);

    for _ in 0..8 {
        app.login("dona@salao-a.com.br", "errada-123").await;
    }
    // Bloqueado mesmo com a senha certa até a janela passar.
    app.login("dona@salao-a.com.br", PASSWORD).await.status(429);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn mesmo_email_em_dois_saloes_pede_escolha(pool: PgPool) {
    let app = TestApp::new(pool);
    let a = app.signup("salao-a").await;
    let b = app.signup("salao-b").await;
    for s in [&a, &b] {
        s.post(
            &app,
            "/api/team/users",
            json!({"email":"ana@gmail.com","full_name":"Ana",
            "role":"reception","password":PASSWORD}),
        )
        .await
        .status(201);
    }
    let r = app.login("ana@gmail.com", PASSWORD).await;
    let choices = r.status(300)["choose_tenant"].as_array().unwrap().clone();
    assert_eq!(choices.len(), 2);
    let r = app
        .call(
            axum::http::Method::POST,
            "/api/auth/login",
            None,
            Some(json!({"email":"ana@gmail.com","password":PASSWORD,"tenant_id": b.tenant_id})),
        )
        .await;
    assert_eq!(r.status(200)["tenant"]["id"], b.tenant_id.as_str());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn sem_sessao_toda_rota_de_dados_responde_401(pool: PgPool) {
    let app = TestApp::new(pool);
    for uri in [
        "/api/auth/me",
        "/api/settings/company",
        "/api/team/users",
        "/api/team/professionals",
        "/api/audit",
    ] {
        let r = app.call(axum::http::Method::GET, uri, None, None).await;
        assert_eq!(r.status.as_u16(), 401, "{uri}");
    }
    let r = app
        .call(
            axum::http::Method::GET,
            "/api/auth/me",
            Some("token-falso"),
            None,
        )
        .await;
    r.status(401);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn matriz_de_permissoes_vale_no_servidor(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let reception = app.member(&owner, "reception", false).await;
    let pro = app.member(&owner, "professional", true).await;
    let accountant = app.member(&owner, "accountant", false).await;

    // Recepção não mexe em dados da empresa nem na equipe.
    reception
        .get(&app, "/api/settings/company")
        .await
        .status(403);
    reception.get(&app, "/api/team/users").await.status(403);
    reception
        .post(
            &app,
            "/api/team/users",
            json!({"email":"z@z.com","full_name":"Z","role":"owner","password":PASSWORD}),
        )
        .await
        .status(403);
    // Mas vê a lista de profissionais (precisa para a agenda).
    reception
        .get(&app, "/api/team/professionals")
        .await
        .status(200);
    // Profissional não vê auditoria; contador vê.
    pro.get(&app, "/api/audit").await.status(403);
    accountant.get(&app, "/api/audit").await.status(200);

    // Só o dono cria perfis.
    let profiles = owner.get(&app, "/api/settings/profiles").await;
    assert_eq!(profiles.ok().as_array().unwrap().len(), 5);
    let mgr = app.member(&owner, "manager", false).await;
    mgr.post(
        &app,
        "/api/settings/profiles",
        json!({"name":"X","base_role":"reception","matrix":{}}),
    )
    .await
    .status(403);

    // O dono dá à recepção acesso ao financeiro com uma matriz própria.
    let users = owner.get(&app, "/api/team/users").await;
    let rec = users
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == reception.user_id.as_str())
        .unwrap()
        .clone();
    let r = owner
        .put(
            &app,
            &format!("/api/team/users/{}", reception.user_id),
            json!({"full_name": rec["full_name"], "role": "reception",
                   "access_profile_id": rec["access_profile_id"],
                   "permissions_override": {"settings": ["access"], "audit": ["access"]},
                   "active": true, "version": rec["version"]}),
        )
        .await;
    r.status(200);
    reception
        .get(&app, "/api/settings/company")
        .await
        .status(200);
    reception.get(&app, "/api/audit").await.status(200);
    // Agenda saiu, porque a matriz própria substitui a do perfil.
    let me = reception.get(&app, "/api/auth/me").await;
    assert!(me.ok()["permissions"].get("agenda").is_none());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn perfil_personalizado_e_exclusao(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let p = owner
        .post(
            &app,
            "/api/settings/profiles",
            json!({"name":"Recepção noturna","base_role":"reception",
                   "matrix":{"agenda":["access","create","view_all"],"finance":["create"]}}),
        )
        .await;
    let p = p.status(201).clone();
    // Ação sem "access" é descartada na normalização.
    assert!(p["matrix"].get("finance").is_none());
    let id = p["id"].as_str().unwrap();
    owner
        .post(
            &app,
            "/api/team/users",
            json!({"email":"n@n.com","full_name":"N","role":"reception",
            "password":PASSWORD,"access_profile_id": id}),
        )
        .await
        .status(201);
    let n = app.login("n@n.com", PASSWORD).await;
    let n_me = n.status(200).clone();
    assert_eq!(
        n_me["permissions"]["agenda"],
        json!(["access", "create", "view_all"])
    );
    // Em uso não pode excluir; perfil padrão nunca.
    owner
        .delete(&app, &format!("/api/settings/profiles/{id}"))
        .await
        .status(409);
    let sys = owner.get(&app, "/api/settings/profiles").await.ok()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .delete(&app, &format!("/api/settings/profiles/{sys}"))
        .await
        .status(409);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn dados_da_empresa_com_versao_e_auditoria(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let c = owner.get(&app, "/api/settings/company").await.ok().clone();
    let mut input = c.clone();
    input["legal_name"] = json!("Salão A Ltda");
    input["document"] = json!("11.222.333/0001-81");
    input["default_density"] = json!("compact");
    let r = owner
        .put(&app, "/api/settings/company", input.clone())
        .await;
    assert_eq!(r.ok()["legal_name"], "Salão A Ltda");
    // Mesma versão de novo = conflito.
    owner
        .put(&app, "/api/settings/company", input.clone())
        .await
        .status(409);
    let mut bad = r.body.clone();
    bad["document"] = json!("11.222.333/0001-80");
    assert_eq!(
        owner
            .put(&app, "/api/settings/company", bad)
            .await
            .status(400)["field"],
        "document"
    );

    let log = owner
        .get(&app, "/api/audit?entity_type=tenant&q=Ltda")
        .await;
    let entries = log.ok().as_array().unwrap().clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["action"], "company.updated");
    assert_eq!(entries[0]["before"]["legal_name"], serde_json::Value::Null);
    assert_eq!(entries[0]["after"]["legal_name"], "Salão A Ltda");
    assert_eq!(entries[0]["actor_name"], "Dona do Salão");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn preferencias_e_notificacoes_do_usuario(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    owner
        .put(
            &app,
            "/api/me/preferences",
            json!({"theme":"dark","density":"compact","light_mode":true}),
        )
        .await
        .status(204);
    let me = owner.get(&app, "/api/auth/me").await;
    assert_eq!(me.ok()["user"]["preferences"]["theme"], "dark");

    let prefs = owner
        .put(
            &app,
            "/api/me/notification-prefs",
            json!([{"event":"low_stock","channels":["email"]}]),
        )
        .await;
    let low = prefs
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "low_stock")
        .unwrap()
        .clone();
    assert_eq!(low["channels"], json!(["email"]));
    owner
        .put(
            &app,
            "/api/me/notification-prefs",
            json!([{"event":"nada","channels":[]}]),
        )
        .await
        .status(400);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_com_expediente_e_limite_do_plano(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let mut sched =
        json!({"days":[[],[{"start":540,"end":720},{"start":780,"end":1140}],[],[],[],[],[]]});
    let p = owner
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana Paula","is_partner":true,
            "schedule": sched, "color":"#AF52DE"}),
        )
        .await;
    let p = p.status(201).clone();
    assert_eq!(p["is_partner"], true);
    assert_eq!(p["schedule"]["days"][1][1]["end"], 1140);
    // Turnos sobrepostos são recusados.
    sched["days"][2] = json!([{"start":600,"end":700},{"start":650,"end":800}]);
    let r = owner
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Bia","schedule":sched}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "schedule");

    // Plano Equipe (teste) permite 8 ativos; já há 2.
    for i in 0..6 {
        owner
            .post(
                &app,
                "/api/team/professionals",
                json!({"display_name": format!("P{i}")}),
            )
            .await
            .status(201);
    }
    let r = owner
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Nona"}),
        )
        .await;
    assert!(r.status(409)["message"].as_str().unwrap().contains("até 8"));
    // Inativa entra (não conta no limite).
    owner
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Nona","active":false}),
        )
        .await
        .status(201);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_so_edita_o_proprio_cadastro_e_sem_flags(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let pro = app.member(&owner, "professional", true).await;
    let my_id = pro.professional_id.clone().unwrap();
    let mine = pro
        .get(&app, &format!("/api/team/professionals/{my_id}"))
        .await
        .ok()
        .clone();
    let mut input = mine.clone();
    input["bio"] = json!("Especialista em loiros");
    input["is_partner"] = json!(true);
    let r = pro
        .put(&app, &format!("/api/team/professionals/{my_id}"), input)
        .await;
    assert_eq!(r.ok()["bio"], "Especialista em loiros");
    assert_eq!(r.ok()["is_partner"], false, "flag fica com a gestão");
    // Cadastro de outra pessoa: proibido.
    let other = owner.professional_id.clone().unwrap();
    pro.get(&app, &format!("/api/team/professionals/{other}"))
        .await
        .status(403);
    let mut x = mine;
    x["display_name"] = json!("Hack");
    pro.put(&app, &format!("/api/team/professionals/{other}"), x)
        .await
        .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn desativar_usuario_derruba_sessoes(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let rec = app.member(&owner, "reception", false).await;
    rec.get(&app, "/api/auth/me").await.status(200);
    let u = rec.me["user"].clone();
    owner
        .put(&app, &format!("/api/team/users/{}", rec.user_id), json!({"full_name":u["full_name"],
            "role":"reception","access_profile_id":u["access_profile_id"],"active":false,"version":u["version"]}))
        .await
        .status(200);
    rec.get(&app, "/api/auth/me").await.status(401);
    let email = u["email"].as_str().unwrap();
    app.login(email, PASSWORD).await.status(400);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn troca_de_senha_e_sessoes_por_aparelho(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("salao-a").await;
    let other = app.login("dona@salao-a.com.br", PASSWORD).await;
    other.status(200);
    let list = owner.get(&app, "/api/auth/sessions").await;
    assert_eq!(list.ok().as_array().unwrap().len(), 2);
    owner
        .post(
            &app,
            "/api/auth/password",
            json!({"current_password":"x","new_password":"nova-senha-1"}),
        )
        .await
        .status(400);
    owner
        .post(
            &app,
            "/api/auth/password",
            json!({"current_password":PASSWORD,"new_password":"nova-senha-1"}),
        )
        .await
        .status(204);
    // A sessão atual continua; a outra caiu.
    let list = owner.get(&app, "/api/auth/sessions").await;
    assert_eq!(list.ok().as_array().unwrap().len(), 1);
    app.login("dona@salao-a.com.br", "nova-senha-1")
        .await
        .status(200);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn modo_leitura_bloqueia_escrita_mas_nao_leitura(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let owner = app.signup("salao-a").await;
    set_tenant_status(&pool, &owner.tenant_id, "read_only").await;
    owner.get(&app, "/api/team/professionals").await.status(200);
    let r = owner
        .post(&app, "/api/team/professionals", json!({"display_name":"X"}))
        .await;
    assert_eq!(r.status(402)["error"], "read_only");
    // Configurações seguem liberadas para o dono reativar.
    let c = owner.get(&app, "/api/settings/company").await.ok().clone();
    owner
        .put(&app, "/api/settings/company", c)
        .await
        .status(200);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn salao_nao_enxerga_equipe_de_outro_salao(pool: PgPool) {
    let app = TestApp::new(pool);
    let a = app.signup("salao-a").await;
    let b = app.signup("salao-b").await;
    let b_pro = b.professional_id.clone().unwrap();
    a.get(&app, &format!("/api/team/professionals/{b_pro}"))
        .await
        .status(404);
    let list = a.get(&app, "/api/team/professionals").await;
    assert!(
        list.ok()
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["tenant_id"] == a.tenant_id.as_str())
    );
    let r = a
        .put(
            &app,
            &format!("/api/team/users/{}", b.user_id),
            json!({"full_name":"X","role":"owner",
            "active":true,"version":1}),
        )
        .await;
    r.status(404);
}
