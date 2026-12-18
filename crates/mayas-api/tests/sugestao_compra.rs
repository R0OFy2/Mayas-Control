//! Sugestão de compra (ES-07) e consumo fora do padrão (ES-08).

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn row<'a>(v: &'a Value, key: &str, val: &str) -> Option<&'a Value> {
    v["rows"].as_array().unwrap().iter().find(|r| r[key] == val)
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn sugestao_e_consumo(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("sc-a").await;
    let mut pros = Vec::new();
    for n in ["Ana", "Bia", "Carla"] {
        pros.push(sid(s
            .post(&app, "/api/team/professionals", json!({"display_name": n}))
            .await
            .status(201)));
    }
    let tinta = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Tinta 7.1","measure":"g","content_milli":60000,"cost_cents":3000,"sellable":false,"for_use":true}))
        .await
        .status(201));
    let shampoo = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Shampoo 300 ml","measure":"ml","content_milli":300000,"cost_cents":2000,"sale_price_cents":5000,"min_stock_milli":600000}))
        .await
        .status(201));
    // Produto parado e sem mínimo não aparece.
    s.post(
        &app,
        "/api/catalog/products",
        json!({"name":"Pente","measure":"un","content_milli":1000,"cost_cents":500}),
    )
    .await
    .status(201);
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Coloração","duration_min":60,"price_cents":15000,
            "products":[{"product_id": tinta, "qty_milli": 30000}]}),
        )
        .await
        .status(201));
    let cash = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap();
    s.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":tinta,"mode":"in","qty_milli":850_000,"notes":"Saldo inicial"}),
    )
    .await
    .status(201);

    // Nada consumido ainda: a tinta não aparece, o shampoo zerado sim (abaixo do mínimo).
    let v = s.get(&app, "/api/stock/restock").await.ok().clone();
    assert!(row(&v, "product_id", &tinta).is_none());
    let sh = row(&v, "product_id", &shampoo).unwrap();
    assert_eq!(sh["status"], "critical");
    assert_eq!(sh["packages_milli"], 4000); // mínimo 600 ml ×2 = 4 frascos
    assert_eq!(sh["reason"], "Acabou.");

    // Rascunho de compra do shampoo com fornecedor: conta como já pedido.
    let sup = sid(s
        .post(
            &app,
            "/api/stock/suppliers",
            json!({"name":"Distribuidora Bela","document":"11.222.333/0001-81"}),
        )
        .await
        .status(201));
    s.post(&app, "/api/stock/purchases", json!({"supplier_id":sup,"items":[{"product_id":shampoo,"qty_milli":1000,"unit_cost_cents":2000}]}))
        .await
        .status(201);

    // 6 colorações para cada uma (30 g pela receita).
    for p in &pros {
        for _ in 0..6 {
            let o = s
                .post(&app, "/api/orders", json!({"items":[{"kind":"service","service_id":svc,"professional_id":p,"unit_price_cents":15000}]}))
                .await
                .status(201)
                .clone();
            s.post(
                &app,
                &format!("/api/orders/{}/bill", sid(&o)),
                json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":15000}]}),
            )
            .await
            .ok();
        }
    }
    // Ana pede mais 180 g de tinta por fora (dobra o gasto por serviço).
    let r = sid(s
        .post(
            &app,
            "/api/stock/requests",
            json!({"product_id":tinta,"qty_milli":180_000,"professional_id":pros[0]}),
        )
        .await
        .status(201));
    s.post(
        &app,
        &format!("/api/stock/requests/{r}/status"),
        json!({"status":"done"}),
    )
    .await
    .ok();

    // Saldo 850 − 720 = 130 g; 720 g em 60 dias = 12 g/dia → acaba em 10 dias.
    let v = s.get(&app, "/api/stock/restock").await.ok().clone();
    let t = row(&v, "product_id", &tinta).unwrap();
    assert_eq!(t["balance_milli"], 130_000);
    assert_eq!(t["daily_milli"], 12_000);
    assert_eq!(t["days_left"], 10);
    assert_eq!(t["status"], "soon");
    // Alvo 37 dias × 12 g = 444 g; faltam 314 g → 6 potes de 60 g.
    assert_eq!(t["packages_milli"], 6000);
    assert_eq!(t["total_cents"], 18_000);
    assert!(t["supplier_id"].is_null());
    let sh = row(&v, "product_id", &shampoo).unwrap();
    assert_eq!(sh["incoming_milli"], 300_000);
    assert_eq!(sh["packages_milli"], 3000);
    assert_eq!(sh["supplier_name"], "Distribuidora Bela");
    assert_eq!(v["rows"][0]["product_id"], shampoo.as_str()); // crítico primeiro
    assert_eq!(v["can_order"], true);

    // Vira compras em rascunho, uma por fornecedor.
    s.post(&app, "/api/stock/restock/order", json!({"items":[]}))
        .await
        .status(400);
    s.post(
        &app,
        "/api/stock/restock/order",
        json!({"items":[{"product_id":tinta,"packages_milli":1500}]}),
    )
    .await
    .status(400);
    let c = s
        .post(
            &app,
            "/api/stock/restock/order",
            json!({"items":[
                {"product_id":tinta,"packages_milli":6000},
                {"product_id":shampoo,"packages_milli":3000}
            ]}),
        )
        .await
        .status(201)
        .clone();
    let c = c.as_array().unwrap();
    assert_eq!(c.len(), 2);
    let bela = c
        .iter()
        .find(|x| x["supplier_name"] == "Distribuidora Bela")
        .unwrap();
    assert_eq!(bela["total_cents"], 6000);
    let other = c.iter().find(|x| x["supplier_name"].is_null()).unwrap();
    assert_eq!(other["total_cents"], 18_000);
    let p = s
        .get(&app, &format!("/api/stock/purchases/{}", sid(other)))
        .await
        .ok()
        .clone();
    assert_eq!(p["status"], "draft");
    assert_eq!(p["notes"], "Criada pela sugestão de compra.");
    // Agora tudo está pedido: nada a sugerir.
    let v = s.get(&app, "/api/stock/restock").await.ok().clone();
    assert_eq!(row(&v, "product_id", &tinta).unwrap()["packages_milli"], 0);
    assert_eq!(
        row(&v, "product_id", &shampoo).unwrap()["packages_milli"],
        0
    );
    assert_eq!(v["total_cents"], 0);

    // Consumo: Ana gasta 60 g por serviço contra 30 g das colegas.
    let v = s.get(&app, "/api/stock/consumption").await.ok().clone();
    assert_eq!(v["flagged"], 1);
    let ana = row(&v, "professional_id", &pros[0]).unwrap();
    assert_eq!(ana["flagged"], true);
    assert_eq!(ana["services"], 6);
    assert_eq!(ana["rate_milli"], 60_000);
    assert_eq!(ana["team_rate_milli"], 30_000);
    assert_eq!(ana["over_bp"], 10_000);
    assert_eq!(ana["excess_milli"], 180_000);
    assert_eq!(ana["excess_cost_cents"], 9000); // 3 potes
    assert_eq!(v["rows"][0]["professional_id"], pros[0].as_str());
    let bia = row(&v, "professional_id", &pros[1]).unwrap();
    assert_eq!(bia["flagged"], false);

    // Tolerância e mínimo de serviços mudam o resultado; regras validadas e auditadas.
    s.put(&app, "/api/stock/restock/settings", json!({"lookback_days":60,"lead_days":7,"cover_days":2,"tolerance_bp":3000,"min_services":5}))
        .await
        .status(400);
    s.put(&app, "/api/stock/restock/settings", json!({"lookback_days":60,"lead_days":7,"cover_days":30,"tolerance_bp":3000,"min_services":7}))
        .await
        .ok();
    let v = s.get(&app, "/api/stock/consumption").await.ok().clone();
    assert_eq!(v["flagged"], 0);
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE action IN ('stock.restock_settings','stock.restock_ordered')")
        .fetch_one(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(n, 2);
    s.put(&app, "/api/stock/restock/settings", json!({"lookback_days":60,"lead_days":7,"cover_days":30,"tolerance_bp":3000,"min_services":5}))
        .await
        .ok();

    // Avisos: a rotina avisa uma vez o consumo fora do padrão.
    assert!(mayas_api::jobs::stock_alerts_all(&pool).await.unwrap() >= 1);
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    let hits = n
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| {
            x["title"]
                .as_str()
                .unwrap_or("")
                .contains("Ana gastou 100% a mais de Tinta")
        })
        .count();
    assert_eq!(hits, 1);
    mayas_api::jobs::stock_alerts_all(&pool).await.unwrap();
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert_eq!(
        n.as_array()
            .unwrap()
            .iter()
            .filter(|x| x["title"].as_str().unwrap_or("").contains("Ana gastou"))
            .count(),
        1
    );

    // Profissional vê a sugestão, mas não compara colegas nem compra.
    let pro = app.member(&s, "professional", true).await;
    let v = pro.get(&app, "/api/stock/restock").await.ok().clone();
    assert_eq!(v["can_configure"], false);
    pro.get(&app, "/api/stock/consumption").await.status(403);
    pro.put(&app, "/api/stock/restock/settings", json!({"lookback_days":60,"lead_days":7,"cover_days":30,"tolerance_bp":3000,"min_services":5}))
        .await
        .status(403);
}
