//! Comissões (CO-02 a CO-06): regras, simulador, fechamento em lote com
//! vales e bonificações, trava de pagamento duplicado e recibo assinado.

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn today(app: &TestApp, s: &Session) -> String {
    let o = s.get(app, "/api/finance/summary").await.ok().clone();
    o["today"].as_str().unwrap().to_owned()
}

fn method(methods: &Value, kind: &str) -> String {
    methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == kind)
        .map(sid)
        .unwrap()
}

fn account(accounts: &Value, kind: &str) -> String {
    accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == kind)
        .map(sid)
        .unwrap()
}

async fn pro(app: &TestApp, s: &Session, name: &str) -> String {
    sid(s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name": name, "phone": "(11) 91234-5678"}),
        )
        .await
        .status(201))
}

async fn service(app: &TestApp, s: &Session, price: i64, bp: i32) -> String {
    sid(s
        .post(
            app,
            "/api/catalog/services",
            json!({"name": format!("Serviço {price}"), "duration_min": 60, "price_cents": price, "commission_bp": bp}),
        )
        .await
        .status(201))
}

/// Comanda faturada; devolve o detalhe.
async fn billed(app: &TestApp, s: &Session, items: Value, method_id: &str, amount: i64) -> Value {
    let o = s
        .post(app, "/api/orders", json!({"items": items}))
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments":[{"kind":"method","method_id":method_id,"amount_cents":amount}]}),
    )
    .await
    .ok()
    .clone()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn regras_simulador_e_permissoes(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("co-a").await;
    let ana = pro(&app, &s, "Ana").await;
    let corte = service(&app, &s, 10000, 4000).await;
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let credit = method(&methods, "credit");

    // Regras do salão: desconta taxa do cartão e 10% de taxa administrativa.
    let r = s.get(&app, "/api/commissions/settings").await.ok().clone();
    assert_eq!(r["rules"]["assistant_bp"], 1000);
    assert_eq!(r["rules"]["discount_reduces_base"], true);
    s.put(
        &app,
        "/api/commissions/settings",
        json!({"rules": {"admin_fee_bp": 20000}}),
    )
    .await
    .status(400);
    s.put(
        &app,
        "/api/commissions/settings",
        json!({"rules": {"deduct_card_fees": true, "admin_fee_bp": 1000, "assistant_bp": 1000}}),
    )
    .await
    .ok();
    // Ana recebe comissão sobre cortesia.
    let o = s
        .put(
            &app,
            &format!("/api/commissions/professionals/{ana}/rules"),
            json!({"overrides": {"courtesy_pays": true}}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(o["effective"]["courtesy_pays"], true);
    assert_eq!(o["effective"]["admin_fee_bp"], 1000);

    let b = billed(
        &app,
        &s,
        json!([
            {"kind":"service","service_id":corte,"professional_id":ana},
            {"kind":"service","service_id":corte,"professional_id":ana,"courtesy":true}
        ]),
        &credit,
        10000,
    )
    .await;
    let fee: i64 = b["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["fee_cents"].as_i64().unwrap())
        .sum();
    assert!(fee > 0);
    let cm = b["commissions"].as_array().unwrap();
    assert_eq!(cm.len(), 2);
    let after_fee = 10000 - fee;
    let base = after_fee - (after_fee * 1000 + 5000) / 10000;
    assert_eq!(cm[0]["base_cents"], base);
    assert_eq!(cm[0]["amount_cents"], (base * 4000 + 5000) / 10000);
    let steps: Vec<&str> = cm[0]["detail"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "Valor do item",
            "Taxa da maquininha (parte do item)",
            "Taxa administrativa (10%)",
            "Base da comissão",
            "Comissão de 40%"
        ]
    );
    // Cortesia: preço de tabela, sem taxa do cartão, com taxa administrativa.
    assert_eq!(cm[1]["base_cents"], 9000);
    assert_eq!(cm[1]["amount_cents"], 3600);

    // Simulador explica e soma.
    let sim = s
        .get(
            &app,
            &format!("/api/commissions/simulate?professional_id={ana}"),
        )
        .await
        .ok()
        .clone();
    let total = cm[0]["amount_cents"].as_i64().unwrap() + 3600;
    assert_eq!(sim["commissions_cents"], total);
    assert_eq!(sim["total_cents"], total);
    assert_eq!(sim["lines"].as_array().unwrap().len(), 2);
    let sum = s.get(&app, "/api/commissions/summary").await.ok().clone();
    let row = sum["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["professional_id"] == ana.as_str())
        .unwrap();
    assert_eq!(row["total_cents"], total);

    // Profissional: vê só o que é dela, não mexe em regras nem fecha.
    let p = app.member(&s, "professional", true).await;
    let me = p.professional_id.clone().unwrap();
    p.put(&app, "/api/commissions/settings", json!({"rules": {}}))
        .await
        .status(403);
    p.get(
        &app,
        &format!("/api/commissions/simulate?professional_id={ana}"),
    )
    .await
    .status(403);
    let mine = p.get(&app, "/api/commissions/lines").await.ok().clone();
    assert!(mine.as_array().unwrap().is_empty());
    let mine = p.get(&app, "/api/commissions/summary").await.ok().clone();
    assert!(
        mine["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["professional_id"] == me.as_str())
    );
    let t = today(&app, &s).await;
    p.post(
        &app,
        "/api/commissions/closings",
        json!({"from": t, "to": t, "professional_ids": [ana]}),
    )
    .await
    .status(403);
    p.post(
        &app,
        "/api/commissions/adjustments",
        json!({"professional_id": me, "kind": "bonus", "amount_cents": 100, "notes": "x"}),
    )
    .await
    .status(403);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn fechamento_em_lote_com_vales_e_trava(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("co-b").await;
    let ana = pro(&app, &s, "Ana").await;
    let bia = pro(&app, &s, "Bia").await;
    let corte = service(&app, &s, 10000, 5000).await;
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash_m = method(&methods, "cash");
    let accounts = s.get(&app, "/api/finance/accounts").await.ok().clone();
    let cash = account(&accounts, "cash");
    let t = today(&app, &s).await;

    let o1 = billed(
        &app,
        &s,
        json!([{"kind":"service","service_id":corte,"professional_id":ana}]),
        &cash_m,
        10000,
    )
    .await;
    billed(
        &app,
        &s,
        json!([{"kind":"service","service_id":corte,"professional_id":bia}]),
        &cash_m,
        10000,
    )
    .await;
    // Ana: comissão 50, bônus 10, desconto 5, vales de 30 e 40 (só o primeiro cabe).
    let bonus = s
        .post(&app, "/api/commissions/adjustments", json!({"professional_id": ana, "kind": "bonus", "amount_cents": 1000, "notes": "Meta da semana"}))
        .await
        .status(201)
        .clone();
    s.post(&app, "/api/commissions/adjustments", json!({"professional_id": ana, "kind": "deduction", "amount_cents": 500, "notes": "Toalha"}))
        .await
        .status(201);
    s.post(
        &app,
        "/api/commissions/adjustments",
        json!({"professional_id": ana, "kind": "gift", "amount_cents": 500, "notes": "x"}),
    )
    .await
    .status(400);
    let v1 = s
        .post(
            &app,
            "/api/finance/entries",
            json!({"kind":"advance","direction":"out","description":"Vale 1","gross_cents":3000,
            "due_on": t,"settled_on": t,"account_id": cash,"professional_id": ana}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        "/api/finance/entries",
        json!({"kind":"advance","direction":"out","description":"Vale 2","gross_cents":4000,
            "due_on": t,"settled_on": t,"account_id": cash,"professional_id": ana}),
    )
    .await
    .status(201);
    let v1 = sid(&v1[0]);

    // Estornar bônus ainda pendente funciona; comissão de comanda não.
    let extra = s
        .post(&app, "/api/commissions/adjustments", json!({"professional_id": bia, "kind": "bonus", "amount_cents": 700, "notes": "Engano"}))
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        &format!("/api/commissions/lines/{}/reverse", sid(&extra)),
        json!({}),
    )
    .await
    .status(204);
    let order_line = o1["commissions"][0]["id"].as_str().unwrap().to_owned();
    s.post(
        &app,
        &format!("/api/commissions/lines/{order_line}/reverse"),
        json!({}),
    )
    .await
    .status(409);

    // Fecha as duas em lote.
    let r = s
        .post(
            &app,
            "/api/commissions/closings",
            json!({"from": t, "to": t, "professional_ids": [ana, bia]}),
        )
        .await
        .status(201)
        .clone();
    let created = r["created"].as_array().unwrap();
    assert_eq!(created.len(), 2);
    let ca = created
        .iter()
        .find(|c| c["professional_id"] == ana.as_str())
        .unwrap();
    assert_eq!(ca["commissions_cents"], 5000);
    assert_eq!(ca["bonus_cents"], 1000);
    assert_eq!(ca["deduction_cents"], 500);
    assert_eq!(ca["advances_cents"], 3000);
    assert_eq!(ca["total_cents"], 2500);
    let ca_id = sid(ca);
    let cb_id = sid(created
        .iter()
        .find(|c| c["professional_id"] == bia.as_str())
        .unwrap());

    // De novo: nada entra duas vezes.
    let again = s
        .post(
            &app,
            "/api/commissions/closings",
            json!({"from": t, "to": t, "professional_ids": [ana]}),
        )
        .await
        .status(201)
        .clone();
    assert!(again["created"].as_array().unwrap().is_empty());
    assert_eq!(again["skipped"].as_array().unwrap().len(), 1);
    // Bônus fechado não estorna; vale descontado não cancela; comanda não reabre.
    s.post(
        &app,
        &format!("/api/commissions/lines/{}/reverse", sid(&bonus)),
        json!({}),
    )
    .await
    .status(409);
    let r = s.delete(&app, &format!("/api/finance/entries/{v1}")).await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("fechamento de comissões")
    );
    s.post(
        &app,
        &format!("/api/orders/{}/reopen", sid(&o1)),
        json!({"reason": "Erro"}),
    )
    .await
    .status(409);
    let d = s
        .get(&app, &format!("/api/commissions/closings/{ca_id}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["lines"].as_array().unwrap().len(), 3);
    assert_eq!(d["advances"].as_array().unwrap().len(), 1);
    // O vale 2 segue em aberto para o próximo.
    let sum = s
        .get(&app, &format!("/api/commissions/summary?from={t}&to={t}"))
        .await
        .ok()
        .clone();
    let row = sum["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["professional_id"] == ana.as_str())
        .unwrap();
    assert_eq!(row["advances_open_cents"], 4000);
    assert_eq!(row["closed"]["id"], ca_id.as_str());
    assert_eq!(row["closed"]["total_cents"], 2500);
    assert_eq!(row["lines"], 0);

    // Paga as duas em lote; pagar de novo é recusado.
    let paid = s
        .post(
            &app,
            "/api/commissions/closings/pay",
            json!({"ids": [ca_id, cb_id], "account_id": cash}),
        )
        .await
        .ok()
        .clone();
    assert!(
        paid.as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"] == "paid")
    );
    let txn = paid[0]["transaction_id"].as_str().unwrap().to_owned();
    let r = s
        .post(
            &app,
            "/api/commissions/closings/pay",
            json!({"ids": [ca_id], "account_id": cash}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("já foi pago")
    );
    let e = s
        .get(&app, &format!("/api/finance/entries/{txn}"))
        .await
        .ok()
        .clone();
    assert_eq!(e["direction"], "out");
    assert_eq!(e["status"], "settled");
    assert_eq!(e["category_name"], "Comissões");
    // A saída do pagamento só muda pelo fechamento.
    s.delete(&app, &format!("/api/finance/entries/{txn}"))
        .await
        .status(409);
    // Pago não cancela direto.
    s.post(
        &app,
        &format!("/api/commissions/closings/{ca_id}/cancel"),
        json!({"reason": "x"}),
    )
    .await
    .status(409);

    // Desfaz o pagamento (cancela a saída) e cancela o fechamento.
    s.post(
        &app,
        &format!("/api/commissions/closings/{ca_id}/unpay"),
        json!({"reason": ""}),
    )
    .await
    .status(400);
    let u = s
        .post(
            &app,
            &format!("/api/commissions/closings/{ca_id}/unpay"),
            json!({"reason": "Conta errada"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(u["status"], "closed");
    let e = s
        .get(&app, &format!("/api/finance/entries/{txn}"))
        .await
        .ok()
        .clone();
    assert_eq!(e["status"], "cancelled");
    let c = s
        .post(
            &app,
            &format!("/api/commissions/closings/{ca_id}/cancel"),
            json!({"reason": "Refazer"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["status"], "cancelled");
    // Tudo volta a ficar pendente e o vale fica livre.
    let sim = s
        .get(
            &app,
            &format!("/api/commissions/simulate?professional_id={ana}&from={t}&to={t}"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(sim["lines"].as_array().unwrap().len(), 3);
    assert_eq!(sim["advances"].as_array().unwrap().len(), 2);
    s.post(
        &app,
        "/api/commissions/closings",
        json!({"from": t, "to": t, "professional_ids": [ana]}),
    )
    .await
    .status(201);
    // Auditoria registra o ciclo.
    let a = s
        .get(&app, "/api/audit?entity_type=commission_closing")
        .await
        .ok()
        .clone();
    let actions: Vec<&str> = a
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    for want in [
        "commissions.closed",
        "commissions.paid",
        "commissions.unpaid",
        "commissions.closing_cancelled",
    ] {
        assert!(actions.contains(&want), "{want} em {actions:?}");
    }
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn recibo_assinado_pela_profissional(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("co-c").await;
    let p = app.member(&s, "professional", true).await;
    let me = p.professional_id.clone().unwrap();
    let ana = pro(&app, &s, "Ana").await;
    let corte = service(&app, &s, 10000, 4000).await;
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash_m = method(&methods, "cash");
    let t = today(&app, &s).await;
    for who in [&me, &ana] {
        billed(
            &app,
            &s,
            json!([{"kind":"service","service_id":corte,"professional_id":who}]),
            &cash_m,
            10000,
        )
        .await;
    }
    let r = s
        .post(
            &app,
            "/api/commissions/closings",
            json!({"from": t, "to": t, "professional_ids": [me, ana]}),
        )
        .await
        .status(201)
        .clone();
    let mine = sid(r["created"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["professional_id"] == me.as_str())
        .unwrap());
    let anas = sid(r["created"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["professional_id"] == ana.as_str())
        .unwrap());

    // Profissional vê o próprio fechamento, não o da colega.
    p.get(&app, &format!("/api/commissions/closings/{anas}"))
        .await
        .status(404);
    let l = p.get(&app, "/api/commissions/closings").await.ok().clone();
    assert_eq!(l.as_array().unwrap().len(), 1);
    // Assina no app; segunda vez recusa.
    let sig = "M10 10 L20 20 L30 15 Q40 10 50 20";
    p.post(
        &app,
        &format!("/api/commissions/closings/{mine}/sign"),
        json!({"name": "Pro professional", "signature": "<script>"}),
    )
    .await
    .status(400);
    let d = p
        .post(
            &app,
            &format!("/api/commissions/closings/{mine}/sign"),
            json!({"name": "Pro professional", "signature": sig}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["signed_name"], "Pro professional");
    assert_eq!(d["content_hash"], d["current_hash"]);
    p.post(
        &app,
        &format!("/api/commissions/closings/{mine}/sign"),
        json!({"name": "Pro professional", "signature": sig}),
    )
    .await
    .status(409);
    // A dona não assina no lugar dela.
    s.post(
        &app,
        &format!("/api/commissions/closings/{anas}/sign"),
        json!({"name": "Dona", "signature": sig}),
    )
    .await
    .status(403);

    // Link por WhatsApp para a Ana assinar.
    let link = s
        .post(
            &app,
            &format!("/api/commissions/closings/{anas}/receipt"),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(link["queued"], true);
    let token = link["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    let pub_url = format!("/api/public/commission-receipt/{token}");
    let v = app
        .call(Method::GET, &pub_url, None, None)
        .await
        .ok()
        .clone();
    assert_eq!(v["professional_name"], "Ana");
    assert_eq!(v["total_cents"], 4000);
    assert_eq!(v["lines"][0]["description"], "Comanda nº 2 · Serviço 10000");
    assert!(v["signed_at"].is_null());
    app.call(
        Method::POST,
        &format!("{pub_url}/sign"),
        None,
        Some(json!({"name": "A", "signature": sig})),
    )
    .await
    .status(400);
    let v = app
        .call(
            Method::POST,
            &format!("{pub_url}/sign"),
            None,
            Some(json!({"name": "Ana Souza", "signature": sig})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["signed_name"], "Ana Souza");
    assert!(v["signed_at"].is_string());
    app.call(
        Method::GET,
        "/api/public/commission-receipt/xyz",
        None,
        None,
    )
    .await
    .status(404);
}
