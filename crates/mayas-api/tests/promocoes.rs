//! Promoções e cupons (MK-08, CM-02): promoção automática no item, cupom na
//! comanda com limites, regra de comissão e permissões.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn today_bit(app: &TestApp, s: &Session) -> i64 {
    let t = s.get(app, "/api/finance/summary").await.ok()["today"]
        .as_str()
        .unwrap()
        .to_owned();
    let d = time::Date::parse(&t, &time::format_description::well_known::Iso8601::DATE).unwrap();
    1 << d.weekday().number_days_from_monday()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn promocao_cupom_e_comissao(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("pr-a").await;
    let ana = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","phone":"(11) 91234-5678"}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,"commission_bp":4000}),
        )
        .await
        .status(201));
    let escova = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Escova","duration_min":45,"price_cents":5000,"commission_bp":4000}),
        )
        .await
        .status(201));
    let shampoo = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Shampoo","measure":"un","content_milli":1000,"cost_cents":2000,"sale_price_cents":5000,"commission_bp":1000}))
        .await
        .status(201));
    let cliente = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Bia Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));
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
    let bit = today_bit(&app, &s).await;

    // Validações.
    let r = s
        .post(
            &app,
            "/api/promotions",
            json!({"name":"X","discount_kind":"percent","discount_bp":1000}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "targets");
    let r = s
        .post(&app, "/api/promotions", json!({"name":"X","discount_kind":"percent","discount_bp":1000,"applies_all":true,"weekdays":0}))
        .await;
    assert_eq!(r.status(400)["field"], "weekdays");
    let r = s
        .post(&app, "/api/promotions", json!({"name":"X","code":"a-b","discount_kind":"percent","discount_bp":1000,"applies_all":true}))
        .await;
    assert_eq!(r.status(400)["field"], "code");

    // Promoção automática: escova com 20% (comissão sobre o valor com desconto).
    s.post(
        &app,
        "/api/promotions",
        json!({"name":"Escova 20%","discount_kind":"percent","discount_bp":2000,
        "targets":[{"service_id":escova}]}),
    )
    .await
    .status(201);
    // Outra que não vale hoje não entra.
    s.post(
        &app,
        "/api/promotions",
        json!({"name":"Fora do dia","discount_kind":"percent","discount_bp":9000,
        "applies_all":true,"weekdays": 127 & !bit}),
    )
    .await
    .status(201);
    let o = s
        .post(&app, "/api/orders", json!({"client_id":cliente,"items":[{"kind":"service","service_id":escova,"professional_id":ana}]}))
        .await
        .status(201)
        .clone();
    let it = &o["items"][0];
    assert_eq!(it["discount_cents"], 1000);
    assert_eq!(it["promotion_name"], "Escova 20%");
    let oid = sid(&o);
    let iid = sid(it);
    // Quantidade 2: a promoção acompanha.
    let d = s
        .put(
            &app,
            &format!("/api/orders/{oid}/items/{iid}"),
            json!({"kind":"service","professional_id":ana,"qty_milli":2000,"discount_cents":1000}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["items"][0]["discount_cents"], 2000);
    assert!(d["items"][0]["promotion_id"].is_string());
    // Desconto mexido à mão tira a promoção.
    let d = s
        .put(
            &app,
            &format!("/api/orders/{oid}/items/{iid}"),
            json!({"kind":"service","professional_id":ana,"qty_milli":2000,"discount_cents":500}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["items"][0]["discount_cents"], 500);
    assert!(d["items"][0]["promotion_id"].is_null());
    s.post(
        &app,
        &format!("/api/orders/{oid}/cancel"),
        json!({"reason":"teste"}),
    )
    .await
    .ok();

    // Cupom de boas-vindas: 10% em tudo, 1 por cliente, comissão cheia.
    s.post(
        &app,
        "/api/promotions",
        json!({"name":"Boas-vindas","code":"bem vinda","discount_kind":"percent","discount_bp":1000,
        "applies_all":true,"max_per_client":1,"commission_full_price":true}),
    )
    .await
    .status(201);
    let r = s
        .post(&app, "/api/promotions", json!({"name":"Dup","code":"BEMVINDA","discount_kind":"fixed","discount_cents":100,"applies_all":true}))
        .await;
    assert_eq!(r.status(400)["field"], "code");

    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"service","service_id":corte,"professional_id":ana},
            {"kind":"product","product_id":shampoo,"professional_id":ana}]}),
        )
        .await
        .status(201)
        .clone();
    let oid = sid(&o);
    s.post(
        &app,
        &format!("/api/orders/{oid}/coupon"),
        json!({"code":"NAOEXISTE"}),
    )
    .await
    .status(400);
    let r = s
        .post(
            &app,
            &format!("/api/orders/{oid}/coupon"),
            json!({"code":"bemvinda"}),
        )
        .await;
    assert!(r.status(400).to_string().contains("cliente"));
    s.put(
        &app,
        &format!("/api/orders/{oid}"),
        json!({"client_id":cliente,"version":o["version"]}),
    )
    .await
    .ok();
    let d = s
        .post(
            &app,
            &format!("/api/orders/{oid}/coupon"),
            json!({"code":"bemvinda"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["coupon_code"], "BEMVINDA");
    assert_eq!(d["coupon_cents"], 1500);
    assert_eq!(d["totals"]["total_cents"], 13500);
    let b = s
        .post(
            &app,
            &format!("/api/orders/{oid}/bill"),
            json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":13500}]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b["coupon_cents"], 1500);
    let c = b["commissions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "service")
        .unwrap()
        .clone();
    // Comissão cheia: base 100, não 90.
    assert_eq!(c["base_cents"], 10000);
    assert_eq!(c["amount_cents"], 4000);

    // Segunda vez do mesmo cliente: recusado.
    let o2 = s
        .post(&app, "/api/orders", json!({"client_id":cliente,"items":[{"kind":"service","service_id":corte,"professional_id":ana}]}))
        .await
        .status(201)
        .clone();
    let r = s
        .post(
            &app,
            &format!("/api/orders/{}/coupon", sid(&o2)),
            json!({"code":"BEMVINDA"}),
        )
        .await;
    assert!(r.status(400).to_string().contains("máximo"));

    // Cupom de R$ 10 só no corte; comissão sobre o valor com desconto.
    s.post(
        &app,
        "/api/promotions",
        json!({"name":"Dez no corte","code":"DEZ","discount_kind":"fixed","discount_cents":1000,
        "targets":[{"service_id":corte}]}),
    )
    .await
    .status(201);
    let o3 = s
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"service","service_id":corte,"professional_id":ana},
            {"kind":"product","product_id":shampoo}]}),
        )
        .await
        .status(201)
        .clone();
    let oid3 = sid(&o3);
    let d = s
        .post(
            &app,
            &format!("/api/orders/{oid3}/coupon"),
            json!({"code":"dez"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(d["coupon_cents"], 1000);
    assert_eq!(d["totals"]["lines"][0]["general_discount_cents"], 1000);
    assert_eq!(d["totals"]["lines"][1]["general_discount_cents"], 0);
    let b = s
        .post(
            &app,
            &format!("/api/orders/{oid3}/bill"),
            json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":14000}]}),
        )
        .await
        .ok()
        .clone();
    let c = b["commissions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "service")
        .unwrap()
        .clone();
    assert_eq!(c["base_cents"], 9000);
    // Tirar o cupom de uma comanda aberta.
    let d = s
        .delete(&app, &format!("/api/orders/{}/coupon", sid(&o2)))
        .await
        .ok()
        .clone();
    assert!(d["coupon_id"].is_null());

    // Usos e desconto concedido.
    let l = s.get(&app, "/api/promotions").await.ok().clone();
    let bv = l
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["code"] == "BEMVINDA")
        .unwrap();
    assert_eq!(bv["uses"], 1);
    assert_eq!(bv["discount_given_cents"], 1500);

    // Permissões: recepção vê, mas não cria; profissional lista para a comanda.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/promotions").await.ok();
    rec.post(
        &app,
        "/api/promotions",
        json!({"name":"Y","discount_kind":"percent","discount_bp":1000,"applies_all":true}),
    )
    .await
    .status(403);
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/promotions").await.ok();
}
