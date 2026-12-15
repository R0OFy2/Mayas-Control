//! Estoque e compras (ES-01, ES-04): compra com rateio, custo médio e contas
//! a pagar; ajustes, perdas e transferências; cancelamento e permissões.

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

fn pos<'a>(list: &'a Value, product: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|p| p["product_id"] == product)
        .unwrap()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn compra_com_rateio_custo_medio_e_contas_a_pagar(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("es-a").await;
    let t = today(&app, &s).await;
    // Shampoo 300 ml a R$ 20,00; tinta 60 g a R$ 30,00.
    let shampoo = s
        .post(&app, "/api/catalog/products", json!({"name":"Shampoo 300 ml","measure":"ml","content_milli":300000,"cost_cents":2000,"sale_price_cents":5000,"min_stock_milli":600000}))
        .await
        .status(201)
        .clone();
    let tinta = s
        .post(&app, "/api/catalog/products", json!({"name":"Tinta 7.1","measure":"g","content_milli":60000,"cost_cents":3000,"sellable":false,"for_use":true}))
        .await
        .status(201)
        .clone();
    let (sh, ti) = (sid(&shampoo), sid(&tinta));

    // Fornecedor com CNPJ validado.
    s.post(
        &app,
        "/api/stock/suppliers",
        json!({"name":"Distribuidora Bela","document":"11.111.111/1111-11"}),
    )
    .await
    .status(400);
    let sup = s
        .post(&app, "/api/stock/suppliers", json!({"name":"Distribuidora Bela","document":"11.222.333/0001-81","phone":"(11) 3333-4444"}))
        .await
        .status(201)
        .clone();

    // Validações da compra.
    s.post(&app, "/api/stock/purchases", json!({"items":[]}))
        .await
        .status(400);
    let r = s
        .post(&app, "/api/stock/purchases", json!({"items":[{"product_id":sh,"qty_milli":1000,"unit_cost_cents":100}],"discount_cents":500}))
        .await;
    assert_eq!(r.status(400)["field"], "discount_cents");

    // 3 shampoos a R$ 25 + 2 tintas a R$ 25 = 125; frete 10, desconto 5 → 130.
    let c = s
        .post(&app, "/api/stock/purchases", json!({
            "supplier_id": sid(&sup), "document":"NF 4521", "freight_cents":1000, "discount_cents":500,
            "items":[{"product_id":sh,"qty_milli":3000,"unit_cost_cents":2500,"lot":"L77","expires_on":"2028-01-31"},
                     {"product_id":ti,"qty_milli":2000,"unit_cost_cents":2500}]}))
        .await
        .status(201)
        .clone();
    let id = sid(&c);
    assert_eq!(c["status"], "draft");
    assert_eq!(c["number"], 1);
    assert_eq!(c["total_cents"], 13000);
    assert_eq!(c["items"][0]["extras_cents"], 300);
    assert_eq!(c["items"][0]["total_cents"], 7800);
    assert_eq!(c["items"][1]["total_cents"], 5200);
    // Rascunho não mexe no estoque.
    let p = s.get(&app, "/api/stock/positions").await.ok().clone();
    assert_eq!(pos(&p, &sh)["qty_milli"], 0);

    // Edita o rascunho: sem desconto → 135.
    let e = s
        .put(&app, &format!("/api/stock/purchases/{id}"), json!({
            "supplier_id": sid(&sup), "document":"NF 4521", "freight_cents":1000, "version": c["version"],
            "items":[{"product_id":sh,"qty_milli":3000,"unit_cost_cents":2500,"lot":"L77","expires_on":"2028-01-31"},
                     {"product_id":ti,"qty_milli":2000,"unit_cost_cents":2500}]}))
        .await
        .ok()
        .clone();
    assert_eq!(e["total_cents"], 13500);

    // Parcelas que não fecham são recusadas.
    let d1 = (t + time::Duration::days(30)).to_string();
    let d2 = (t + time::Duration::days(60)).to_string();
    let r = s
        .post(
            &app,
            &format!("/api/stock/purchases/{id}/receive"),
            json!({"payment":"later","dues":[{"due_on":d1,"amount_cents":5000}]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "dues");
    let split = s
        .get(&app, "/api/stock/purchases/split?total_cents=13500&n=2")
        .await
        .ok()
        .clone();
    assert_eq!(split[0]["amount_cents"], 6750);
    assert_eq!(split[1]["due_on"], d2.as_str());
    let rec = s
        .post(
            &app,
            &format!("/api/stock/purchases/{id}/receive"),
            json!({"payment":"later","dues":[
            {"due_on":d1,"amount_cents":6750},{"due_on":d2,"amount_cents":6750}]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(rec["status"], "received");
    let pays = rec["payables"].as_array().unwrap();
    assert_eq!(pays.len(), 2);
    assert_eq!(
        pays[0]["description"],
        "Compra nº 1 · Distribuidora Bela · 1/2"
    );
    assert_eq!(pays[0]["category_name"], "Compras de estoque");
    assert_eq!(pays[0]["document"], "NF 4521");
    assert_eq!(pays[0]["status"], "open");
    assert_eq!(rec["open_cents"], 13500);
    // Receber de novo não duplica.
    s.post(
        &app,
        &format!("/api/stock/purchases/{id}/receive"),
        json!({"payment":"none"}),
    )
    .await
    .status(409);
    s.put(
        &app,
        &format!("/api/stock/purchases/{id}"),
        json!({"items":[{"product_id":sh,"qty_milli":1000,"unit_cost_cents":1}]}),
    )
    .await
    .status(409);

    // Estoque: 3 × 300 ml e 2 × 60 g; sem saldo anterior, custo = (75 + 6 de frete)/3 = 27,00.
    let p = s.get(&app, "/api/stock/positions").await.ok().clone();
    assert_eq!(pos(&p, &sh)["qty_milli"], 900_000);
    assert_eq!(pos(&p, &ti)["qty_milli"], 120_000);
    assert_eq!(pos(&p, &sh)["cost_cents"], 2700);
    assert_eq!(pos(&p, &ti)["cost_cents"], 2700);
    let m = s
        .get(&app, &format!("/api/stock/movements?purchase_id={id}"))
        .await
        .ok()
        .clone();
    let msh = m
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["product_id"] == sh.as_str())
        .unwrap();
    assert_eq!(msh["reason"], "purchase");
    assert_eq!(msh["lot"], "L77");
    assert_eq!(msh["expires_on"], "2028-01-31");
    assert_eq!(msh["purchase_number"], 1);

    // Segunda compra, já paga: 3 shampoos a R$ 32 → médio (81 + 96) / 6 = 29,50.
    let accounts = s.get(&app, "/api/finance/accounts").await.ok().clone();
    let bank = sid(accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "bank")
        .unwrap());
    let c2 = s
        .post(
            &app,
            "/api/stock/purchases",
            json!({"items":[{"product_id":sh,"qty_milli":3000,"unit_cost_cents":3200}]}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        &format!("/api/stock/purchases/{}/receive", sid(&c2)),
        json!({"payment":"paid"}),
    )
    .await
    .status(400);
    let r2 = s
        .post(
            &app,
            &format!("/api/stock/purchases/{}/receive", sid(&c2)),
            json!({"payment":"paid","account_id":bank}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r2["paid_cents"], 9600);
    assert_eq!(r2["payables"][0]["status"], "settled");
    let p = s.get(&app, "/api/stock/positions").await.ok().clone();
    assert_eq!(pos(&p, &sh)["cost_cents"], 2950);
    assert_eq!(pos(&p, &sh)["qty_milli"], 1_800_000);
    assert_eq!(pos(&p, &sh)["value_cents"], 17700);

    // Conta da compra não se cancela pelo financeiro.
    let txn = pays[0]["id"].as_str().unwrap();
    let r = s.delete(&app, &format!("/api/finance/entries/{txn}")).await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("compra nº 1")
    );

    // Cancelar a compra paga: recusa até estornar a baixa.
    let r = s
        .post(
            &app,
            &format!("/api/stock/purchases/{}/cancel", sid(&c2)),
            json!({"reason":"Devolvida"}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("estorne")
    );
    // A primeira (em aberto) cancela: contas canceladas e estoque estornado.
    s.post(
        &app,
        &format!("/api/stock/purchases/{id}/cancel"),
        json!({"reason":""}),
    )
    .await
    .status(400);
    let cc = s
        .post(
            &app,
            &format!("/api/stock/purchases/{id}/cancel"),
            json!({"reason":"Nota errada"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(cc["status"], "cancelled");
    assert!(
        cc["payables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["status"] == "cancelled")
    );
    let p = s.get(&app, "/api/stock/positions").await.ok().clone();
    assert_eq!(pos(&p, &sh)["qty_milli"], 900_000);
    assert_eq!(pos(&p, &ti)["qty_milli"], 0);
    // Filtros e auditoria.
    let l = s
        .get(&app, "/api/stock/purchases?q=Bela")
        .await
        .ok()
        .clone();
    assert_eq!(l.as_array().unwrap().len(), 1);
    let low = s
        .get(&app, "/api/stock/positions?only=out")
        .await
        .ok()
        .clone();
    assert!(
        low.as_array()
            .unwrap()
            .iter()
            .any(|p| p["product_id"] == ti.as_str())
    );
    let a = s
        .get(&app, "/api/audit?entity_type=purchase")
        .await
        .ok()
        .clone();
    let acts: Vec<&str> = a
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    for want in [
        "purchase.created",
        "purchase.updated",
        "purchase.received",
        "purchase.cancelled",
    ] {
        assert!(acts.contains(&want), "{want}");
    }
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn ajustes_perdas_transferencias_e_permissoes(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("es-b").await;
    let pr = s
        .post(&app, "/api/catalog/products", json!({"name":"Esmalte","measure":"un","content_milli":1000,"cost_cents":800,"sale_price_cents":1500}))
        .await
        .status(201)
        .clone();
    let id = sid(&pr);
    // Entrada sem compra exige motivo.
    s.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"in","qty_milli":10000,"notes":""}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"in","qty_milli":10000,"notes":"Saldo inicial"}),
    )
    .await
    .status(201);
    // Perda maior que o saldo: recusa.
    let r = s
        .post(
            &app,
            "/api/stock/adjustments",
            json!({"product_id":id,"mode":"loss","qty_milli":11000,"notes":"Quebrou"}),
        )
        .await;
    assert!(r.status(409)["message"].as_str().unwrap().contains("10 un"));
    let m = s
        .post(
            &app,
            "/api/stock/adjustments",
            json!({"product_id":id,"mode":"loss","qty_milli":2000,"notes":"Caiu no chão"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(m["reason"], "loss");
    assert_eq!(m["qty_milli"], -2000);
    // Contagem: havia 8, contou 7.
    let m = s
        .post(
            &app,
            "/api/stock/adjustments",
            json!({"product_id":id,"mode":"count","qty_milli":7000,"notes":"Inventário"}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(m["qty_milli"], -1000);
    s.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"count","qty_milli":7000,"notes":"De novo"}),
    )
    .await
    .status(409);
    // Transferência exige outra unidade.
    let me_ = s.get(&app, "/api/auth/me").await.ok().clone();
    let u = sid(&me_["units"][0]);
    s.post(
        &app,
        "/api/stock/transfers",
        json!({"from_unit_id":u,"to_unit_id":u,"product_id":id,"qty_milli":1000}),
    )
    .await
    .status(400);
    s.post(&app, "/api/stock/transfers", json!({"from_unit_id":u,"to_unit_id":uuid::Uuid::now_v7(),"product_id":id,"qty_milli":1000}))
        .await
        .status(400);

    // Profissional: vê o estoque sem custo, não ajusta nem recebe compra.
    let p = app.member(&s, "professional", true).await;
    let list = p.get(&app, "/api/stock/positions").await.ok().clone();
    let me = pos(&list, &id);
    assert_eq!(me["qty_milli"], 7000);
    assert_eq!(me["cost_cents"], 0);
    p.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"loss","qty_milli":1000,"notes":"x"}),
    )
    .await
    .status(403);
    p.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"count","qty_milli":1000,"notes":"x"}),
    )
    .await
    .status(403);
    let c = s
        .post(
            &app,
            "/api/stock/purchases",
            json!({"items":[{"product_id":id,"qty_milli":1000,"unit_cost_cents":800}]}),
        )
        .await
        .status(201)
        .clone();
    p.post(
        &app,
        &format!("/api/stock/purchases/{}/receive", sid(&c)),
        json!({"payment":"none"}),
    )
    .await
    .status(403);
    p.post(
        &app,
        &format!("/api/stock/purchases/{}/cancel", sid(&c)),
        json!({"reason":"x"}),
    )
    .await
    .status(403);
    // Estoquista ajusta e recebe; sem permissão de financeiro não gera conta.
    let st = app.member(&s, "stock", false).await;
    st.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":id,"mode":"count","qty_milli":5000,"notes":"Contagem"}),
    )
    .await
    .status(201);
    st.post(
        &app,
        &format!("/api/stock/purchases/{}/receive", sid(&c)),
        json!({"payment":"none"}),
    )
    .await
    .ok();
    let list = s.get(&app, "/api/stock/positions").await.ok().clone();
    assert_eq!(pos(&list, &id)["qty_milli"], 6000);
    // Movimentos com motivo e autor.
    let mv = s
        .get(&app, &format!("/api/stock/movements?product_id={id}"))
        .await
        .ok()
        .clone();
    assert_eq!(mv.as_array().unwrap().len(), 5);
    assert!(mv[0]["created_by_name"].is_string());
}
