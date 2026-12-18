//! Comandas (CM-01 a CM-05, CM-07, CM-08, AG-08): itens, descontos,
//! faturamento atômico com pagamentos, parcelas, troco, crédito, gorjeta,
//! comissões e estoque; reabertura com estorno; recibo público.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

struct Setup {
    ana: String,
    bia: String,
    corte: String,
    tintura: String,
    shampoo: String,
    tinta: String,
    cliente: String,
    cash: String,
    credit: String,
    pix: String,
}

async fn setup(app: &TestApp, s: &Session) -> Setup {
    let ana = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Ana Paula"}),
        )
        .await
        .status(201)
        .clone();
    let bia = s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Bia"}),
        )
        .await
        .status(201)
        .clone();
    let corte = s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,"commission_bp":4000}),
        )
        .await
        .status(201)
        .clone();
    let tinta = s
        .post(app, "/api/catalog/products", json!({"name":"Tinta 7.1","measure":"g","content_milli":60000,"cost_cents":3000,"sellable":false,"for_use":true}))
        .await
        .status(201)
        .clone();
    let tintura = s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Tintura","duration_min":90,"price_cents":20000,"commission_bp":5000,"commission_deducts_cost":true,
                   "additional_cost_cents":1000, "products":[{"product_id": sid(&tinta), "qty_milli": 30000}]}),
        )
        .await
        .status(201)
        .clone();
    let shampoo = s
        .post(app, "/api/catalog/products", json!({"name":"Shampoo 300 ml","measure":"ml","content_milli":300000,"cost_cents":2000,"sale_price_cents":5000,"commission_bp":1000}))
        .await
        .status(201)
        .clone();
    let cliente = s
        .post(
            app,
            "/api/clients",
            json!({"full_name":"Mariana Albuquerque","phone":"(11) 98765-4321"}),
        )
        .await
        .status(201)
        .clone();
    let methods = s
        .get(app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let by = |k: &str| {
        methods
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["kind"] == k)
            .map(sid)
            .unwrap()
    };
    Setup {
        ana: sid(&ana),
        bia: sid(&bia),
        corte: sid(&corte),
        tintura: sid(&tintura),
        shampoo: sid(&shampoo),
        tinta: sid(&tinta),
        cliente: sid(&cliente),
        cash: by("cash"),
        credit: by("credit"),
        pix: by("pix"),
    }
}

async fn stock_of(pool: &PgPool, tenant: &str, product: &str) -> i64 {
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.parse::<uuid::Uuid>().unwrap().into())
        .await
        .unwrap();
    let v: Option<i64> =
        sqlx::query_scalar("SELECT qty_milli FROM stock_balances WHERE product_id = $1")
            .bind(product.parse::<uuid::Uuid>().unwrap())
            .fetch_optional(tx.conn())
            .await
            .unwrap();
    tx.commit().await.unwrap();
    v.unwrap_or(0)
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn faturamento_completo_e_reabertura(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("cm-a").await;
    let x = setup(&app, &s).await;

    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id": x.cliente, "items":[
                {"kind":"service","service_id":x.corte,"professional_id":x.ana},
                {"kind":"product","product_id":x.shampoo,"professional_id":x.ana,"qty_milli":2000,"discount_cents":1000},
                {"kind":"service","service_id":x.tintura,"professional_id":x.ana,"assistant_id":x.bia}
            ]}),
        )
        .await;
    let o = o.status(201).clone();
    let id = sid(&o);
    assert_eq!(o["number"], 1);
    assert_eq!(o["status"], "open");
    // 100 + (2×50 − 10) + 200 = 390
    assert_eq!(o["totals"]["total_cents"], 39000);

    // Desconto geral de R$ 10 e validações.
    let r = s
        .put(
            &app,
            &format!("/api/orders/{id}"),
            json!({"client_id":x.cliente,"discount_cents":50000,"version":o["version"]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "discount_cents");
    let d = s
        .put(
            &app,
            &format!("/api/orders/{id}"),
            json!({"client_id":x.cliente,"discount_cents":1000,"version":o["version"]}),
        )
        .await;
    let d = d.ok().clone();
    assert_eq!(d["totals"]["total_cents"], 38000);
    assert_eq!(d["totals"]["general_discount_cents"], 1000);

    // Faltando dinheiro sem débito: recusa.
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id}/bill"),
            json!({"payments":[{"kind":"method","method_id":x.pix,"amount_cents":10000}]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "payments");
    // Cartão acima do devido: recusa (só dinheiro tem troco).
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id}/bill"),
            json!({"payments":[{"kind":"method","method_id":x.credit,"amount_cents":50000}]}),
        )
        .await;
    r.status(400);

    // R$ 380 + gorjeta R$ 20 = 400: crédito 2x de R$ 300 e R$ 150 em dinheiro (troco 50).
    let b = s
        .post(
            &app,
            &format!("/api/orders/{id}/bill"),
            json!({"tips":[{"professional_id":x.ana,"amount_cents":2000}],
                   "payments":[{"kind":"method","method_id":x.credit,"amount_cents":30000,"installments":2},
                               {"kind":"method","method_id":x.cash,"amount_cents":15000}]}),
        )
        .await;
    let b = b.ok().clone();
    assert_eq!(b["status"], "billed");
    assert_eq!(b["total_cents"], 38000);
    assert_eq!(b["tip_cents"], 2000);
    assert_eq!(b["change_cents"], 5000);
    // Transações: 2 parcelas do crédito (taxa de 4,5% para 2x) + dinheiro já baixado.
    let tr = b["transactions"].as_array().unwrap();
    assert_eq!(tr.len(), 3);
    let credit_fee: i64 = tr
        .iter()
        .filter(|t| t["method_id"] == x.credit.as_str())
        .map(|t| t["fee_cents"].as_i64().unwrap())
        .sum();
    assert_eq!(credit_fee, 1350);
    let cash = tr
        .iter()
        .find(|t| t["method_id"] == x.cash.as_str())
        .unwrap();
    assert_eq!(cash["gross_cents"], 10000);
    assert_eq!(cash["status"], "settled");
    assert!(
        tr.iter()
            .filter(|t| t["method_id"] == x.credit.as_str())
            .all(|t| t["status"] == "open")
    );
    // Comissões: corte 40% do líquido; shampoo 10%; tintura 50% descontando custos; auxiliar 10%; gorjeta inteira.
    let cm = b["commissions"].as_array().unwrap();
    let get = |kind: &str, pro: &str| {
        cm.iter()
            .filter(|c| c["kind"] == kind && c["professional_id"] == pro)
            .map(|c| c["amount_cents"].as_i64().unwrap())
            .sum::<i64>()
    };
    // Desconto geral 1000 rateado sobre 10000 / 9000 / 20000 → 256 / 231 / 513.
    assert_eq!(get("service", &x.ana), 3898 + 8494);
    assert_eq!(get("product", &x.ana), 877);
    assert_eq!(get("assistant", &x.bia), 1949);
    assert_eq!(get("tip", &x.ana), 2000);
    // Estoque: 2 shampoos vendidos, 30 g de tinta consumidos.
    assert_eq!(stock_of(&pool, &s.tenant_id, &x.shampoo).await, -600_000);
    assert_eq!(stock_of(&pool, &s.tenant_id, &x.tinta).await, -30_000);

    // Faturada não muda; reabrir exige a ação especial.
    s.post(
        &app,
        &format!("/api/orders/{id}/items"),
        json!({"kind":"service","service_id":x.corte,"professional_id":x.ana}),
    )
    .await
    .status(409);
    let rec = app.member(&s, "reception", false).await;
    rec.post(
        &app,
        &format!("/api/orders/{id}/reopen"),
        json!({"reason":"erro"}),
    )
    .await
    .status(403);
    s.post(
        &app,
        &format!("/api/orders/{id}/reopen"),
        json!({"reason":" "}),
    )
    .await
    .status(400);
    let r = s
        .post(
            &app,
            &format!("/api/orders/{id}/reopen"),
            json!({"reason":"Forma de pagamento errada"}),
        )
        .await;
    let r = r.ok().clone();
    assert_eq!(r["status"], "open");
    assert!(
        r["transactions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["status"] == "cancelled")
    );
    // Comissões estornadas saem da comanda, mas ficam no histórico como `reversed`.
    assert!(r["commissions"].as_array().unwrap().is_empty());
    assert_eq!(r["tip_cents"], 0);
    let mut tx =
        mayas_db::TenantTx::begin(&pool, s.tenant_id.parse::<uuid::Uuid>().unwrap().into())
            .await
            .unwrap();
    let reversed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM commission_entries WHERE status = 'reversed'")
            .fetch_one(tx.conn())
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(reversed > 0);
    assert_eq!(stock_of(&pool, &s.tenant_id, &x.shampoo).await, 0);
    assert_eq!(stock_of(&pool, &s.tenant_id, &x.tinta).await, 0);

    // Fatura de novo deixando parte em débito para a cliente.
    let b = s
        .post(
            &app,
            &format!("/api/orders/{id}/bill"),
            json!({"payments":[{"kind":"method","method_id":x.pix,"amount_cents":30000}], "leave_debt": true}),
        )
        .await;
    let b = b.ok().clone();
    assert_eq!(b["debt_cents"], 8000);
    assert_eq!(b["wallet"]["debt_cents"], 8000);
    // Auditoria guarda a reabertura.
    let audit = s
        .get(
            &app,
            &format!("/api/audit?entity_type=order&entity_id={id}"),
        )
        .await;
    let acts: Vec<String> = audit
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        acts.contains(&"order.reopened".to_owned())
            && acts.iter().filter(|a| *a == "order.billed").count() == 2
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn numeracao_credito_cashback_e_cancelamento(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cm-b").await;
    let x = setup(&app, &s).await;
    let mut ids = Vec::new();
    for n in 1..=3 {
        let o = s
            .post(&app, "/api/orders", json!({"client_id": x.cliente}))
            .await;
        assert_eq!(o.status(201)["number"], n);
        ids.push(sid(o.ok()));
    }
    // Cancelar exige motivo; cancelada não fatura.
    s.post(
        &app,
        &format!("/api/orders/{}/cancel", ids[2]),
        json!({"reason":""}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &format!("/api/orders/{}/cancel", ids[2]),
        json!({"reason":"Aberta por engano"}),
    )
    .await
    .ok();
    s.post(
        &app,
        &format!("/api/orders/{}/bill", ids[2]),
        json!({"payments":[]}),
    )
    .await
    .status(409);
    // Sem itens não fatura.
    s.post(
        &app,
        &format!("/api/orders/{}/bill", ids[0]),
        json!({"payments":[]}),
    )
    .await
    .status(409);

    // Crédito e cashback do cliente.
    s.post(
        &app,
        &format!("/api/clients/{}/ledger", x.cliente),
        json!({"wallet":"credit","amount_cents":5000,"reason":"Sinal"}),
    )
    .await
    .status(201);
    s.post(
        &app,
        &format!("/api/clients/{}/ledger", x.cliente),
        json!({"wallet":"cashback","amount_cents":1000,"reason":"Promo"}),
    )
    .await
    .status(201);
    let id = &ids[0];
    s.post(
        &app,
        &format!("/api/orders/{id}/items"),
        json!({"kind":"service","service_id":x.corte,"professional_id":x.ana}),
    )
    .await
    .status(201);
    let r = s
        .post(&app, &format!("/api/orders/{id}/bill"), json!({"payments":[{"kind":"credit","amount_cents":6000},{"kind":"method","method_id":x.pix,"amount_cents":4000}]}))
        .await;
    assert!(
        r.status(400)["message"]
            .as_str()
            .unwrap()
            .contains("Crédito disponível")
    );
    let b = s
        .post(
            &app,
            &format!("/api/orders/{id}/bill"),
            json!({"payments":[{"kind":"credit","amount_cents":5000},{"kind":"cashback","amount_cents":1000},
                               {"kind":"method","method_id":x.pix,"amount_cents":4000,"payer_name":"Irmã da Mariana"}]}),
        )
        .await;
    let b = b.ok().clone();
    assert_eq!(b["wallet"]["credit_cents"], 0);
    assert_eq!(b["wallet"]["cashback_cents"], 0);
    assert_eq!(b["payments"].as_array().unwrap().len(), 3);
    // Sem cliente, crédito não vale.
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"service","service_id":x.corte,"professional_id":x.ana}]}),
        )
        .await;
    let oid = sid(o.status(201));
    s.post(
        &app,
        &format!("/api/orders/{oid}/bill"),
        json!({"payments":[{"kind":"credit","amount_cents":10000}]}),
    )
    .await
    .status(400);
    // Cortesia: não cobra nem comissiona.
    s.post(
        &app,
        &format!("/api/orders/{oid}/items"),
        json!({"kind":"service","service_id":x.corte,"professional_id":x.bia,"courtesy":true}),
    )
    .await
    .status(201);
    let b = s
        .post(
            &app,
            &format!("/api/orders/{oid}/bill"),
            json!({"payments":[{"kind":"method","method_id":x.cash,"amount_cents":10000}]}),
        )
        .await;
    let b = b.ok().clone();
    assert_eq!(b["courtesy_cents"], 10000);
    assert!(
        !b["commissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["professional_id"] == x.bia.as_str())
    );
    // Lista de comandas.
    let l = s.get(&app, "/api/orders?status=billed").await;
    assert_eq!(l.ok().as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn agendamento_vira_comanda_e_recibo(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cm-c").await;
    let x = setup(&app, &s).await;
    let week = json!({"days":[[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}]]});
    s.put(
        &app,
        &format!("/api/team/professionals/{}", x.ana),
        json!({"display_name":"Ana Paula","schedule":week}),
    )
    .await
    .ok();
    let a = s
        .post(
            &app,
            "/api/agenda/appointments",
            json!({"client_id":x.cliente,"items":[{"service_id":x.corte,"professional_id":x.ana,"date":"2030-01-07","start_min":600,"price_cents":9000}]}),
        )
        .await;
    let appt = a.status(201)["ids"][0].as_str().unwrap().to_owned();
    let o = s
        .post(
            &app,
            &format!("/api/orders/from-appointment/{appt}"),
            json!({}),
        )
        .await;
    let o = o.status(201).clone();
    assert_eq!(o["client_id"], x.cliente.as_str());
    assert_eq!(o["items"][0]["unit_price_cents"], 9000);
    assert_eq!(o["appointment_ids"][0], appt.as_str());
    assert_eq!(
        s.get(&app, &format!("/api/agenda/appointments/{appt}"))
            .await
            .ok()["status"],
        "waiting"
    );
    s.post(
        &app,
        &format!("/api/orders/from-appointment/{appt}"),
        json!({}),
    )
    .await
    .status(409);

    let id = sid(&o);
    let b = s
        .post(&app, &format!("/api/orders/{id}/bill"), json!({"payments":[{"kind":"method","method_id":x.pix,"amount_cents":9000}],"send_receipt":true}))
        .await;
    b.ok();
    assert_eq!(
        s.get(&app, &format!("/api/agenda/appointments/{appt}"))
            .await
            .ok()["status"],
        "billed"
    );
    // Recibo com link público.
    let r = s
        .post(&app, &format!("/api/orders/{id}/receipt"), json!({}))
        .await;
    let r = r.ok().clone();
    assert_eq!(r["queued"], true);
    let token = r["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    let p = app
        .call(
            axum::http::Method::GET,
            &format!("/api/public/receipt/{token}"),
            None,
            None,
        )
        .await;
    let p = p.ok().clone();
    assert_eq!(p["number"], 1);
    assert_eq!(p["client_first_name"], "Mariana");
    assert_eq!(p["payments"][0][1], 9000);
    app.call(
        axum::http::Method::GET,
        "/api/public/receipt/xyz",
        None,
        None,
    )
    .await
    .status(404);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_lanca_so_os_proprios_itens(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cm-d").await;
    let x = setup(&app, &s).await;
    let pro = app.member(&s, "professional", true).await;
    let own = pro.professional_id.clone().unwrap();

    let o = pro
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"service","service_id":x.corte,"professional_id":own}]}),
        )
        .await;
    let id = sid(o.status(201));
    pro.post(
        &app,
        &format!("/api/orders/{id}/items"),
        json!({"kind":"service","service_id":x.corte,"professional_id":x.ana}),
    )
    .await
    .status(403);
    // Outra comanda, sem itens dela: não vê.
    let other = s
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"service","service_id":x.corte,"professional_id":x.ana}]}),
        )
        .await;
    let other = sid(other.status(201));
    pro.get(&app, &format!("/api/orders/{other}"))
        .await
        .status(404);
    assert_eq!(
        pro.get(&app, "/api/orders?status=open")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Faturar é da recepção (caixa).
    pro.post(
        &app,
        &format!("/api/orders/{id}/bill"),
        json!({"payments":[{"kind":"method","method_id":x.pix,"amount_cents":10000}]}),
    )
    .await
    .status(403);
    pro.post(
        &app,
        &format!("/api/orders/{id}/cancel"),
        json!({"reason":"x"}),
    )
    .await
    .status(403);
    // Produto de uso interno não entra na comanda.
    let r = s
        .post(
            &app,
            &format!("/api/orders/{other}/items"),
            json!({"kind":"product","product_id":x.tinta}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "product_id");
    let _ = x.tintura;
}
