//! Estoque V1.5 e PDV: lotes com bloqueio do vencido (ES-02), pedidos de
//! produto (ES-03), XML de NF-e (ES-05), inventário (ES-06) e venda rápida
//! de balcão (CM-06).

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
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

async fn day(app: &TestApp, s: &Session, offset: i64) -> String {
    let o = s.get(app, "/api/finance/summary").await.ok().clone();
    let t = time::Date::parse(
        o["today"].as_str().unwrap(),
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap();
    (t + time::Duration::days(offset)).to_string()
}

async fn qty(app: &TestApp, s: &Session, product: &str) -> i64 {
    let p = s.get(app, "/api/stock/positions").await.ok().clone();
    p.as_array()
        .unwrap()
        .iter()
        .find(|x| x["product_id"] == product)
        .unwrap()["qty_milli"]
        .as_i64()
        .unwrap()
}

async fn cash(app: &TestApp, s: &Session) -> String {
    let ms = s
        .get(app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    ms.as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap()
}

/// Compra recebida com os lotes informados (embalagens, lote, validade).
async fn buy(app: &TestApp, s: &Session, product: &str, lots: &[(i64, &str, Option<&str>)]) {
    let items: Vec<Value> = lots
        .iter()
        .map(|(q, l, e)| json!({"product_id":product,"qty_milli":q,"unit_cost_cents":1000,"lot":l,"expires_on":e}))
        .collect();
    let c = s
        .post(app, "/api/stock/purchases", json!({"items": items}))
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/stock/purchases/{}/receive", sid(&c)),
        json!({"payment":"none"}),
    )
    .await
    .ok();
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn lotes_fefo_e_bloqueio_do_vencido(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("lot-a").await;
    let cash = cash(&app, &s).await;
    let p = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Máscara 250 g","measure":"un","content_milli":1000,"cost_cents":1000,"sale_price_cents":4000,"barcode":"7890000000017"}))
        .await
        .status(201));
    // Lote A vence antes que o B; o V já venceu.
    let past = day(&app, &s, -3).await;
    buy(
        &app,
        &s,
        &p,
        &[
            (2000, "A", Some("2030-01-31")),
            (3000, "B", Some("2031-06-30")),
            (1000, "V", Some(&past)),
        ],
    )
    .await;
    let lots = s.get(&app, "/api/stock/lots").await.ok().clone();
    let lots = lots.as_array().unwrap();
    assert_eq!(lots.len(), 3);
    assert_eq!(lots[0]["lot"], "V");
    assert_eq!(lots[0]["state"], "expired");
    assert_eq!(lots[1]["lot"], "A");
    assert_eq!(lots[1]["state"], "ok");

    // Venda rápida de 3: sai 2 do A e 1 do B; nada do vencido.
    let sale = s
        .post(
            &app,
            "/api/orders/quick",
            json!({"items":[{"product_id":p,"qty_milli":3000}],
            "payments":[{"kind":"method","method_id":cash,"amount_cents":12000}]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(sale["status"], "billed");
    let order = sid(&sale);
    let mv = s
        .get(
            &app,
            &format!("/api/stock/movements?product_id={p}&reason=sale"),
        )
        .await
        .ok()
        .clone();
    let mut by_lot: Vec<(String, i64)> = mv
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["lot"].as_str().unwrap().to_owned(),
                m["qty_milli"].as_i64().unwrap(),
            )
        })
        .collect();
    by_lot.sort();
    assert_eq!(by_lot, vec![("A".into(), -2000), ("B".into(), -1000)]);

    // Sobram 2 do B e 1 vencido: vender 3 bloqueia pelo vencido, e nada fica gravado.
    let r = s
        .post(
            &app,
            "/api/orders/quick",
            json!({"items":[{"product_id":p,"qty_milli":3000}],
            "payments":[{"kind":"method","method_id":cash,"amount_cents":12000}]}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("vencido")
    );
    assert_eq!(qty(&app, &s, &p).await, 3000);
    let orders = s.get(&app, "/api/orders?status=open").await.ok().clone();
    assert!(
        orders.as_array().unwrap().is_empty(),
        "venda recusada não deixa comanda aberta"
    );

    // Perda do lote vencido escolhido.
    let exp = lots[0]["expires_on"].as_str().unwrap().to_owned();
    s.post(&app, "/api/stock/adjustments", json!({"product_id":p,"mode":"loss","qty_milli":2000,"notes":"Vencido","lot":"V","expires_on":exp}))
        .await
        .status(409);
    s.post(&app, "/api/stock/adjustments", json!({"product_id":p,"mode":"loss","qty_milli":1000,"notes":"Vencido","lot":"V","expires_on":exp}))
        .await
        .status(201);
    let lots = s.get(&app, "/api/stock/lots").await.ok().clone();
    assert_eq!(lots.as_array().unwrap().len(), 1, "só sobra o lote B");

    // Estorno da venda devolve aos mesmos lotes.
    s.post(
        &app,
        &format!("/api/orders/{order}/reopen"),
        json!({"reason":"Cliente desistiu"}),
    )
    .await
    .ok();
    let lots = s.get(&app, "/api/stock/lots").await.ok().clone();
    let names: Vec<(&str, i64)> = lots
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["lot"].as_str().unwrap(), l["qty_milli"].as_i64().unwrap()))
        .collect();
    assert_eq!(names, vec![("A", 2000), ("B", 3000)]);

    // Transferência leva o lote junto.
    let u2 = uuid::Uuid::now_v7().to_string();
    sql(
        &pool,
        &s,
        &format!(
            "INSERT INTO units (tenant_id, id, name) VALUES ('{}', '{u2}', 'Filial Centro')",
            s.tenant_id
        ),
    )
    .await;
    let me = s.get(&app, "/api/auth/me").await.ok().clone();
    let u1 = sid(&me["units"][0]);
    s.post(
        &app,
        "/api/stock/transfers",
        json!({"from_unit_id":u1,"to_unit_id":u2,"product_id":p,"qty_milli":1000}),
    )
    .await
    .status(204);
    let l2 = s
        .get(&app, &format!("/api/stock/lots?unit_id={u2}"))
        .await
        .ok()
        .clone();
    assert_eq!(l2[0]["lot"], "A");
    assert_eq!(l2[0]["qty_milli"], 1000);

    // Venda rápida: idempotente pelo id e exige pagamento completo.
    let id = uuid::Uuid::now_v7().to_string();
    let body = json!({"id": id, "items":[{"product_id":p}], "payments":[{"kind":"method","method_id":cash,"amount_cents":4000}]});
    s.post(&app, "/api/orders/quick", body.clone())
        .await
        .status(201);
    s.post(&app, "/api/orders/quick", body).await.status(409);
    s.post(&app, "/api/orders/quick", json!({"items":[{"product_id":p}], "payments":[{"kind":"method","method_id":cash,"amount_cents":100}]}))
        .await
        .status(400);
    s.post(
        &app,
        "/api/orders/quick",
        json!({"items":[], "payments":[]}),
    )
    .await
    .status(400);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn pedidos_de_produto_da_profissional(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("req-a").await;
    let pro = app.member(&s, "professional", true).await;
    let p = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Oxidante 900 ml","measure":"ml","content_milli":900000,"cost_cents":3000,"sellable":false,"for_use":true}))
        .await
        .status(201));
    buy(&app, &s, &p, &[(2000, "OX1", Some("2031-01-31"))]).await;

    // A profissional pede; quem cuida do estoque é avisado.
    let r = pro
        .post(
            &app,
            "/api/stock/requests",
            json!({"product_id":p,"qty_milli":450000,"notes":"Para a coloração das 15h"}),
        )
        .await
        .status(201)
        .clone();
    let rid = sid(&r);
    assert_eq!(r["status"], "open");
    assert_eq!(r["number"], 1);
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        n.as_array()
            .unwrap()
            .iter()
            .any(|x| x["event"] == "product_request")
    );
    // Quem não é profissional nem do estoque não pede.
    let rec = app.member(&s, "reception", false).await;
    rec.post(
        &app,
        "/api/stock/requests",
        json!({"product_id":p,"qty_milli":1000}),
    )
    .await
    .status(400);
    // A profissional vê só os seus e não separa.
    assert_eq!(
        pro.get(&app, "/api/stock/requests")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    pro.post(
        &app,
        &format!("/api/stock/requests/{rid}/status"),
        json!({"status":"picked"}),
    )
    .await
    .status(403);

    // Estoque separa (avisa a profissional) e entrega (dá baixa no lote).
    s.post(
        &app,
        &format!("/api/stock/requests/{rid}/status"),
        json!({"status":"picked"}),
    )
    .await
    .ok();
    let n = pro.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        n.as_array()
            .unwrap()
            .iter()
            .any(|x| x["title"].as_str().unwrap().contains("separado"))
    );
    let done = s
        .post(
            &app,
            &format!("/api/stock/requests/{rid}/status"),
            json!({"status":"done"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(done["status"], "done");
    assert_eq!(qty(&app, &s, &p).await, 1_800_000 - 450_000);
    let mv = s
        .get(
            &app,
            &format!("/api/stock/movements?product_id={p}&reason=consumption"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(mv[0]["lot"], "OX1");
    assert!(mv[0]["professional_name"].is_string());
    // Entregue não volta nem cancela.
    s.post(
        &app,
        &format!("/api/stock/requests/{rid}/status"),
        json!({"status":"cancelled","reason":"x"}),
    )
    .await
    .status(409);

    // A profissional cancela o próprio pedido aberto; o estoque precisa de motivo.
    let r2 = sid(pro
        .post(
            &app,
            "/api/stock/requests",
            json!({"product_id":p,"qty_milli":1000}),
        )
        .await
        .status(201));
    pro.post(
        &app,
        &format!("/api/stock/requests/{r2}/status"),
        json!({"status":"cancelled"}),
    )
    .await
    .ok();
    let r3 = sid(pro
        .post(
            &app,
            "/api/stock/requests",
            json!({"product_id":p,"qty_milli":1000}),
        )
        .await
        .status(201));
    s.post(
        &app,
        &format!("/api/stock/requests/{r3}/status"),
        json!({"status":"cancelled"}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &format!("/api/stock/requests/{r3}/status"),
        json!({"status":"cancelled","reason":"Sem estoque do tom"}),
    )
    .await
    .ok();
    let open = s
        .get(&app, "/api/stock/requests?status=open")
        .await
        .ok()
        .clone();
    assert!(open.as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn inventario_por_contagem(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("inv-a").await;
    let a = sid(s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Esmalte","measure":"un","content_milli":1000,"cost_cents":500}),
        )
        .await
        .status(201));
    let b = sid(s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Acetona","measure":"ml","content_milli":500000,"cost_cents":800}),
        )
        .await
        .status(201));
    buy(&app, &s, &a, &[(10_000, "", None)]).await;
    buy(&app, &s, &b, &[(2000, "", None)]).await;

    let inv = s
        .post(
            &app,
            "/api/stock/inventories",
            json!({"notes":"Fechamento do mês"}),
        )
        .await
        .status(201)
        .clone();
    let id = sid(&inv);
    assert_eq!(inv["status"], "open");
    assert!(inv["lines"].as_array().unwrap().len() >= 2);
    s.post(&app, "/api/stock/inventories", json!({}))
        .await
        .status(409);

    // Diferença sem motivo é recusada; "outro" pede descrição.
    let url = |p: &str| format!("/api/stock/inventories/{id}/items/{p}");
    let r = s.put(&app, &url(&a), json!({"counted_milli":8000})).await;
    assert_eq!(r.status(400)["field"], "reason");
    s.put(
        &app,
        &url(&a),
        json!({"counted_milli":8000,"reason":"other"}),
    )
    .await
    .status(400);
    let c = s
        .put(
            &app,
            &url(&a),
            json!({"counted_milli":8000,"reason":"loss","reason_notes":"2 quebrados"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["line"]["expected_milli"], 10_000);
    assert_eq!(c["count"]["differences"], 1);
    assert_eq!(
        c["count"]["difference_cents"], -2000,
        "2 un pelo custo médio de R$ 10"
    );
    // Igual ao sistema: sem motivo.
    s.put(&app, &url(&b), json!({"counted_milli":1_000_000}))
        .await
        .ok();

    // Profissional sem estoque não conta; encerrar exige permissão especial.
    let pro = app.member(&s, "professional", true).await;
    pro.put(&app, &url(&a), json!({"counted_milli":1}))
        .await
        .status(403);
    pro.post(
        &app,
        &format!("/api/stock/inventories/{id}/close"),
        json!({}),
    )
    .await
    .status(403);

    let closed = s
        .post(
            &app,
            &format!("/api/stock/inventories/{id}/close"),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(closed["status"], "closed");
    assert_eq!(closed["lines"].as_array().unwrap().len(), 2);
    assert_eq!(qty(&app, &s, &a).await, 8000);
    assert_eq!(qty(&app, &s, &b).await, 1_000_000);
    let mv = s
        .get(
            &app,
            &format!("/api/stock/movements?product_id={a}&reason=loss"),
        )
        .await
        .ok()
        .clone();
    assert!(
        mv[0]["notes"]
            .as_str()
            .unwrap()
            .contains("Perda ou quebra: 2 quebrados")
    );
    s.put(&app, &url(&a), json!({"counted_milli":1}))
        .await
        .status(409);
    // Pode abrir outro depois de encerrar.
    let n = s
        .post(&app, "/api/stock/inventories", json!({}))
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        &format!("/api/stock/inventories/{}/cancel", sid(&n)),
        json!({}),
    )
    .await
    .status(204);
    let list = s.get(&app, "/api/stock/inventories").await.ok().clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
}

const NFE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<nfeProc xmlns="http://www.portalfiscal.inf.br/nfe" versao="4.00"><NFe><infNFe Id="NFe35261211222333000181550010000123451000123456" versao="4.00">
<ide><serie>1</serie><nNF>12345</nNF><dhEmi>2026-12-01T10:15:00-03:00</dhEmi></ide>
<emit><CNPJ>11222333000181</CNPJ><xNome>Distribuidora Beleza Pura Ltda</xNome><xFant>Beleza Pura</xFant></emit>
<det nItem="1"><prod><cProd>PD-500</cProd><cEAN>7891234567895</cEAN><xProd>PO DESCOLORANTE 500G</xProd><NCM>33059000</NCM><uCom>UN</uCom><qCom>4.0000</qCom><vUnCom>45.00</vUnCom><vProd>180.00</vProd>
<rastro><nLote>L2026A</nLote><qLote>3.000</qLote><dVal>2028-06-01</dVal></rastro><rastro><nLote>L2026B</nLote><qLote>1.000</qLote><dVal>2028-09-01</dVal></rastro></prod></det>
<det nItem="2"><prod><cProd>OX20-CX</cProd><cEAN>SEM GTIN</cEAN><xProd>OX 20 VOL 900ML CX C/6</xProd><NCM>33059000</NCM><uCom>CX</uCom><qCom>2.0000</qCom><vUnCom>90.00</vUnCom><vProd>180.00</vProd></prod></det>
<total><ICMSTot><vProd>360.00</vProd><vFrete>20.00</vFrete><vSeg>0</vSeg><vDesc>0</vDesc><vIPI>0</vIPI><vST>0</vST><vOutro>0</vOutro><vNF>380.00</vNF></ICMSTot></total>
<cobr><dup><nDup>001</nDup><dVenc>2027-01-07</dVenc><vDup>190.00</vDup></dup><dup><nDup>002</nDup><dVenc>2027-02-06</dVenc><vDup>190.00</vDup></dup></cobr>
</infNFe></NFe></nfeProc>"#;

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn importa_xml_da_nfe(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("nfe-a").await;
    let po = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Pó descolorante 500 g","measure":"g","content_milli":500000,"cost_cents":4000,"barcode":"7891234567895"}))
        .await
        .status(201));
    let ox = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"OX 20 vol 900 ml","measure":"ml","content_milli":900000,"cost_cents":1400}))
        .await
        .status(201));
    s.post(&app, "/api/stock/nfe/preview", json!({"xml":"<nada/>"}))
        .await
        .status(400);

    let pv = s
        .post(&app, "/api/stock/nfe/preview", json!({"xml": NFE}))
        .await
        .ok()
        .clone();
    assert_eq!(pv["nfe"]["number"], "12345");
    assert!(
        pv["supplier_id"].is_null(),
        "fornecedor ainda não cadastrado"
    );
    assert_eq!(pv["lines"][0]["product_id"], po.as_str());
    assert_eq!(pv["lines"][0]["matched_by"], "barcode");
    assert!(pv["lines"][1]["product_id"].is_null());

    // Item sem produto é recusado.
    s.post(
        &app,
        "/api/stock/nfe/import",
        json!({"xml": NFE, "items":[{"index":0,"product_id":po}]}),
    )
    .await
    .status(400);
    let c = s
        .post(
            &app,
            "/api/stock/nfe/import",
            json!({"xml": NFE, "items":[
            {"index":0,"product_id":po},{"index":1,"product_id":ox,"factor_milli":6000}]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(c["status"], "draft");
    assert_eq!(c["supplier_name"], "Beleza Pura");
    assert_eq!(c["document"], "NF-e 12345 série 1");
    assert_eq!(c["total_cents"], 38000);
    assert_eq!(c["nfe_dues"].as_array().unwrap().len(), 2);
    let items = c["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "um item por lote + o OX");
    assert_eq!(items[0]["lot"], "L2026A");
    assert_eq!(items[0]["qty_milli"], 3000);
    assert_eq!(items[2]["qty_milli"], 12_000, "2 caixas com 6 frascos");
    assert_eq!(items[2]["unit_cost_cents"], 1500);
    // A mesma nota não entra duas vezes.
    s.post(
        &app,
        "/api/stock/nfe/import",
        json!({"xml": NFE, "items":[
        {"index":0,"product_id":po},{"index":1,"product_id":ox,"factor_milli":6000}]}),
    )
    .await
    .status(409);
    let pv = s
        .post(&app, "/api/stock/nfe/preview", json!({"xml": NFE}))
        .await
        .ok()
        .clone();
    assert_eq!(pv["duplicate_purchase"], 1);
    // Fornecedor e códigos lembrados para a próxima nota.
    assert!(pv["supplier_id"].is_string());
    assert_eq!(pv["lines"][1]["product_id"], ox.as_str());
    assert_eq!(pv["lines"][1]["matched_by"], "code");
    assert_eq!(pv["lines"][1]["factor_milli"], 6000);

    // Recebe com as parcelas da nota: lotes entram no estoque.
    let id = sid(&c);
    let dues: Vec<Value> = c["nfe_dues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| json!({"due_on": d["due_on"], "amount_cents": d["amount_cents"]}))
        .collect();
    s.post(
        &app,
        &format!("/api/stock/purchases/{id}/receive"),
        json!({"payment":"later","dues":dues}),
    )
    .await
    .ok();
    let lots = s.get(&app, "/api/stock/lots").await.ok().clone();
    let l: Vec<&str> = lots
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["lot"].as_str().unwrap())
        .collect();
    assert_eq!(l, vec!["L2026A", "L2026B"]);
    assert_eq!(qty(&app, &s, &ox).await, 12 * 900_000);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn avisos_de_validade_e_minimo(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("alr-a").await;
    let p = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Creme","measure":"un","content_milli":1000,"cost_cents":1000,"min_stock_milli":5000}))
        .await
        .status(201));
    let soon = day(&app, &s, 10).await;
    buy(&app, &s, &p, &[(2000, "C1", Some(&soon))]).await;
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let run = || async {
        let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
            .await
            .unwrap();
        let n = mayas_api::jobs::stock_alerts(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
        n
    };
    assert_eq!(run().await, 2, "lote vencendo e abaixo do mínimo");
    assert_eq!(run().await, 0, "não repete");
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    let titles: Vec<&str> = n
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap())
        .collect();
    assert!(titles.iter().any(|t| t.contains("vence em 10 dias")));
    assert!(titles.iter().any(|t| t.contains("abaixo do mínimo")));
    // Lote novo já vencido: outro aviso, uma vez só.
    let past = day(&app, &s, -1).await;
    buy(&app, &s, &p, &[(1000, "C0", Some(&past))]).await;
    assert_eq!(run().await, 1);
    assert_eq!(run().await, 0);
}
