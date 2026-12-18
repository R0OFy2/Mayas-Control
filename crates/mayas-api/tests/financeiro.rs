//! Financeiro e caixa (FN-01 a FN-07): cadastros, contas a pagar e receber
//! com recorrência, vales, transferências, regras de data e conferência,
//! caixa com fechamento cego e quebra, e Pix com QR e webhook.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn method(app: &TestApp, s: &Session, kind: &str) -> String {
    let m = s
        .get(app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    sid(m
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == kind)
        .unwrap())
}

async fn account(app: &TestApp, s: &Session, kind: &str) -> Value {
    let a = s.get(app, "/api/finance/accounts").await.ok().clone();
    a.as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == kind)
        .unwrap()
        .clone()
}

async fn today(app: &TestApp, s: &Session) -> time::Date {
    let o = s.get(app, "/api/finance/summary").await.ok().clone();
    time::Date::parse(
        o["today"].as_str().unwrap(),
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap()
}

/// Comanda aberta com um serviço de `price` centavos.
async fn order(app: &TestApp, s: &Session, price: i64) -> String {
    let pro = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name": format!("Pro {price}")}),
        )
        .await
        .status(201)
        .clone();
    let svc = s
        .post(
            app,
            "/api/catalog/services",
            json!({"name": format!("Serviço {price}"), "duration_min": 30, "price_cents": price}),
        )
        .await
        .status(201)
        .clone();
    let o = s
        .post(app, "/api/orders", json!({}))
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/orders/{}/items", sid(&o)),
        json!({"kind":"service","service_id": sid(&svc),"professional_id": sid(&pro)}),
    )
    .await
    .ok();
    sid(&o)
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn cadastros_e_permissoes(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin-cad").await;
    let accounts = s.get(&app, "/api/finance/accounts").await.ok().clone();
    assert_eq!(
        accounts.as_array().unwrap().len(),
        2,
        "caixa e banco criados no cadastro"
    );

    let v = s
        .post(
            &app,
            "/api/finance/accounts",
            json!({"name":"Cofre","kind":"cash","opening_cents":50000}),
        )
        .await
        .status(201)
        .clone();
    let cofre = v
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Cofre")
        .unwrap()
        .clone();
    assert_eq!(cofre["balance_cents"], 50000);
    s.post(
        &app,
        "/api/finance/accounts",
        json!({"name":"","kind":"cash"}),
    )
    .await
    .status(400);

    // Forma: dinheiro não tem taxa; faixas em ordem e até o máximo de parcelas.
    s.post(
        &app,
        "/api/finance/payment-methods",
        json!({"name":"Dinheiro 2","kind":"cash","fees":[[1,100]]}),
    )
    .await
    .status(400);
    s.post(&app, "/api/finance/payment-methods", json!({"name":"Crédito loja","kind":"credit","max_installments":3,"fees":[[1,300],[6,500]]}))
        .await
        .status(400);
    let ms = s
        .post(
            &app,
            "/api/finance/payment-methods",
            json!({"name":"Vale-presente","kind":"voucher","settle_days":0}),
        )
        .await
        .status(201)
        .clone();
    let vale = ms
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Vale-presente")
        .unwrap()
        .clone();
    let mut edit = vale.clone();
    edit["active"] = json!(false);
    s.put(
        &app,
        &format!("/api/finance/payment-methods/{}", sid(&vale)),
        edit,
    )
    .await
    .ok();
    let active = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    assert!(
        !active
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "Vale-presente")
    );
    let all = s
        .get(&app, "/api/finance/payment-methods?all=true")
        .await
        .ok()
        .clone();
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "Vale-presente")
    );

    // Categorias do sistema ficam protegidas.
    let cats = s.get(&app, "/api/finance/categories").await.ok().clone();
    let sales = cats
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["system_key"] == "sales")
        .unwrap()
        .clone();
    s.delete(&app, &format!("/api/finance/categories/{}", sid(&sales)))
        .await
        .status(409);
    let c = s
        .post(
            &app,
            "/api/finance/categories",
            json!({"direction":"out","name":"Marketing"}),
        )
        .await
        .status(201)
        .clone();
    let mk = c
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Marketing")
        .unwrap()
        .clone();
    s.delete(&app, &format!("/api/finance/categories/{}", sid(&mk)))
        .await
        .status(204);

    // Recepção não vê o financeiro; contador vê, mas não lança.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/finance/entries").await.status(403);
    rec.post(
        &app,
        "/api/finance/accounts",
        json!({"name":"X","kind":"bank"}),
    )
    .await
    .status(403);
    let acc = app.member(&s, "accountant", false).await;
    acc.get(&app, "/api/finance/entries").await.ok();
    acc.post(
        &app,
        "/api/finance/entries",
        json!({"direction":"out","description":"x","gross_cents":100,"due_on":"2027-01-10"}),
    )
    .await
    .status(403);
    acc.put(&app, "/api/finance/settings", json!({"require_open_cash":true,"backdate_days":7,"lock_checked":true,"multiple_cash":true,"blind_close":true}))
        .await
        .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn lancamentos_recorrencia_baixa_vale_e_transferencia(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin-lanc").await;
    let today = today(&app, &s).await;
    let bank = account(&app, &s, "bank").await;
    let cash = account(&app, &s, "cash").await;

    // Aluguel mensal em 3 vezes começando num dia 31.
    let r = s
        .post(
            &app,
            "/api/finance/entries",
            json!({"direction":"out","description":"Aluguel","gross_cents":250000,
            "due_on":"2027-01-31","counterparty":"Imobiliária Lar","account_id": sid(&bank),
            "recurrence":{"frequency":"monthly","count":3}}),
        )
        .await
        .status(201)
        .clone();
    let rent = r.as_array().unwrap();
    assert_eq!(rent.len(), 3);
    let dues: Vec<&str> = rent.iter().map(|e| e["due_on"].as_str().unwrap()).collect();
    assert_eq!(dues, vec!["2027-01-31", "2027-02-28", "2027-03-31"]);
    assert!(
        rent.iter()
            .all(|e| e["recurrence_id"] == rent[0]["recurrence_id"] && e["status"] == "open")
    );

    // Reajuste a partir da segunda: "este e os próximos".
    let second = rent[1].clone();
    let up = s
        .put(&app, &format!("/api/finance/entries/{}", sid(&second)), json!({"description":"Aluguel","gross_cents":260000,
            "due_on":"2027-02-28","competence_on":"2027-02-28","account_id": sid(&bank),"counterparty":"Imobiliária Lar",
            "version": second["version"], "scope":"following"}))
        .await
        .ok()
        .clone();
    assert_eq!(up.as_array().unwrap().len(), 2);
    let list = s
        .get(
            &app,
            &format!(
                "/api/finance/entries?recurrence_id={}",
                rent[0]["recurrence_id"].as_str().unwrap()
            ),
        )
        .await
        .ok()
        .clone();
    let amounts: Vec<i64> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["gross_cents"].as_i64().unwrap())
        .collect();
    assert_eq!(amounts, vec![250000, 260000, 260000]);
    // Versão velha: conflito.
    s.put(
        &app,
        &format!("/api/finance/entries/{}", sid(&second)),
        json!({"description":"Aluguel","gross_cents":1,
        "due_on":"2027-02-28","competence_on":"2027-02-28","version": second["version"]}),
    )
    .await
    .status(409);

    // Baixa da primeira no banco: saldo cai.
    let e = s
        .post(
            &app,
            &format!("/api/finance/entries/{}/settle", sid(&rent[0])),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(e["status"], "settled");
    let b = account(&app, &s, "bank").await;
    assert_eq!(b["balance_cents"], -250000);
    s.post(
        &app,
        &format!("/api/finance/entries/{}/settle", sid(&rent[0])),
        json!({}),
    )
    .await
    .status(409);
    s.post(
        &app,
        &format!("/api/finance/entries/{}/unsettle", sid(&rent[0])),
        json!({}),
    )
    .await
    .ok();
    assert_eq!(account(&app, &s, "bank").await["balance_cents"], 0);

    // Cancelar a segunda e as próximas.
    s.delete(
        &app,
        &format!("/api/finance/entries/{}?scope=following", sid(&second)),
    )
    .await
    .status(204);
    let left = s
        .get(
            &app,
            &format!(
                "/api/finance/entries?recurrence_id={}",
                rent[0]["recurrence_id"].as_str().unwrap()
            ),
        )
        .await
        .ok()
        .clone();
    assert_eq!(left.as_array().unwrap().len(), 1);

    // Receita recebida com taxa: líquido = bruto − taxa.
    let r = s
        .post(&app, "/api/finance/entries", json!({"direction":"in","description":"Aluguel de cadeira","gross_cents":80000,"fee_cents":1200,
            "due_on": today.to_string(),"settled_on": today.to_string(),"account_id": sid(&bank)}))
        .await
        .status(201)
        .clone();
    assert_eq!(r[0]["net_cents"], 78800);
    s.post(&app, "/api/finance/entries", json!({"direction":"in","description":"x","gross_cents":100,"fee_cents":200,"due_on": today.to_string()}))
        .await
        .status(400);

    // Vale para a profissional: exige quem recebe e cai na categoria de vales.
    let pro = s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Bruna"}),
        )
        .await
        .status(201)
        .clone();
    s.post(&app, "/api/finance/entries", json!({"kind":"advance","direction":"out","description":"Vale","gross_cents":20000,"due_on": today.to_string()}))
        .await
        .status(400);
    let v = s
        .post(&app, "/api/finance/entries", json!({"kind":"advance","direction":"in","description":"Vale quinzena","gross_cents":20000,
            "due_on": today.to_string(),"settled_on": today.to_string(),"account_id": sid(&cash),"professional_id": sid(&pro)}))
        .await
        .status(201)
        .clone();
    assert_eq!(v[0]["direction"], "out");
    assert_eq!(v[0]["professional_name"], "Bruna");
    assert_eq!(v[0]["category_name"], "Vales e adiantamentos");

    // Transferência banco → caixa.
    s.post(
        &app,
        "/api/finance/transfers",
        json!({"from_account_id": sid(&bank),"to_account_id": sid(&bank),"amount_cents":100}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/finance/transfers",
        json!({"from_account_id": sid(&bank),"to_account_id": sid(&cash),"amount_cents":30000}),
    )
    .await
    .status(201);
    assert_eq!(
        account(&app, &s, "bank").await["balance_cents"],
        78800 - 30000
    );
    assert_eq!(
        account(&app, &s, "cash").await["balance_cents"],
        30000 - 20000
    );
    // Transferência não conta como receita nem despesa no resumo.
    let o = s.get(&app, "/api/finance/summary").await.ok().clone();
    assert_eq!(o["summary"]["period_in_cents"], 80000);
    assert_eq!(o["summary"]["period_out_cents"], 20000);
    assert_eq!(o["summary"]["period_fees_cents"], 1200);

    // Lançamento organizacional não mexe em conta.
    let adj = s
        .post(
            &app,
            "/api/finance/entries",
            json!({"kind":"adjust","direction":"out","description":"Depreciação","gross_cents":5000,
            "due_on": today.to_string(),"account_id": sid(&bank)}),
        )
        .await
        .status(201)
        .clone();
    assert!(adj[0]["account_id"].is_null());
    assert_eq!(adj[0]["status"], "settled");
    assert_eq!(account(&app, &s, "bank").await["balance_cents"], 48800);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn regras_de_retroativo_e_conferencia(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("fin-regras").await;
    let today = today(&app, &s).await;
    let bank = account(&app, &s, "bank").await;
    // Estoquista lança despesas (Finance A, C), sem a ação especial.
    let st = app.member(&s, "stock", false).await;
    let old = today - time::Duration::days(10);
    let ok = today - time::Duration::days(7);
    let body = |d: time::Date| json!({"direction":"out","description":"Compra de toalhas","gross_cents":9000,"due_on": d.to_string(),"account_id": sid(&bank)});
    let r = st.post(&app, "/api/finance/entries", body(old)).await;
    assert_eq!(r.status(409)["error"], "rule");
    st.post(&app, "/api/finance/entries", body(ok))
        .await
        .status(201);
    // O dono (ação especial) pode.
    s.post(&app, "/api/finance/entries", body(old))
        .await
        .status(201);
    // Regra: 0 dias de retroativo.
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":false,"backdate_days":0,"lock_checked":true,"multiple_cash":true,"blind_close":true,"pix_key":"pix@salao.com.br"}))
        .await
        .ok();
    st.post(
        &app,
        "/api/finance/entries",
        body(today - time::Duration::days(1)),
    )
    .await
    .status(409);
    let cfg = s.get(&app, "/api/finance/settings").await.ok().clone();
    assert_eq!(cfg["backdate_days"], 0);
    assert_eq!(cfg["pix_key"], "pix@salao.com.br");
    assert_eq!(cfg["pix_simulated"], true);

    // Conferência: só com a ação especial; conferido trava para quem não a tem.
    let e = s
        .post(&app, "/api/finance/entries", json!({"direction":"out","description":"Luz","gross_cents":30000,"due_on": today.to_string(),
            "settled_on": today.to_string(),"account_id": sid(&bank)}))
        .await
        .status(201)
        .clone();
    let id = sid(&e[0]);
    st.post(
        &app,
        &format!("/api/finance/entries/{id}/check"),
        json!({"checked":true}),
    )
    .await
    .status(403);
    let c = s
        .post(
            &app,
            &format!("/api/finance/entries/{id}/check"),
            json!({"checked":true}),
        )
        .await
        .ok()
        .clone();
    assert!(c["checked_at"].is_string());
    let mgr = app.member(&s, "manager", false).await;
    // Gerente tem a ação especial por padrão; tira para testar a trava.
    let mut tx =
        mayas_db::TenantTx::begin(&pool, s.tenant_id.parse::<uuid::Uuid>().unwrap().into())
            .await
            .unwrap();
    sqlx::query("UPDATE users SET permissions_override = jsonb_build_object('finance', jsonb_build_array('access','create','edit','delete')) WHERE id = $1")
        .bind(mgr.user_id.parse::<uuid::Uuid>().unwrap())
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mgr = app
        .login(mgr.me["user"]["email"].as_str().unwrap(), PASSWORD)
        .await;
    let token = mgr
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("mayas_session=")
        .to_owned();
    let r = app
        .call(
            Method::POST,
            &format!("/api/finance/entries/{id}/unsettle"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{:?}", r.body);
    let r = app
        .call(
            Method::DELETE,
            &format!("/api/finance/entries/{id}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // Dono desfaz a conferência e aí pode.
    s.post(
        &app,
        &format!("/api/finance/entries/{id}/check"),
        json!({"checked":false}),
    )
    .await
    .ok();
    let r = app
        .call(
            Method::POST,
            &format!("/api/finance/entries/{id}/unsettle"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);

    // Lançamento de comanda só muda pela comanda.
    let o = order(&app, &s, 5000).await;
    let pix = method(&app, &s, "pix").await;
    s.post(
        &app,
        &format!("/api/orders/{o}/bill"),
        json!({"payments":[{"kind":"method","method_id": pix,"amount_cents":5000}]}),
    )
    .await
    .ok();
    let sale = s
        .get(&app, "/api/finance/entries?kind=sale")
        .await
        .ok()
        .clone();
    let sale_id = sid(&sale[0]);
    s.delete(&app, &format!("/api/finance/entries/{sale_id}"))
        .await
        .status(409);
    s.put(
        &app,
        &format!("/api/finance/entries/{sale_id}"),
        json!({"description":"x","gross_cents":1,"due_on": today.to_string(),
        "competence_on": today.to_string(),"version": sale[0]["version"]}),
    )
    .await
    .status(409);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn caixa_cego_com_suprimento_sangria_e_quebra(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin-caixa").await;
    let rec = app.member(&s, "reception", false).await;
    let bank = account(&app, &s, "bank").await;
    let cash_m = method(&app, &s, "cash").await;
    let pix_m = method(&app, &s, "pix").await;
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":true,"backdate_days":7,"lock_checked":true,"multiple_cash":true,"blind_close":true}))
        .await
        .ok();

    // Sem caixa aberto, a regra bloqueia o recebimento.
    let o1 = order(&app, &s, 10000).await;
    let r = rec
        .post(
            &app,
            &format!("/api/orders/{o1}/bill"),
            json!({"payments":[{"kind":"method","method_id": cash_m,"amount_cents":10000}]}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");

    let cur = rec.get(&app, "/api/cash/current").await.ok().clone();
    assert!(cur["detail"].is_null());
    let d = rec
        .post(&app, "/api/cash/sessions", json!({"opening_cents":20000}))
        .await
        .status(201)
        .clone();
    let id = sid(&d["session"]);
    rec.post(&app, "/api/cash/sessions", json!({"opening_cents":0}))
        .await
        .status(409);

    // Venda: 100 em dinheiro + 30 no Pix; comanda de 130.
    let o2 = order(&app, &s, 13000).await;
    rec.post(&app, &format!("/api/orders/{o2}/bill"), json!({"payments":[
        {"kind":"method","method_id": cash_m,"amount_cents":10000},{"kind":"method","method_id": pix_m,"amount_cents":3000}]}))
        .await
        .ok();
    rec.post(
        &app,
        &format!("/api/cash/sessions/{id}/moves"),
        json!({"kind":"supply","amount_cents":5000,"reason":"Troco do cofre"}),
    )
    .await
    .status(201);
    // Sangria acima do que há na gaveta (200 + 100 + 50 = 350).
    let r = rec
        .post(
            &app,
            &format!("/api/cash/sessions/{id}/moves"),
            json!({"kind":"bleed","amount_cents":40000,"reason":"Banco"}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    rec.post(&app, &format!("/api/cash/sessions/{id}/moves"), json!({"kind":"bleed","amount_cents":10000,"reason":"Depósito","other_account_id": sid(&bank)}))
        .await
        .status(201);
    assert_eq!(
        account(&app, &s, "bank").await["balance_cents"],
        10000 + 3000,
        "sangria entrou no banco, Pix também"
    );

    // Cego: a recepção não vê o esperado nem as vendas.
    let cur = rec.get(&app, "/api/cash/current").await.ok().clone();
    assert_eq!(cur["detail"]["blind"], true);
    assert!(cur["detail"]["expected_cash_cents"].is_null());
    assert!(cur["detail"]["flows"].as_array().unwrap().is_empty());
    assert_eq!(
        cur["detail"]["entries"].as_array().unwrap().len(),
        2,
        "só suprimento e sangria"
    );
    // O dono vê.
    let full = s
        .get(&app, &format!("/api/cash/sessions/{id}"))
        .await
        .ok()
        .clone();
    assert_eq!(full["expected_cash_cents"], 25000);
    assert_eq!(full["blind"], false);

    // Fecha: contou 245 em dinheiro e 30 no Pix → quebra de 5.
    let closed = rec
        .post(&app, &format!("/api/cash/sessions/{id}/close"), json!({"counted":[{"key":"cash","counted_cents":24500},{"key": pix_m,"counted_cents":3000}],
            "notes":"Faltou troco"}))
        .await
        .ok()
        .clone();
    assert_eq!(closed["session"]["status"], "closed");
    assert_eq!(closed["session"]["diff_cents"], -500);
    let lines = closed["session"]["lines"].as_array().unwrap();
    let cash_line = lines.iter().find(|l| l["key"] == "cash").unwrap();
    assert_eq!(cash_line["expected_cents"], 25000);
    assert_eq!(cash_line["diff_cents"], -500);
    assert_eq!(
        lines.iter().find(|l| l["key"] == pix_m.as_str()).unwrap()["diff_cents"],
        0
    );
    rec.post(
        &app,
        &format!("/api/cash/sessions/{id}/moves"),
        json!({"kind":"supply","amount_cents":100,"reason":"x"}),
    )
    .await
    .status(409);
    // A quebra ajusta o saldo da gaveta: 200 (troco não é lançamento) + 100 + 50 − 100 − 5.
    let cash_acc = account(&app, &s, "cash").await;
    assert_eq!(cash_acc["balance_cents"], 10000 + 5000 - 10000 - 500);

    // Relatório de quebras e conferência do gerente.
    let breaks = s
        .get(&app, "/api/cash/sessions?with_diff=true")
        .await
        .ok()
        .clone();
    assert_eq!(breaks.as_array().unwrap().len(), 1);
    rec.post(&app, &format!("/api/cash/sessions/{id}/check"), json!({}))
        .await
        .status(403);
    let c = s
        .post(&app, &format!("/api/cash/sessions/{id}/check"), json!({}))
        .await
        .ok()
        .clone();
    assert!(c["session"]["checked_at"].is_string());
    rec.post(&app, &format!("/api/cash/sessions/{id}/reopen"), json!({}))
        .await
        .status(403);
    let re = s
        .post(&app, &format!("/api/cash/sessions/{id}/reopen"), json!({}))
        .await
        .ok()
        .clone();
    assert_eq!(re["session"]["status"], "open");
    assert_eq!(
        re["expected_cash_cents"], 25000,
        "a quebra não entra no esperado"
    );
    assert_eq!(
        account(&app, &s, "cash").await["balance_cents"],
        5000,
        "reabrir desfaz a quebra"
    );
    // A recepção só vê os próprios caixas.
    let mine = rec.get(&app, "/api/cash/sessions").await.ok().clone();
    assert_eq!(mine.as_array().unwrap().len(), 1);

    // Caixa único: outro operador não abre enquanto houver um aberto.
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":true,"backdate_days":7,"lock_checked":true,"multiple_cash":false,"blind_close":true}))
        .await
        .ok();
    let r = s
        .post(&app, "/api/cash/sessions", json!({"opening_cents":0}))
        .await;
    assert_eq!(r.status(409)["error"], "rule");
}

async fn webhook(app: &TestApp, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/public/pix/webhook")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        req = req.header("x-webhook-token", t);
    }
    let resp = app
        .router
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let st = resp.status();
    let b = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn pix_com_qr_simulado_e_webhook(pool: PgPool) {
    let secret = "segredo-do-banco-123456";
    let app = TestApp::with_config(
        pool.clone(),
        mayas_api::ApiConfig {
            cookie_secure: false,
            pix_webhook_token: Some(secret.into()),
            ..mayas_api::ApiConfig::default()
        },
    );
    let s = app.signup("fin-pix").await;
    let pix_m = method(&app, &s, "pix").await;
    let cash_m = method(&app, &s, "cash").await;
    let o = order(&app, &s, 11050).await;
    // Sem chave Pix cadastrada.
    let r = s
        .post(
            &app,
            &format!("/api/orders/{o}/pix"),
            json!({"method_id": pix_m,"amount_cents":11050}),
        )
        .await;
    assert_eq!(r.status(409)["error"], "rule");
    s.put(&app, "/api/finance/settings", json!({"require_open_cash":false,"backdate_days":7,"lock_checked":true,"multiple_cash":true,"blind_close":true,"pix_key":"+5511987654321"}))
        .await
        .ok();
    s.post(
        &app,
        &format!("/api/orders/{o}/pix"),
        json!({"method_id": cash_m,"amount_cents":11050}),
    )
    .await
    .status(400);
    let c = s
        .post(
            &app,
            &format!("/api/orders/{o}/pix"),
            json!({"method_id": pix_m,"amount_cents":11050}),
        )
        .await
        .status(201)
        .clone();
    let payload = c["payload"].as_str().unwrap();
    assert!(payload.starts_with("000201010212"));
    assert!(payload.contains("0114+5511987654321"));
    assert!(payload.contains("5406110.50"));
    assert_eq!(c["status"], "pending");

    // Faturar com o Pix ainda não pago: recusa.
    let bill = json!({"payments":[{"kind":"method","method_id": pix_m,"amount_cents":11050,"pix_charge_id": c["id"]}]});
    let r = s
        .post(&app, &format!("/api/orders/{o}/bill"), bill.clone())
        .await;
    assert_eq!(r.status(409)["error"], "rule");

    // Webhook: sem token, token errado e o certo.
    let body = json!({"pix":[{"endToEndId":"E00000000202612101320","txid": c["txid"],"valor":"110.50","horario":"2026-12-10T13:20:00-03:00",
        "pagador":{"nome":"Mariana A"}}]});
    assert_eq!(
        webhook(&app, None, body.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        webhook(&app, Some("errado-errado-errado-1"), body.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // Valor divergente não confirma.
    let wrong = json!({"pix":[{"endToEndId":"E1","txid": c["txid"],"valor":"1.00"}]});
    assert_eq!(webhook(&app, Some(secret), wrong).await.1["confirmed"], 0);
    let (st, res) = webhook(&app, Some(secret), body.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(res["confirmed"], 1);
    assert_eq!(
        webhook(&app, Some(secret), body).await.1["confirmed"],
        0,
        "repetido não confirma de novo"
    );
    let paid = s
        .get(&app, &format!("/api/pix/charges/{}", sid(&c)))
        .await
        .ok()
        .clone();
    assert_eq!(paid["status"], "paid");
    assert_eq!(paid["payer_name"], "Mariana A");

    // Agora fatura: a transação nasce baixada e a cobrança fica usada.
    let d = s
        .post(&app, &format!("/api/orders/{o}/bill"), bill.clone())
        .await
        .ok()
        .clone();
    let t = &d["transactions"][0];
    assert_eq!(t["status"], "settled");
    assert_eq!(
        s.get(&app, &format!("/api/pix/charges/{}", sid(&c)))
            .await
            .ok()["status"],
        "used"
    );
    // Reabrir devolve a cobrança para "paga", e ela serve de novo.
    s.post(
        &app,
        &format!("/api/orders/{o}/reopen"),
        json!({"reason":"Ajuste"}),
    )
    .await
    .ok();
    assert_eq!(
        s.get(&app, &format!("/api/pix/charges/{}", sid(&c)))
            .await
            .ok()["status"],
        "paid"
    );
    s.post(&app, &format!("/api/orders/{o}/bill"), bill)
        .await
        .ok();

    // Simulação: outra comanda paga pelo botão.
    let o2 = order(&app, &s, 3000).await;
    let c2 = s
        .post(
            &app,
            &format!("/api/orders/{o2}/pix"),
            json!({"method_id": pix_m,"amount_cents":3000}),
        )
        .await
        .status(201)
        .clone();
    let p = s
        .post(
            &app,
            &format!("/api/pix/charges/{}/simulate", sid(&c2)),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(p["status"], "paid");

    // Sem token configurado, o webhook não existe.
    let plain = TestApp::new(pool);
    assert_eq!(
        webhook(&plain, Some(secret), json!({"pix":[]})).await.0,
        StatusCode::NOT_FOUND
    );
}
