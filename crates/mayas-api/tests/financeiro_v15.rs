//! Financeiro V1.5: conciliação de extrato e da maquininha (FN-08), DRE,
//! fluxo de caixa e ponto de equilíbrio (FN-09), exportação contábil e
//! acesso do contador (FN-10), notas fiscais (FN-11).

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn today(app: &TestApp, s: &Session) -> time::Date {
    let o = s.get(app, "/api/finance/summary").await.ok().clone();
    time::Date::parse(
        o["today"].as_str().unwrap(),
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap()
}

fn d(t: time::Date, off: i64) -> time::Date {
    t + time::Duration::days(off)
}

fn ofx_date(t: time::Date) -> String {
    format!("{:04}{:02}{:02}", t.year(), u8::from(t.month()), t.day())
}

fn br(t: time::Date) -> String {
    format!("{:02}/{:02}/{:04}", t.day(), u8::from(t.month()), t.year())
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

async fn category(app: &TestApp, s: &Session, name: &str) -> Value {
    let c = s.get(app, "/api/finance/categories").await.ok().clone();
    c.as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == name)
        .unwrap()
        .clone()
}

async fn entry(app: &TestApp, s: &Session, id: &str) -> Value {
    s.get(app, &format!("/api/finance/entries/{id}"))
        .await
        .ok()
        .clone()
}

struct Setup {
    pro: String,
    corte: String,
    shampoo: String,
}

async fn setup(app: &TestApp, s: &Session) -> Setup {
    let pro = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name": "Ana Lima"}),
        )
        .await
        .status(201)
        .clone();
    let corte = s
        .post(app, "/api/catalog/services", json!({"name": "Corte", "duration_min": 30, "price_cents": 10000, "commission_bp": 4000}))
        .await
        .status(201)
        .clone();
    let shampoo = s
        .post(app, "/api/catalog/products", json!({"name":"Shampoo","measure":"un","content_milli":1000,"cost_cents":2000,"sale_price_cents":5000}))
        .await
        .status(201)
        .clone();
    Setup {
        pro: sid(&pro),
        corte: sid(&corte),
        shampoo: sid(&shampoo),
    }
}

/// Comanda faturada com os itens e o pagamento informados.
async fn billed(
    app: &TestApp,
    s: &Session,
    client: Option<&str>,
    items: Value,
    payments: Value,
) -> String {
    let o = s
        .post(
            app,
            "/api/orders",
            json!({"client_id": client, "items": items}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments": payments}),
    )
    .await
    .ok();
    sid(&o)
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn conciliacao_do_extrato_bancario(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin15-ext").await;
    let t = today(&app, &s).await;
    let bank = sid(&account(&app, &s, "bank").await);
    let cash = sid(&account(&app, &s, "cash").await);
    // Um a receber e um a pagar no banco, ainda em aberto.
    let rec = s
        .post(&app, "/api/finance/entries", json!({"direction":"in","description":"Pix da Maria","gross_cents":35000,"due_on": d(t, -1).to_string(),"account_id": bank}))
        .await
        .status(201)
        .clone()[0]
        .clone();
    let luz = s
        .post(&app, "/api/finance/entries", json!({"direction":"out","description":"Energia","gross_cents":12000,"due_on": d(t, -2).to_string(),"account_id": bank}))
        .await
        .status(201)
        .clone()[0]
        .clone();
    let ofx = format!(
        "OFXHEADER:100\n<OFX><BANKTRANLIST>\n<STMTTRN><TRNTYPE>CREDIT<DTPOSTED>{}<TRNAMT>350.00<FITID>A1<MEMO>PIX MARIA</STMTTRN>\n<STMTTRN><TRNTYPE>DEBIT<DTPOSTED>{}<TRNAMT>-120.00<FITID>A2<MEMO>ENEL</STMTTRN>\n<STMTTRN><TRNTYPE>DEBIT<DTPOSTED>{}<TRNAMT>-45.90<FITID>A3<MEMO>TARIFA PACOTE</STMTTRN>\n<STMTTRN><TRNTYPE>CREDIT<DTPOSTED>{}<TRNAMT>80.00<FITID>A4<MEMO>DEPOSITO</STMTTRN>\n</BANKTRANLIST></OFX>",
        ofx_date(t),
        ofx_date(d(t, -1)),
        ofx_date(t),
        ofx_date(t)
    );

    // Permissões: profissional não vê; contador lê mas não importa.
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/finance/statements").await.status(403);
    let acc = app.member(&s, "accountant", false).await;
    acc.get(&app, "/api/finance/statements").await.ok();
    acc.post(
        &app,
        "/api/finance/statements",
        json!({"account_id": bank, "kind":"bank","content": ofx}),
    )
    .await
    .status(403);

    // Validações.
    s.post(
        &app,
        "/api/finance/statements",
        json!({"account_id": cash, "kind":"bank","content": ofx}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/finance/statements",
        json!({"account_id": bank, "kind":"acquirer","content": ofx}),
    )
    .await
    .status(400);
    let r = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"bank","content":"<OFX></OFX>"}),
        )
        .await;
    assert!(
        r.status(400)["message"]
            .as_str()
            .unwrap()
            .contains("Não encontramos")
    );

    // Importa: casa o Pix e a energia sozinho.
    let r = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"bank","file_name":"extrato.ofx","content": ofx}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(r["matched"], 2);
    assert_eq!(r["duplicates"], 0);
    assert_eq!(r["import"]["lines"], 4);
    assert_eq!(r["import"]["pending"], 2);
    assert_eq!(r["import"]["format"], "ofx");
    let imp = sid(&r["import"]);
    let e = entry(&app, &s, &sid(&rec)).await;
    assert_eq!(e["status"], "settled");
    assert_eq!(e["settled_on"], t.to_string());
    assert_eq!(
        entry(&app, &s, &sid(&luz)).await["settled_on"],
        d(t, -1).to_string()
    );

    let det = s
        .get(&app, &format!("/api/finance/statements/{imp}"))
        .await
        .ok()
        .clone();
    let lines = det["lines"].as_array().unwrap().clone();
    let line = |memo: &str| {
        lines
            .iter()
            .find(|l| l["description"] == memo)
            .unwrap()
            .clone()
    };
    assert_eq!(line("PIX MARIA")["status"], "matched");
    assert_eq!(line("PIX MARIA")["tx_description"], "Pix da Maria");
    let tarifa = line("TARIFA PACOTE");
    assert_eq!(tarifa["status"], "pending");

    // Tarifa só existe no banco: vira despesa baixada e conciliada.
    let gerais = category(&app, &s, "Despesas gerais").await;
    let vendas = category(&app, &s, "Outras receitas").await;
    s.post(
        &app,
        &format!("/api/finance/statement-lines/{}/create", sid(&tarifa)),
        json!({"category_id": sid(&vendas)}),
    )
    .await
    .status(400);
    let l = s
        .post(
            &app,
            &format!("/api/finance/statement-lines/{}/create", sid(&tarifa)),
            json!({"category_id": sid(&gerais), "description":"Tarifa bancária"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(l["status"], "created");
    let created = entry(&app, &s, l["transaction_id"].as_str().unwrap()).await;
    assert_eq!(created["status"], "settled");
    assert_eq!(created["gross_cents"], 4590);
    assert_eq!(created["direction"], "out");
    s.post(
        &app,
        &format!("/api/finance/statement-lines/{}/create", sid(&tarifa)),
        json!({"category_id": sid(&gerais)}),
    )
    .await
    .status(409);

    // Desfazer o "criado" cancela o lançamento que nasceu da linha.
    s.post(
        &app,
        &format!("/api/finance/statement-lines/{}/unmatch", sid(&tarifa)),
        json!({}),
    )
    .await
    .ok();
    assert_eq!(
        entry(&app, &s, created["id"].as_str().unwrap()).await["status"],
        "cancelled"
    );

    // Depósito sem lançamento: casa à mão com um a receber criado agora.
    let dep = line("DEPOSITO");
    let novo = s
        .post(&app, "/api/finance/entries", json!({"direction":"in","description":"Aluguel da sala","gross_cents":8000,"due_on": t.to_string(),"account_id": bank}))
        .await
        .status(201)
        .clone()[0]
        .clone();
    s.post(
        &app,
        &format!("/api/finance/statement-lines/{}/match", sid(&dep)),
        json!({"transaction_id": sid(&rec)}),
    )
    .await
    .status(409);
    let m = s
        .post(
            &app,
            &format!("/api/finance/statement-lines/{}/match", sid(&dep)),
            json!({"transaction_id": sid(&novo)}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(m["status"], "matched");
    assert_eq!(entry(&app, &s, &sid(&novo)).await["status"], "settled");
    s.post(
        &app,
        &format!("/api/finance/statement-lines/{}/ignore", sid(&tarifa)),
        json!({}),
    )
    .await
    .ok();

    // O mesmo arquivo de novo: nada entra em dobro.
    let again = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"bank","content": ofx}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(again["duplicates"], 4);
    assert_eq!(again["import"]["lines"], 0);

    // CSV com crédito e débito separados.
    let csv = format!(
        "Data;Histórico;Documento;Crédito;Débito\n{};SALDO ANTERIOR;;;\n{};PIX JOANA;X9;150,00;\n",
        br(t),
        br(t)
    );
    let c = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"bank","content": csv}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(c["import"]["format"], "csv");
    assert_eq!(c["import"]["lines"], 1);

    let audit = s
        .get(&app, "/api/audit?action=finance.statement_imported")
        .await
        .ok()
        .clone();
    assert!(
        !audit.as_array().unwrap().is_empty()
            || audit["items"].as_array().is_some_and(|a| !a.is_empty())
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn maquininha_aponta_taxa_divergente(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin15-maq").await;
    let x = setup(&app, &s).await;
    let t = today(&app, &s).await;
    let credit = method(&app, &s, "credit").await;
    let bank = sid(&account(&app, &s, "bank").await);
    // R$ 200 no crédito em 2x: taxa cadastrada 4,5% (450 por parcela).
    billed(
        &app,
        &s,
        None,
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro},{"kind":"service","service_id":x.corte,"professional_id":x.pro}]),
        json!([{"kind":"method","method_id":credit,"amount_cents":20000,"installments":2}]),
    )
    .await;
    let list = s
        .get(
            &app,
            &format!(
                "/api/finance/entries?kind=sale&from={}&to={}",
                d(t, -5),
                d(t, 120)
            ),
        )
        .await
        .ok()
        .clone();
    let mut sales: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["method_id"] == credit.as_str())
        .cloned()
        .collect();
    sales.sort_by_key(|e| e["installment"].as_i64());
    assert_eq!(sales.len(), 2);
    assert_eq!(sales[0]["fee_cents"], 450);
    let due = |e: &Value| {
        time::Date::parse(
            e["due_on"].as_str().unwrap(),
            &time::format_description::well_known::Iso8601::DATE,
        )
        .unwrap()
    };
    // A maquininha cobrou 5% na 1ª parcela e o combinado na 2ª.
    let csv = format!(
        "Data de pagamento;Bandeira;Parcela;Valor bruto;Taxa;Valor líquido;NSU\n{};Visa;1/2;100,00;5,00;95,00;N1\n{};Visa;2/2;100,00;4,50;95,50;N2\n",
        br(d(due(&sales[0]), 1)),
        br(due(&sales[1]))
    );
    let r = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"acquirer","file_name":"vendas.csv","content": csv}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(r["matched"], 2);
    let div = s
        .get(&app, "/api/finance/fee-divergences")
        .await
        .ok()
        .clone();
    let rows = div["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fee_cents"], 500);
    assert_eq!(rows[0]["expected_fee_cents"], 450);
    assert_eq!(rows[0]["diff_cents"], 50);
    assert_eq!(rows[0]["installment"], 1);
    assert_eq!(div["diff_cents"], 50);
    // As parcelas ficaram baixadas na data do repasse.
    assert_eq!(entry(&app, &s, &sid(&sales[1])).await["status"], "settled");

    // Bruto, taxa e líquido que não fecham: recusado com a linha.
    let bad = format!("data;bruto;taxa;liquido\n{};100,00;4,50;90,00\n", br(t));
    let e = s
        .post(
            &app,
            "/api/finance/statements",
            json!({"account_id": bank, "kind":"acquirer","content": bad}),
        )
        .await;
    assert!(
        e.status(400)["message"]
            .as_str()
            .unwrap()
            .starts_with("Linha 2")
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn dre_fluxo_de_caixa_e_exportacao_contabil(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin15-dre").await;
    let x = setup(&app, &s).await;
    let t = today(&app, &s).await;
    let cashm = method(&app, &s, "cash").await;
    let credit = method(&app, &s, "credit").await;
    let bank = account(&app, &s, "bank").await;
    let caixa_id = sid(&account(&app, &s, "cash").await);
    s.post(
        &app,
        "/api/cash/sessions",
        json!({"account_id": caixa_id, "opening_cents": 0}),
    )
    .await;
    // Vendas: R$ 100 em dinheiro e R$ 100 no crédito à vista (3,2%).
    billed(
        &app,
        &s,
        None,
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro}]),
        json!([{"kind":"method","method_id":cashm,"amount_cents":10000}]),
    )
    .await;
    billed(
        &app,
        &s,
        None,
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro}]),
        json!([{"kind":"method","method_id":credit,"amount_cents":10000}]),
    )
    .await;
    // Despesas: aluguel (fixa) R$ 60 e material (variável) R$ 10.
    let aluguel = category(&app, &s, "Aluguel").await;
    assert_eq!(aluguel["fixed"], true);
    assert_eq!(aluguel["dre_group"], "expense");
    assert_eq!(category(&app, &s, "Comissões").await["dre_group"], "none");
    assert_eq!(category(&app, &s, "Gorjetas").await["dre_group"], "none");
    s.post(&app, "/api/finance/entries", json!({"direction":"out","description":"Aluguel","gross_cents":6000,"due_on": d(t, 10).to_string(),"competence_on": t.to_string(),"category_id": sid(&aluguel),"account_id": sid(&bank)}))
        .await
        .status(201);
    let gerais = category(&app, &s, "Despesas gerais").await;
    s.post(&app, "/api/finance/entries", json!({"direction":"out","description":"Material","gross_cents":1000,"due_on": t.to_string(),"category_id": sid(&gerais),"account_id": sid(&bank)}))
        .await
        .status(201);

    let r = s
        .get(&app, &format!("/api/finance/dre?from={t}&to={t}"))
        .await
        .ok()
        .clone();
    let dre = &r["dre"];
    assert_eq!(dre["revenue_cents"], 20000);
    assert_eq!(dre["deductions_cents"], 320);
    assert_eq!(r["card_fees_cents"], 320);
    // Comissão de 40% nas duas vendas é custo (apurada, não paga).
    assert_eq!(r["commissions_cents"], 8000);
    assert_eq!(dre["costs_cents"], 8000);
    assert_eq!(dre["fixed_expenses_cents"], 6000);
    assert_eq!(dre["variable_expenses_cents"], 1000);
    assert_eq!(dre["result_cents"], 20000 - 320 - 8000 - 6000 - 1000);
    // Margem de contribuição = (19.680 - 8.000 - 1.000) / 20.000 = 53,4%.
    assert_eq!(dre["contribution_bp"], 5340);
    // Ponto de equilíbrio: 6.000 / 0,534 → R$ 112,36 (arredondado para cima).
    assert_eq!(dre["breakeven_cents"], 11236);
    assert_eq!(r["previous"]["revenue_cents"], 0);

    // Classificar "Despesas gerais" como fixa muda o ponto de equilíbrio.
    s.put(
        &app,
        &format!("/api/finance/categories/{}", sid(&gerais)),
        json!({"direction":"out","name":"Despesas gerais","dre_group":"lucro"}),
    )
    .await
    .status(400);
    s.put(
        &app,
        &format!("/api/finance/categories/{}", sid(&gerais)),
        json!({"direction":"out","name":"Despesas gerais","fixed": true,"ledger_code":"4.1.9"}),
    )
    .await
    .ok();
    let r2 = s
        .get(&app, &format!("/api/finance/dre?from={t}&to={t}"))
        .await
        .ok()
        .clone();
    assert_eq!(r2["dre"]["fixed_expenses_cents"], 7000);
    assert_eq!(
        category(&app, &s, "Despesas gerais").await["dre_group"],
        "expense"
    );

    // Fluxo de caixa: aluguel previsto daqui a 10 dias derruba o saldo.
    let f = s
        .get(
            &app,
            &format!("/api/finance/cash-flow?from={}&to={}", d(t, -2), d(t, 40)),
        )
        .await
        .ok()
        .clone();
    let days = f["days"].as_array().unwrap();
    assert_eq!(days.len(), 43);
    let at = |off: i64| {
        days.iter()
            .find(|x| x["day"] == d(t, off).to_string())
            .unwrap()
            .clone()
    };
    assert_eq!(at(-1)["projected"], false);
    assert_eq!(at(1)["projected"], true);
    assert_eq!(at(10)["planned_out_cents"], 6000);
    assert_eq!(
        at(10)["balance_cents"].as_i64().unwrap(),
        at(9)["balance_cents"].as_i64().unwrap() - 6000
    );
    // O crédito à vista cai em 30 dias, líquido da taxa.
    assert_eq!(at(30)["planned_in_cents"], 9680);
    assert_eq!(f["closing_cents"], days.last().unwrap()["balance_cents"]);
    s.get(
        &app,
        &format!("/api/finance/cash-flow?from={}&to={}", t, d(t, 400)),
    )
    .await
    .status(400);

    // Exportação contábil com os códigos do plano de contas.
    s.put(
        &app,
        &format!("/api/finance/accounts/{}", sid(&bank)),
        json!({"name": bank["name"],"kind":"bank","opening_cents":0,"ledger_code":"1.1.2"}),
    )
    .await
    .ok();
    s.put(
        &app,
        &format!("/api/finance/accounts/{}", sid(&bank)),
        json!({"name": bank["name"],"kind":"bank","ledger_code":"1 1 2"}),
    )
    .await
    .status(400);
    let ex = s
        .get(
            &app,
            &format!("/api/finance/accounting-export?from={t}&to={t}"),
        )
        .await
        .ok()
        .clone();
    let rows = ex["rows"].as_array().unwrap();
    assert!(!rows.is_empty());
    let material = rows.iter().find(|r| r["description"] == "Material");
    assert!(material.is_none(), "em aberto não vai para o contador");
    let missing = ex["missing_codes"].as_array().unwrap();
    assert!(missing.iter().any(|m| m == "Vendas (comandas)"));

    // Contador lê o resultado e exporta; profissional não.
    let acc = app.member(&s, "accountant", false).await;
    acc.get(&app, "/api/finance/dre").await.ok();
    acc.get(&app, "/api/finance/cash-flow").await.ok();
    acc.get(&app, "/api/finance/accounting-export").await.ok();
    acc.put(
        &app,
        &format!("/api/finance/categories/{}", sid(&gerais)),
        json!({"direction":"out","name":"X"}),
    )
    .await
    .status(403);
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/finance/dre").await.status(403);
    pro.get(&app, "/api/finance/accounting-export")
        .await
        .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn notas_fiscais_emitir_cancelar_e_reemitir(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("fin15-nf").await;
    let x = setup(&app, &s).await;
    let cashm = method(&app, &s, "cash").await;
    let caixa_id = sid(&account(&app, &s, "cash").await);
    s.post(
        &app,
        "/api/cash/sessions",
        json!({"account_id": caixa_id, "opening_cents": 0}),
    )
    .await;
    let cli = s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Joana Prado","document":"529.982.247-25"}),
        )
        .await
        .status(201)
        .clone();
    let order = billed(
        &app,
        &s,
        Some(&sid(&cli)),
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro},{"kind":"product","product_id":x.shampoo,"qty_milli":2000}]),
        json!([{"kind":"method","method_id":cashm,"amount_cents":20000}]),
    )
    .await;

    // Sem cadastro fiscal: diz o que falta.
    let v = s.get(&app, "/api/fiscal/settings").await.ok().clone();
    assert!(
        v["missing_nfse"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "CNPJ")
    );
    assert_eq!(v["simulated"], true);
    let e = s
        .post(
            &app,
            &format!("/api/orders/{order}/invoices"),
            json!({"kind":"nfse"}),
        )
        .await;
    assert!(e.status(409)["message"].as_str().unwrap().contains("CNPJ"));
    s.put(
        &app,
        "/api/fiscal/settings",
        json!({"cnpj":"11.222.333/0001-80"}),
    )
    .await
    .status(400);
    let fiscal = json!({"cnpj":"11.222.333/0001-81","im":"123456","ie":"110042490114","regime":"simples","iss_bp":500,
        "service_code":"06.01","city_code":"3550308","csc_id":"1","csc":"SEGREDO-CSC"});
    let v = s
        .put(&app, "/api/fiscal/settings", fiscal.clone())
        .await
        .ok()
        .clone();
    assert!(v["missing_nfse"].as_array().unwrap().is_empty());
    assert_eq!(v["has_csc"], true);
    assert_eq!(v["settings"]["csc"], "", "o CSC não volta para a tela");
    // Salvar sem CSC mantém o atual.
    let mut no_csc = fiscal.clone();
    no_csc["csc"] = json!("");
    assert_eq!(
        s.put(&app, "/api/fiscal/settings", no_csc).await.ok()["has_csc"],
        true
    );

    // NFS-e do serviço: R$ 100 com ISS de 5%.
    let n = s
        .post(
            &app,
            &format!("/api/orders/{order}/invoices"),
            json!({"kind":"nfse"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(n["status"], "authorized");
    assert_eq!(n["number"], 1);
    assert_eq!(n["amount_cents"], 10000);
    assert_eq!(n["tax_cents"], 500);
    assert_eq!(n["payload"]["taker_document"], "52998224725");
    s.post(
        &app,
        &format!("/api/orders/{order}/invoices"),
        json!({"kind":"nfse"}),
    )
    .await
    .status(409);
    // NFC-e do produto, com chave de acesso de 44 dígitos.
    let c = s
        .post(
            &app,
            &format!("/api/orders/{order}/invoices"),
            json!({"kind":"nfce"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(c["amount_cents"], 10000);
    assert_eq!(c["access_key"].as_str().unwrap().len(), 44);
    let (status, xml) = app
        .raw(&format!("/api/fiscal/documents/{}/xml", sid(&n)), &s.token)
        .await;
    assert_eq!(status, 200);
    assert!(
        String::from_utf8(xml)
            .unwrap()
            .contains("<numero>1</numero>")
    );

    // Comanda com nota não reabre.
    s.post(
        &app,
        &format!("/api/orders/{order}/reopen"),
        json!({"reason":"erro"}),
    )
    .await
    .status(409);

    // Cancelar: motivo de 15 a 255 letras, permissão especial.
    let pro = app.member(&s, "professional", true).await;
    pro.post(
        &app,
        &format!("/api/fiscal/documents/{}/cancel", sid(&n)),
        json!({"reason":"Valor lançado errado"}),
    )
    .await
    .status(403);
    s.post(
        &app,
        &format!("/api/fiscal/documents/{}/cancel", sid(&n)),
        json!({"reason":"errado"}),
    )
    .await
    .status(400);
    let k = s
        .post(
            &app,
            &format!("/api/fiscal/documents/{}/cancel", sid(&n)),
            json!({"reason":"Valor lançado errado na nota"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(k["status"], "cancelled");
    // Reemitir: número novo, ligada à cancelada.
    let re = s
        .post(
            &app,
            &format!("/api/fiscal/documents/{}/reissue", sid(&n)),
            json!({}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(re["status"], "authorized");
    assert_eq!(re["number"], 2);
    assert_eq!(re["reissue_of"], n["id"]);
    s.post(
        &app,
        &format!("/api/fiscal/documents/{}/reissue", sid(&re)),
        json!({}),
    )
    .await
    .status(409);

    // Recusa do emissor: fica "recusada" com o motivo e pode reemitir.
    let recusar = s
        .post(&app, "/api/clients", json!({"full_name":"Recusar"}))
        .await
        .status(201)
        .clone();
    let o2 = billed(
        &app,
        &s,
        Some(&sid(&recusar)),
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro}]),
        json!([{"kind":"method","method_id":cashm,"amount_cents":10000}]),
    )
    .await;
    let rj = s
        .post(
            &app,
            &format!("/api/orders/{o2}/invoices"),
            json!({"kind":"nfse"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(rj["status"], "rejected");
    assert!(rj["error"].as_str().unwrap().contains("Rejeição"));
    assert!(rj["number"].is_null());
    // NF-e exige documento do destinatário.
    s.post(
        &app,
        &format!("/api/orders/{o2}/invoices"),
        json!({"kind":"nfe"}),
    )
    .await
    .status(409);

    // Emissão automática ao faturar.
    let mut auto = fiscal.clone();
    auto["auto_issue"] = json!(true);
    auto["csc"] = json!("");
    s.put(&app, "/api/fiscal/settings", auto).await.ok();
    let o3 = billed(
        &app,
        &s,
        None,
        json!([{"kind":"service","service_id":x.corte,"professional_id":x.pro}]),
        json!([{"kind":"method","method_id":cashm,"amount_cents":10000}]),
    )
    .await;
    let docs = s
        .get(&app, &format!("/api/fiscal/documents?order_id={o3}"))
        .await
        .ok()
        .clone();
    let docs = docs.as_array().unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0]["kind"], "nfse");
    assert_eq!(docs[0]["status"], "authorized");
    assert_eq!(docs[0]["number"], 3);

    // Lista geral: financeiro e contador; profissional só pela comanda.
    let acc = app.member(&s, "accountant", false).await;
    let all = acc.get(&app, "/api/fiscal/documents").await.ok().clone();
    assert_eq!(all.as_array().unwrap().len(), 5);
    let auth = acc
        .get(&app, "/api/fiscal/documents?status=authorized")
        .await
        .ok()
        .clone();
    assert_eq!(auth.as_array().unwrap().len(), 3);
    pro.get(&app, "/api/fiscal/documents").await.status(403);
    pro.get(&app, &format!("/api/fiscal/documents?order_id={o3}"))
        .await
        .ok();
    acc.put(&app, "/api/fiscal/settings", fiscal)
        .await
        .status(403);
}
