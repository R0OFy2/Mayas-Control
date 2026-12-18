//! Relatórios V1.5: profissionais (RL-05), vendas/estoque/mensagens (RL-06),
//! favoritos e envio agendado por e-mail (RL-07).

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

async fn count(pool: &PgPool, s: &Session, q: &str) -> i64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(q.to_owned()))
        .fetch_one(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    n
}

async fn bill(
    app: &TestApp,
    s: &Session,
    client: &str,
    items: Value,
    method: &str,
    cents: i64,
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
        json!({"payments": [{"kind":"method","method_id":method,"amount_cents":cents}]}),
    )
    .await
    .ok();
    id
}

const P: &str = "from=2030-01-01&to=2030-01-10";

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn profissionais_vendas_estoque_mensagens(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rl15-a").await;
    let prof = s
        .post(
            &app,
            "/api/settings/profiles",
            json!({"name":"Só os seus","base_role":"professional",
                   "matrix":{"agenda":["access"],"reports":["access"]}}),
        )
        .await
        .status(201)
        .clone();
    let ana_user = s
        .post(
            &app,
            "/api/team/users",
            json!({"email":"ana@rl15.com","full_name":"Ana Paula","role":"professional",
                   "password":PASSWORD,"access_profile_id": sid(&prof)}),
        )
        .await
        .status(201)
        .clone();
    let ana = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":week(),"user_id":sid(&ana_user)}),
        )
        .await
        .status(201));
    let bia = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Bia","schedule":week()}),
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
    let shampoo = sid(s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","measure":"ml","content_milli":300000,"cost_cents":2000,
                   "sale_price_cents":5000,"min_stock_milli":600000}),
        )
        .await
        .status(201));
    let mari = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Mariana","phone":"(11) 98765-4321"}),
        )
        .await
        .status(201));
    let lu = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Luana","phone":"(11) 97777-1111"}),
        )
        .await
        .status(201));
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

    // Antes do período: Mari com a Ana. No período: Mari volta à Ana (corte +
    // shampoo, R$ 150 em dinheiro) e Lu vem com a Bia (corte, R$ 100 no Pix).
    let o0 = bill(
        &app,
        &s,
        &mari,
        json!([{"kind":"service","service_id":corte,"professional_id":ana}]),
        &cash,
        10000,
    )
    .await;
    let o1 = bill(
        &app,
        &s,
        &mari,
        json!([{"kind":"service","service_id":corte,"professional_id":ana},
               {"kind":"product","product_id":shampoo,"professional_id":ana}]),
        &cash,
        15000,
    )
    .await;
    let o2 = bill(
        &app,
        &s,
        &lu,
        json!([{"kind":"service","service_id":corte,"professional_id":bia}]),
        &pix,
        10000,
    )
    .await;
    sql(
        &pool,
        &s,
        &format!(
            "UPDATE orders SET billed_at = '2029-12-20 10:00-03' WHERE id = '{o0}';
             UPDATE orders SET billed_at = '2030-01-05 15:30-03' WHERE id = '{o1}';
             UPDATE commission_entries SET competence_on = '2030-01-05' WHERE order_id = '{o1}';
             UPDATE orders SET billed_at = '2030-01-07 10:15-03' WHERE id = '{o2}';
             UPDATE clients SET created_at = '2029-12-01' WHERE id = '{mari}';
             UPDATE clients SET created_at = '2030-01-07' WHERE id = '{lu}';"
        ),
    )
    .await;

    // ---- Profissionais (RL-05) ----
    let r = s
        .get(&app, &format!("/api/reports/professionals?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(r["own_only"], false);
    let rows = r["rows"].as_array().unwrap();
    let row = |name: &str| {
        rows.iter()
            .find(|x| x["display_name"] == name)
            .unwrap()
            .clone()
    };
    let a = row("Ana");
    assert_eq!(a["services"], 1);
    assert_eq!(a["services_cents"], 10000);
    assert_eq!(a["products_cents"], 5000);
    assert_eq!(a["orders"], 1);
    assert_eq!(a["clients"], 1);
    assert_eq!(a["returning_clients"], 1);
    assert_eq!(a["loyalty_bp"], 10000);
    assert_eq!(a["ticket_cents"], 15000);
    assert!(a["commission_cents"].as_i64().unwrap() >= 4000);
    let b = row("Bia");
    assert_eq!(b["services_cents"], 10000);
    assert_eq!(b["returning_clients"], 0);
    assert_eq!(b["new_clients"], 1);
    assert_eq!(b["loyalty_bp"], 0);
    // Expediente de 9 h por dia em 10 dias, sem agendamentos.
    assert_eq!(b["available_min"], 5400);
    assert_eq!(b["occupancy_bp"], 0);

    // Escopo "só os seus": só a própria linha; o resto do salão é proibido.
    let ana_s = app.session("ana@rl15.com").await;
    let r = ana_s
        .get(&app, &format!("/api/reports/professionals?{P}"))
        .await
        .ok()
        .clone();
    assert_eq!(r["own_only"], true);
    assert_eq!(r["rows"].as_array().unwrap().len(), 1);
    assert_eq!(r["rows"][0]["display_name"], "Ana");
    for path in ["sales", "stock", "messages"] {
        ana_s
            .get(&app, &format!("/api/reports/{path}?{P}"))
            .await
            .status(403);
    }
    // Recepção não tem relatórios.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, &format!("/api/reports/professionals?{P}"))
        .await
        .status(403);

    // ---- Vendas (RL-06) ----
    let v = s
        .get(&app, &format!("/api/reports/sales?{P}"))
        .await
        .ok()
        .clone();
    let methods_out = v["by_method"].as_array().unwrap();
    let total: i64 = methods_out
        .iter()
        .map(|m| m["cents"].as_i64().unwrap())
        .sum();
    assert_eq!(total, 25000);
    assert_eq!(v["by_weekday"].as_array().unwrap().len(), 7);
    // 05/01/2030 é sábado (6), 07/01/2030 é segunda (1).
    assert_eq!(v["by_weekday"][6]["cents"], 15000);
    assert_eq!(v["by_weekday"][1]["orders"], 1);
    assert_eq!(v["heat"][6][15], 1);
    assert_eq!(v["heat"][1][10], 1);
    assert_eq!(v["top_clients"][0]["name"], "Mariana");
    assert_eq!(v["top_clients"][0]["cents"], 15000);
    assert_eq!(v["top_services"][0]["name"], "Corte");
    assert_eq!(v["top_services"][0]["count"], 2);
    assert_eq!(v["top_professionals"][0]["name"], "Ana");
    let cat: i64 = v["by_category"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["cents"].as_i64().unwrap())
        .sum();
    assert_eq!(cat, 25000);

    // ---- Estoque (RL-06) ----
    let e = s
        .get(&app, &format!("/api/reports/stock?{P}"))
        .await
        .ok()
        .clone();
    assert!(e["now"]["below_min"].as_i64().unwrap() >= 1);
    assert!(e["moves"].is_array());
    assert!(e["top_outflow"].is_array());

    // ---- Mensagens (RL-06) ----
    sql(
        &pool,
        &s,
        &format!(
            "INSERT INTO outbound_messages (tenant_id, id, channel, recipient, kind, body, status, created_at)
             VALUES ('{t}', gen_random_uuid(), 'whatsapp', '5511999990000', 'reminder', 'x', 'read', '2030-01-03 10:00-03'),
                    ('{t}', gen_random_uuid(), 'whatsapp', '5511999990000', 'reminder', 'x', 'failed', '2030-01-03 10:00-03'),
                    ('{t}', gen_random_uuid(), 'whatsapp', '5511999990000', 'birthday', 'x', 'delivered', '2029-01-03 10:00-03');",
            t = s.tenant_id
        ),
    )
    .await;
    let m = s
        .get(&app, &format!("/api/reports/messages?{P}"))
        .await
        .ok()
        .clone();
    let kinds = m["by_kind"].as_array().unwrap();
    assert_eq!(kinds.len(), 1);
    assert_eq!(kinds[0]["kind"], "reminder");
    assert_eq!(kinds[0]["total"], 2);
    assert_eq!(kinds[0]["read"], 1);
    assert_eq!(kinds[0]["failed"], 1);
    assert_eq!(m["inbox"]["conversations"], 0);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn favoritos_e_envio_agendado(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("rl15-b").await;

    // ---- Favoritos (RL-07): de cada pessoa ----
    s.post(
        &app,
        "/api/reports/favorites",
        json!({"report":"xyz","name":"Teste"}),
    )
    .await
    .status(400);
    s.post(
        &app,
        "/api/reports/favorites",
        json!({"report":"vendas","name":"x"}),
    )
    .await
    .status(400);
    let list = s
        .post(
            &app,
            "/api/reports/favorites",
            json!({"report":"vendas","name":"Vendas do mês","params":{"period":"this_month"}}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["params"]["period"], "this_month");
    s.post(
        &app,
        "/api/reports/favorites",
        json!({"report":"estoque","name":"vendas do MÊS"}),
    )
    .await
    .status(201);
    s.post(
        &app,
        "/api/reports/favorites",
        json!({"report":"estoque","name":"Vendas do mês"}),
    )
    .await
    .status(400);
    let fav = sid(&list[0]);
    // Outra pessoa não vê nem apaga.
    let prof = s
        .post(
            &app,
            "/api/settings/profiles",
            json!({"name":"Relatórios sem agendar","base_role":"manager",
                   "matrix":{"reports":["access","view_all"]}}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        "/api/team/users",
        json!({"email":"fin@rl15.com","full_name":"Fernanda","role":"manager",
               "password":PASSWORD,"access_profile_id": sid(&prof)}),
    )
    .await
    .status(201);
    let fin = app.session("fin@rl15.com").await;
    assert_eq!(
        fin.get(&app, "/api/reports/favorites")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    fin.delete(&app, &format!("/api/reports/favorites/{fav}"))
        .await
        .status(404);
    s.delete(&app, &format!("/api/reports/favorites/{fav}"))
        .await
        .status(204);
    assert_eq!(
        s.get(&app, "/api/reports/favorites")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // ---- Envio agendado ----
    let body = |recipients: Value| {
        json!({"report":"financeiro","name":"Resumo semanal","period":"last_7",
               "frequency":"weekly","day":1,"hour":8,"recipients":recipients})
    };
    s.post(&app, "/api/reports/schedules", body(json!([])))
        .await
        .status(400);
    let e = s
        .post(
            &app,
            "/api/reports/schedules",
            body(json!(["nao-eh-email"])),
        )
        .await
        .status(400)
        .clone();
    assert_eq!(e["field"], "recipients");
    let mut bad = body(json!(["dona@salao.com"]));
    bad["day"] = json!(9);
    s.post(&app, "/api/reports/schedules", bad)
        .await
        .status(400);
    let mut bad = body(json!(["dona@salao.com"]));
    bad["frequency"] = json!("monthly");
    bad["day"] = json!(31);
    s.post(&app, "/api/reports/schedules", bad)
        .await
        .status(400);
    let sch = s
        .post(
            &app,
            "/api/reports/schedules",
            body(json!([
                "dona@salao.com",
                " DONA@salao.com ",
                "contador@escritorio.com"
            ])),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(sch["recipients"].as_array().unwrap().len(), 2);
    assert_eq!(sch["active"], true);
    let id = sid(&sch);
    assert_eq!(
        count(&pool, &s, &format!("SELECT count(*) FROM audit_events WHERE action = 'report.schedule_created' AND entity_id = '{id}'")).await,
        1
    );
    // Próximo envio é numa segunda às 8h no fuso do salão.
    let dow = count(
        &pool,
        &s,
        &format!(
            "SELECT extract(isodow FROM next_run_at AT TIME ZONE t.timezone)::bigint * 100
                  + extract(hour FROM next_run_at AT TIME ZONE t.timezone)::bigint
             FROM report_schedules r JOIN tenants t ON t.id = r.tenant_id WHERE r.id = '{id}'"
        ),
    )
    .await;
    assert_eq!(dow, 108);

    // Sem a ação especial de Relatórios, não agenda.
    fin.get(&app, "/api/reports/schedules").await.status(403);

    // Vence: a rotina envia um e-mail por destinatário e marca o próximo.
    sql(&pool, &s, &format!("UPDATE report_schedules SET next_run_at = now() - interval '1 minute' WHERE id = '{id}'")).await;
    let n = mayas_api::jobs::report_schedules_all(&pool, "mayas.test")
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        count(
            &pool,
            &s,
            "SELECT count(*) FROM outbound_messages WHERE kind = 'report' AND channel = 'email'"
        )
        .await,
        2
    );
    let body_ok = count(
        &pool,
        &s,
        "SELECT count(*) FROM outbound_messages WHERE kind = 'report' AND body LIKE '%Vendas%' AND body LIKE '%https://mayas.test/relatorios%'",
    )
    .await;
    assert_eq!(body_ok, 2);
    assert_eq!(
        count(&pool, &s, &format!("SELECT count(*) FROM report_schedules WHERE id = '{id}' AND next_run_at > now() AND last_sent_at IS NOT NULL")).await,
        1
    );
    // Rodar de novo não duplica.
    assert_eq!(
        mayas_api::jobs::report_schedules_all(&pool, "mayas.test")
            .await
            .unwrap(),
        0
    );

    // Enviar agora (conferência) não muda o próximo envio.
    s.post(
        &app,
        &format!("/api/reports/schedules/{id}/send"),
        json!({}),
    )
    .await
    .ok();
    assert_eq!(
        count(
            &pool,
            &s,
            "SELECT count(*) FROM outbound_messages WHERE kind = 'report'"
        )
        .await,
        4
    );

    // Pausar: versão velha dá conflito; pausado não envia.
    let cur = s.get(&app, "/api/reports/schedules").await.ok().clone();
    let v = cur["items"][0]["version"].as_i64().unwrap();
    assert!(cur["reports"].as_array().unwrap().len() >= 7);
    let mut upd = body(json!(["dona@salao.com"]));
    upd["active"] = json!(false);
    upd["version"] = json!(v + 10);
    s.put(&app, &format!("/api/reports/schedules/{id}"), upd.clone())
        .await
        .status(409);
    upd["version"] = json!(v);
    let paused = s
        .put(&app, &format!("/api/reports/schedules/{id}"), upd)
        .await
        .ok()
        .clone();
    assert_eq!(paused["active"], false);
    assert_eq!(
        count(&pool, &s, &format!("SELECT count(*) FROM audit_events WHERE action = 'report.schedule_paused' AND entity_id = '{id}'")).await,
        1
    );
    sql(&pool, &s, &format!("UPDATE report_schedules SET next_run_at = now() - interval '1 minute' WHERE id = '{id}'")).await;
    assert_eq!(
        mayas_api::jobs::report_schedules_all(&pool, "mayas.test")
            .await
            .unwrap(),
        0
    );

    // Isolamento entre salões.
    let other = app.signup("rl15-c").await;
    other
        .put(
            &app,
            &format!("/api/reports/schedules/{id}"),
            body(json!(["x@y.com"])),
        )
        .await
        .status(404);
    assert_eq!(
        other.get(&app, "/api/reports/schedules").await.ok()["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}
