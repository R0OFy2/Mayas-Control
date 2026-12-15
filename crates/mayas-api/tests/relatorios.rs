//! Painel e relatórios (RL-01 a RL-04): comparação com o período anterior,
//! financeiro, agendamentos (origem, excluídos, ocupação) e clientes;
//! escopo "somente os seus" e exportação auditada.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":540,"end":720},{"start":780,"end":1140}]);
    json!({"days":[day, day, day, day, day, day, day]})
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

async fn bill(
    app: &TestApp,
    s: &Session,
    client: &str,
    items: Value,
    pay: Value,
    debt: bool,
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
    let id = sid(&o);
    s.post(
        app,
        &format!("/api/orders/{id}/bill"),
        json!({"payments": pay, "leave_debt": debt}),
    )
    .await
    .ok();
    id
}

const P: &str = "from=2030-01-01&to=2030-01-10";

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn painel_e_relatorios(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rl-a").await;
    // Ana fica ligada a uma usuária com perfil "só os seus" nos relatórios.
    let prof = s
        .post(
            &app,
            "/api/settings/profiles",
            json!({"name":"Profissional com painel","base_role":"professional",
                   "matrix":{"agenda":["access"],"reports":["access"]}}),
        )
        .await
        .status(201)
        .clone();
    let ana_user = s
        .post(
            &app,
            "/api/team/users",
            json!({"email":"ana@rl.com","full_name":"Ana Paula","role":"professional",
                   "password":PASSWORD,"access_profile_id": sid(&prof)}),
        )
        .await
        .status(201)
        .clone();
    let ana = s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":week(),"user_id":sid(&ana_user)}),
        )
        .await
        .status(201)
        .clone();
    let ana = sid(&ana);
    let bia = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Bia","schedule":week()}),
        )
        .await
        .status(201));
    let svc = |name: &'static str, price: i64| {
        let s = &s;
        let app = &app;
        async move {
            sid(s
                .post(
                    app,
                    "/api/catalog/services",
                    json!({"name":name,"duration_min":60,"price_cents":price,"commission_bp":4000}),
                )
                .await
                .status(201))
        }
    };
    let corte = svc("Corte", 10000).await;
    let escova = svc("Escova", 5000).await;
    let shampoo = sid(
        s.post(&app, "/api/catalog/products", json!({"name":"Shampoo","measure":"ml","content_milli":300000,"cost_cents":2000,"sale_price_cents":5000}))
            .await
            .status(201),
    );
    let client = |name: &'static str, phone: &'static str| {
        let s = &s;
        let app = &app;
        async move {
            sid(s
                .post(app, "/api/clients", json!({"full_name":name,"phone":phone}))
                .await
                .status(201))
        }
    };
    let mari = client("Mariana", "(11) 98765-4321").await;
    let lu = client("Luana", "(11) 97777-1111").await;
    let ze = client("José", "(11) 96666-2222").await;
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let method = |k: &str| {
        methods
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["kind"] == k)
            .map(sid)
            .unwrap()
    };
    let (cash, pix) = (method("cash"), method("pix"));

    // Período atual: Mari R$ 150 (corte + shampoo com a Ana), Lu R$ 50 (escova com a Bia, R$ 20 fiado).
    let o1 = bill(&app, &s, &mari,
        json!([{"kind":"service","service_id":corte,"professional_id":ana},{"kind":"product","product_id":shampoo,"professional_id":ana}]),
        json!([{"kind":"method","method_id":cash,"amount_cents":15000}]), false).await;
    let o2 = bill(
        &app,
        &s,
        &lu,
        json!([{"kind":"service","service_id":escova,"professional_id":bia}]),
        json!([{"kind":"method","method_id":pix,"amount_cents":3000}]),
        true,
    )
    .await;
    // Período anterior: Mari R$ 100. Zé veio só no começo do ano (inativo).
    let o3 = bill(
        &app,
        &s,
        &mari,
        json!([{"kind":"service","service_id":corte,"professional_id":ana}]),
        json!([{"kind":"method","method_id":cash,"amount_cents":10000}]),
        false,
    )
    .await;
    let o4 = bill(
        &app,
        &s,
        &ze,
        json!([{"kind":"service","service_id":corte,"professional_id":bia}]),
        json!([{"kind":"method","method_id":cash,"amount_cents":10000}]),
        false,
    )
    .await;
    // Uma comanda aberta no período.
    s.post(&app, "/api/orders", json!({"client_id": lu}))
        .await
        .status(201);
    sql(
        &pool,
        &s,
        &format!(
            "UPDATE orders SET billed_at = '2030-01-05 15:00-03' WHERE id IN ('{o1}', '{o2}');
         UPDATE orders SET billed_at = '2029-12-26 15:00-03' WHERE id = '{o3}';
         UPDATE orders SET billed_at = '2026-01-10 15:00-03' WHERE id = '{o4}';
         UPDATE orders SET created_at = '2030-01-06 10:00-03' WHERE status = 'open';
         UPDATE clients SET birthday = '1990-03-15' WHERE id = '{mari}';"
        ),
    )
    .await;

    // ---- Painel (RL-01) ----
    let d = s
        .get(&app, &format!("/api/reports/dashboard?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["previous"]["from"], "2029-12-22");
    assert_eq!(d["previous"]["to"], "2029-12-31");
    assert_eq!(d["sales"]["value"], 20000);
    assert_eq!(d["sales"]["previous"], 10000);
    assert_eq!(d["sales"]["delta_bp"], 10000);
    assert_eq!(d["orders"]["value"], 2);
    assert_eq!(d["clients"]["value"], 2);
    assert_eq!(d["ticket"]["value"], 10000);
    assert_eq!(d["ticket"]["previous"], 10000);
    assert_eq!(d["ticket"]["delta_bp"], 0);
    assert_eq!(d["services_cents"], 15000);
    assert_eq!(d["products_cents"], 5000);
    assert_eq!(d["order_counts"]["open"], 1);
    assert_eq!(d["order_counts"]["billed"], 2);
    assert_eq!(d["daily"].as_array().unwrap().len(), 10);
    assert_eq!(d["daily"][4]["cents"], 20000);
    assert_eq!(d["top_services"][0]["name"], "Corte");
    assert_eq!(d["top_products"][0]["name"], "Shampoo");
    assert_eq!(d["top_professionals"][0]["name"], "Ana");
    assert_eq!(d["top_professionals"][0]["cents"], 15000);
    assert_eq!(d["own_only"], false);
    // Período inválido.
    s.get(&app, "/api/reports/dashboard?from=2030-01-10&to=2030-01-01")
        .await
        .status(400);
    s.get(&app, "/api/reports/dashboard?from=2028-01-01&to=2030-01-01")
        .await
        .status(400);

    // ---- Agendamentos (RL-03) ----
    let mk = |client: &str, service: &str, pro: &str, start: i32| json!({"client_id": client, "items":[{"service_id":service,"professional_id":pro,"date":"2030-01-07","start_min":start}]});
    let a1 = s
        .post(
            &app,
            "/api/agenda/appointments",
            mk(&mari, &corte, &ana, 600),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        "/api/agenda/appointments",
        mk(&lu, &escova, &bia, 600),
    )
    .await
    .status(201);
    let a3 = s
        .post(&app, "/api/agenda/appointments", mk(&lu, &corte, &bia, 900))
        .await
        .status(201)
        .clone();
    let a1 = a1["ids"][0].as_str().unwrap().to_owned();
    let a3 = a3["ids"][0].as_str().unwrap().to_owned();
    sql(
        &pool,
        &s,
        &format!("UPDATE appointments SET origin = 'online', created_by = NULL WHERE id = '{a1}'"),
    )
    .await;
    s.delete(&app, &format!("/api/agenda/appointments/{a3}"))
        .await;
    let r = s
        .get(&app, &format!("/api/reports/appointments?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(r["rows"].as_array().unwrap().len(), 2);
    let online = r["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["origin"] == "online")
        .unwrap();
    assert!(online["created_by"].is_null());
    assert_eq!(online["services"], "Corte");
    assert_eq!(online["start_min"], 600);
    assert!(
        r["by_origin"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["key"] == "online" && x["count"] == 1)
    );
    // Ana: 1 h agendada em 10 dias de 9 h de expediente (5.400 min).
    let occ_ana = r["occupancy"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["professional_id"] == json!(ana))
        .unwrap();
    assert_eq!(occ_ana["available_min"], 5400);
    assert_eq!(occ_ana["busy_min"], 60);
    assert_eq!(occ_ana["occupancy_bp"], 111);
    assert_eq!(occ_ana["appointments"], 1);
    assert_eq!(r["creators"][0]["name"], s.me["user"]["full_name"]);
    let ex = s
        .get(&app, &format!("/api/reports/appointments?{P}&deleted=true"))
        .await
        .ok()
        .clone();
    assert_eq!(ex["rows"].as_array().unwrap().len(), 1);
    assert!(ex["rows"][0]["deleted_at"].is_string());
    let f = s
        .get(
            &app,
            &format!("/api/reports/appointments?{P}&origin=online"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(f["rows"].as_array().unwrap().len(), 1);
    s.get(&app, &format!("/api/reports/appointments?{P}&status=xyz"))
        .await
        .status(400);

    // ---- Financeiro (RL-02) ----
    let fr = s.get(&app, "/api/reports/finance").await.ok().clone();
    let receipts = fr["receipts"].as_array().unwrap();
    assert!(receipts.iter().any(|x| x["gross_cents"] == 35000), "{fr}");
    assert!(fr["in_cents"].as_i64().unwrap() >= 35000);
    assert!(!fr["daily"].as_array().unwrap().is_empty());

    // ---- Clientes (RL-04) ----
    let b = s
        .get(&app, "/api/reports/clients?kind=birthdays&month=3")
        .await
        .ok()
        .clone();
    assert_eq!(b["rows"].as_array().unwrap().len(), 1);
    assert_eq!(b["rows"][0]["full_name"], "Mariana");
    assert_eq!(b["rows"][0]["visits"], 2);
    let i = s
        .get(&app, "/api/reports/clients?kind=inactive&days=90")
        .await
        .ok()
        .clone();
    assert_eq!(i["rows"].as_array().unwrap().len(), 1);
    assert_eq!(i["rows"][0]["full_name"], "José");
    let dv = s
        .get(&app, "/api/reports/clients?kind=debtors")
        .await
        .ok()
        .clone();
    assert_eq!(dv["rows"][0]["full_name"], "Luana");
    assert_eq!(dv["rows"][0]["debt_cents"], 2000);
    assert_eq!(dv["total_cents"], 2000);
    let rk = s
        .get(&app, &format!("/api/reports/clients?kind=ranking&{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(rk["rows"][0]["full_name"], "Mariana");
    assert_eq!(rk["rows"][0]["spent_cents"], 15000);
    let rt = s
        .get(&app, &format!("/api/reports/clients?kind=returning&{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(rt["returning"]["served"], 2);
    assert_eq!(rt["returning"]["new_clients"], 1);
    assert_eq!(rt["returning"]["returning"], 1);
    assert_eq!(rt["returning"]["previous_new"], 1);
    assert_eq!(rt["returning"]["previous_came_back"], 1);
    assert_eq!(rt["returning"]["return_bp"], 10000);
    s.get(&app, "/api/reports/clients?kind=xyz")
        .await
        .status(400);
    s.get(&app, "/api/reports/clients?kind=birthdays&month=13")
        .await
        .status(400);

    // ---- Permissões ----
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, &format!("/api/reports/dashboard?{P}"))
        .await
        .status(403);
    rec.post(
        &app,
        "/api/reports/export",
        json!({"report":"painel","rows":1}),
    )
    .await
    .status(403);
    // "Somente os seus": painel só com as vendas da Ana; relatórios do salão não.
    let ana_s = app.session("ana@rl.com").await;
    let d = ana_s
        .get(&app, &format!("/api/reports/dashboard?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["own_only"], true);
    assert_eq!(d["sales"]["value"], 15000);
    assert_eq!(d["orders"]["value"], 1);
    assert!(d["top_professionals"].as_array().unwrap().is_empty());
    let r = ana_s
        .get(&app, &format!("/api/reports/appointments?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(r["rows"].as_array().unwrap().len(), 1);
    assert_eq!(r["occupancy"].as_array().unwrap().len(), 1);
    ana_s.get(&app, "/api/reports/finance").await.status(403);
    ana_s
        .get(&app, "/api/reports/clients?kind=debtors")
        .await
        .status(403);
    ana_s
        .post(
            &app,
            "/api/reports/export",
            json!({"report":"painel","rows":1}),
        )
        .await
        .status(403);
    // Contador vê e exporta; a exportação fica na auditoria.
    let acc = app.member(&s, "accountant", false).await;
    acc.get(&app, "/api/reports/finance").await.ok();
    acc.post(
        &app,
        "/api/reports/export",
        json!({"report":"financeiro","rows":7,"filters":{"from":"2030-01-01"}}),
    )
    .await
    .status(204);
    let audit = s
        .get(&app, "/api/audit?entity_type=report")
        .await
        .ok()
        .clone();
    assert!(audit.to_string().contains("report.exported"), "{audit}");
    assert!(audit.to_string().contains("financeiro"), "{audit}");
}
