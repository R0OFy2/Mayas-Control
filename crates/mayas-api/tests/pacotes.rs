//! Pacotes (PC-01 a PC-03, CM-02): modelo, venda pela comanda com comissão
//! do vendedor, abatimento de sessão com comissão sobre o valor da sessão,
//! extrato, reabertura, validade, cancelamento com crédito, aviso de
//! vencimento e permissões.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn cash_method(app: &TestApp, s: &Session) -> String {
    let m = s
        .get(app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    m.as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .map(sid)
        .unwrap()
}

struct Setup {
    ana: String,
    corte: String,
    hidra: String,
    cliente: String,
    modelo: String,
    cash: String,
}

async fn setup(app: &TestApp, s: &Session) -> Setup {
    let ana = sid(s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name":"Ana","phone":"(11) 91234-5678"}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":8000,"commission_bp":4000}),
        )
        .await
        .status(201));
    let hidra = sid(s
        .post(
            app,
            "/api/catalog/services",
            json!({"name":"Hidratação","duration_min":45,"price_cents":4000,"commission_bp":5000}),
        )
        .await
        .status(201));
    let cliente = sid(s
        .post(
            app,
            "/api/clients",
            json!({"full_name":"Bia Souza","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));

    // Validações do modelo.
    let r = s
        .post(
            app,
            "/api/packages/templates",
            json!({"name":"Vazio","price_cents":100,"validity_days":30,"items":[]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "items");
    s.post(
        app,
        "/api/packages/templates",
        json!({"name":"Dup","price_cents":100,"validity_days":30,
        "items":[{"service_id":corte,"sessions":1},{"service_id":corte,"sessions":2}]}),
    )
    .await
    .status(400);
    let r = s
        .post(
            app,
            "/api/packages/templates",
            json!({"name":"Prazo","price_cents":100,"validity_days":0,
        "items":[{"service_id":corte,"sessions":1}]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "validity_days");

    // Tabela: 5 cortes (400) + 5 hidratações (200) = 600; pacote por 480.
    let m = s
        .post(
            app,
            "/api/packages/templates",
            json!({"name":"Cabelo em dia","price_cents":48000,"validity_days":90,
            "seller_commission_bp":500,
            "items":[{"service_id":corte,"sessions":5},{"service_id":hidra,"sessions":5}]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(m["list_cents"], 60000);
    assert_eq!(m["items"].as_array().unwrap().len(), 2);
    let r = s
        .post(
            app,
            "/api/packages/templates",
            json!({"name":"cabelo EM DIA","price_cents":1,"validity_days":1,
            "items":[{"service_id":corte,"sessions":1}]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "name");
    let cash = cash_method(app, s).await;
    Setup {
        ana,
        corte,
        hidra,
        cliente,
        modelo: sid(&m),
        cash,
    }
}

/// Vende o pacote pelo atalho e fatura a comanda em dinheiro.
async fn sell(app: &TestApp, s: &Session, st: &Setup) -> (String, Value) {
    let r = s
        .post(
            app,
            "/api/packages/sell",
            json!({"client_id":st.cliente,"template_id":st.modelo,"seller_id":st.ana}),
        )
        .await
        .status(201)
        .clone();
    let order = r["order_id"].as_str().unwrap().to_owned();
    let b = s
        .post(
            app,
            &format!("/api/orders/{order}/bill"),
            json!({"payments":[{"kind":"method","method_id":st.cash,"amount_cents":48000}]}),
        )
        .await
        .ok()
        .clone();
    (order, b)
}

fn item_of<'a>(d: &'a Value, service: &str) -> &'a Value {
    d["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["service_id"] == service)
        .unwrap()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn venda_uso_extrato_e_reabertura(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("pc-a").await;
    let st = setup(&app, &s).await;

    // Venda: comissão de 5% para a vendedora sobre o valor pago.
    let (sale_order, b) = sell(&app, &s, &st).await;
    let cm = b["commissions"].as_array().unwrap();
    let c = cm.iter().find(|c| c["kind"] == "package").unwrap();
    assert_eq!(c["amount_cents"], 2400);
    assert_eq!(c["professional_id"], st.ana.as_str());

    let list = s
        .get(&app, &format!("/api/packages?client_id={}", st.cliente))
        .await
        .ok()
        .clone();
    assert_eq!(list.as_array().unwrap().len(), 1);
    let p = &list[0];
    assert_eq!(p["status"], "active");
    assert_eq!(p["sessions"], 10);
    assert_eq!(p["used"], 0);
    assert_eq!(p["seller_name"], "Ana");
    let pid = sid(p);
    let d = s
        .get(&app, &format!("/api/packages/{pid}"))
        .await
        .ok()
        .clone();
    // 480 repartido pela tabela: corte 320, hidratação 160.
    let corte_item = item_of(&d, &st.corte).clone();
    assert_eq!(corte_item["value_cents"], 32000);
    assert_eq!(item_of(&d, &st.hidra)["value_cents"], 16000);
    assert_eq!(d["remaining_value_cents"], 48000);
    let corte_pi = sid(&corte_item);

    // Sessões disponíveis na comanda.
    let av = s
        .get(
            &app,
            &format!("/api/packages/available?client_id={}", st.cliente),
        )
        .await
        .ok()
        .clone();
    assert_eq!(av.as_array().unwrap().len(), 2);

    // Comanda sem cliente não usa sessão; outro cliente também não.
    s.post(&app, "/api/orders", json!({"items":[{"kind":"service","service_id":st.corte,"professional_id":st.ana,"package_item_id":corte_pi}]}))
        .await
        .status(400);
    // Mais sessões que o saldo.
    let r = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id":st.cliente,"items":[{"kind":"service","service_id":st.corte,
            "professional_id":st.ana,"package_item_id":corte_pi,"qty_milli":6000}]}),
        )
        .await;
    let e = r.status(400).to_string();
    assert!(e.contains("restam 5"), "{e}");

    // Uso de uma sessão: item sai de graça; comissão sobre o valor da
    // sessão (320 / 5 = 64 × 40% = 25,60).
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id":st.cliente,"items":[{"kind":"service","service_id":st.corte,
            "professional_id":st.ana,"package_item_id":corte_pi,"unit_price_cents":9999}]}),
        )
        .await
        .status(201)
        .clone();
    let use_order = sid(&o);
    assert_eq!(o["items"][0]["unit_price_cents"], 0);
    assert_eq!(o["items"][0]["package_name"], "Cabelo em dia");
    assert!(
        o["items"][0]["description"]
            .as_str()
            .unwrap()
            .contains("Cabelo em dia")
    );
    // Trocar o cliente com sessão de pacote na comanda é recusado.
    let other = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Outra Pessoa"}))
        .await
        .status(201));
    s.put(
        &app,
        &format!("/api/orders/{use_order}"),
        json!({"client_id": other, "version": o["version"]}),
    )
    .await
    .status(400);
    let b = s
        .post(
            &app,
            &format!("/api/orders/{use_order}/bill"),
            json!({"payments":[]}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b["total_cents"], 0);
    let c = b["commissions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "service")
        .unwrap()
        .clone();
    assert_eq!(c["base_cents"], 6400);
    assert_eq!(c["amount_cents"], 2560);

    let d = s
        .get(&app, &format!("/api/packages/{pid}"))
        .await
        .ok()
        .clone();
    assert_eq!(item_of(&d, &st.corte)["used"], 1);
    let kinds: Vec<&str> = d["movements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["sale", "sale", "use"]);
    assert_eq!(d["remaining_value_cents"], 48000 - 6400);

    // Pacote com sessão usada em outra comanda: a venda não reabre.
    s.post(
        &app,
        &format!("/api/orders/{sale_order}/reopen"),
        json!({"reason":"teste"}),
    )
    .await
    .status(409);

    // Reabrir a comanda do uso devolve a sessão; o item pode ser apagado.
    s.post(
        &app,
        &format!("/api/orders/{use_order}/reopen"),
        json!({"reason":"Lançado errado"}),
    )
    .await
    .ok();
    let d = s
        .get(&app, &format!("/api/packages/{pid}"))
        .await
        .ok()
        .clone();
    assert_eq!(item_of(&d, &st.corte)["used"], 0);
    let last = d["movements"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["kind"], "reversal");
    assert_eq!(last["sessions"], 1);
    let od = s
        .get(&app, &format!("/api/orders/{use_order}"))
        .await
        .ok()
        .clone();
    let item = sid(&od["items"][0]);
    s.delete(&app, &format!("/api/orders/{use_order}/items/{item}"))
        .await
        .ok();

    // Agora a comanda da venda reabre e o pacote é cancelado junto.
    s.post(
        &app,
        &format!("/api/orders/{sale_order}/reopen"),
        json!({"reason":"Cliente desistiu"}),
    )
    .await
    .ok();
    let p = s
        .get(&app, &format!("/api/packages/{pid}"))
        .await
        .ok()
        .clone();
    assert_eq!(p["status"], "cancelled");

    // Venda de pacote exige cliente na comanda.
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"items":[{"kind":"package","package_template_id":st.modelo}]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(o["items"][0]["unit_price_cents"], 48000);
    let r = s
        .post(
            &app,
            &format!("/api/orders/{}/bill", sid(&o)),
            json!({"payments":[{"kind":"method","method_id":st.cash,"amount_cents":48000}]}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "client_id");

    // Abrir a comanda pela agenda já usa a sessão do pacote (CM-02).
    sell(&app, &s, &st).await;
    let week = json!({"days":[[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}],[{"start":480,"end":1200}]]});
    s.put(
        &app,
        &format!("/api/team/professionals/{}", st.ana),
        json!({"display_name":"Ana","schedule":week}),
    )
    .await
    .ok();
    let a = s
        .post(&app, "/api/agenda/appointments", json!({"client_id":st.cliente,"items":[
            {"service_id":st.hidra,"professional_id":st.ana,"date":"2030-01-07","start_min":600,"price_cents":4000}]}))
        .await;
    let appt = a.status(201)["ids"][0].as_str().unwrap().to_owned();
    let o = s
        .post(
            &app,
            &format!("/api/orders/from-appointment/{appt}"),
            json!({}),
        )
        .await
        .status(201)
        .clone();
    assert!(o["items"][0]["package_item_id"].is_string());
    assert_eq!(o["items"][0]["unit_price_cents"], 0);

    // Auditoria da venda.
    let a = s
        .get(&app, "/api/audit?entity=client_package")
        .await
        .ok()
        .clone();
    assert!(
        a.as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "package.sold")
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn validade_cancelamento_aviso_e_permissoes(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("pc-b").await;
    let st = setup(&app, &s).await;
    sell(&app, &s, &st).await;
    let list = s
        .get(&app, &format!("/api/packages?client_id={}", st.cliente))
        .await
        .ok()
        .clone();
    let pid = sid(&list[0]);
    let d = s
        .get(&app, &format!("/api/packages/{pid}"))
        .await
        .ok()
        .clone();
    let corte_pi = sid(item_of(&d, &st.corte));

    // Recepção vende e consulta, mas não estende nem cancela.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/packages").await.ok();
    rec.post(
        &app,
        "/api/packages/templates",
        json!({"name":"X","price_cents":1,"validity_days":1,
        "items":[{"service_id":st.corte,"sessions":1}]}),
    )
    .await
    .status(403);
    rec.post(
        &app,
        &format!("/api/packages/{pid}/extend"),
        json!({"expires_on":"2030-01-01","reason":"x"}),
    )
    .await
    .status(403);
    rec.post(
        &app,
        &format!("/api/packages/{pid}/cancel"),
        json!({"reason":"x"}),
    )
    .await
    .status(403);
    // Profissional não abre a tela de pacotes, mas usa a sessão na comanda.
    let pro = app.member(&s, "professional", true).await;
    pro.get(&app, "/api/packages").await.status(403);
    pro.get(
        &app,
        &format!("/api/packages/available?client_id={}", st.cliente),
    )
    .await
    .ok();

    // Vence: o pacote passa a "vencido" e a recepção não usa a sessão.
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE client_packages SET sold_on = sold_on - 100, expires_on = expires_on - 100",
    )
    .execute(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let list = s
        .get(&app, "/api/packages?status=expired")
        .await
        .ok()
        .clone();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["status"], "expired");
    let r = rec
        .post(
            &app,
            "/api/orders",
            json!({"client_id":st.cliente,"items":[{"kind":"service","service_id":st.corte,
            "professional_id":st.ana,"package_item_id":corte_pi}]}),
        )
        .await;
    let e = r.status(400).to_string();
    assert!(e.contains("vencido"), "{e}");

    // O dono estende (motivo obrigatório) e o pacote volta a valer.
    s.post(
        &app,
        &format!("/api/packages/{pid}/extend"),
        json!({"expires_on":"2020-01-01","reason":"x"}),
    )
    .await
    .status(400);
    s.post(
        &app,
        &format!("/api/packages/{pid}/extend"),
        json!({"expires_on":"2099-01-01","reason":""}),
    )
    .await
    .status(400);
    let today = s.get(&app, "/api/finance/summary").await.ok()["today"]
        .as_str()
        .unwrap()
        .to_owned();
    let soon = time::Date::parse(&today, &time::format_description::well_known::Iso8601::DATE)
        .unwrap()
        + time::Duration::days(5);
    let soon = format!(
        "{}-{:02}-{:02}",
        soon.year(),
        u8::from(soon.month()),
        soon.day()
    );
    let e = s
        .post(
            &app,
            &format!("/api/packages/{pid}/extend"),
            json!({"expires_on": soon, "reason":"Cliente viajou"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(e["status"], "active");
    assert_eq!(e["expiring"], true);

    // Aviso de vencimento (PC-03): sai uma vez dentro da janela.
    s.put(&app, "/api/packages/settings", json!({"warn_days": 99}))
        .await
        .status(400);
    s.put(&app, "/api/packages/settings", json!({"warn_days": 3}))
        .await
        .ok();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    assert_eq!(
        mayas_api::jobs::warn_expiring(&mut tx, "mayascontrol.com.br", Some(10))
            .await
            .unwrap(),
        0
    );
    tx.commit().await.unwrap();
    s.put(&app, "/api/packages/settings", json!({"warn_days": 7}))
        .await
        .ok();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    assert_eq!(
        mayas_api::jobs::warn_expiring(&mut tx, "mayascontrol.com.br", Some(10))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        mayas_api::jobs::warn_expiring(&mut tx, "mayascontrol.com.br", Some(10))
            .await
            .unwrap(),
        0
    );
    let body: String =
        sqlx::query_scalar("SELECT body FROM outbound_messages WHERE kind = 'package_expiring'")
            .fetch_one(tx.conn())
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(
        body.contains("Bia") && body.contains("Cabelo em dia") && body.contains("10 sessões"),
        "{body}"
    );

    // Ajuste manual: consome uma sessão feita antes do sistema e devolve.
    let a = s
        .post(
            &app,
            &format!("/api/packages/{pid}/adjust"),
            json!({"package_item_id":corte_pi,"sessions":-1,"reason":"Sessão antiga"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(item_of(&a, &st.corte)["used"], 1);
    s.post(
        &app,
        &format!("/api/packages/{pid}/adjust"),
        json!({"package_item_id":corte_pi,"sessions":2,"reason":"x"}),
    )
    .await
    .status(400);

    // Cancelamento devolve o valor que sobra como crédito do cliente.
    let c = s
        .post(
            &app,
            &format!("/api/packages/{pid}/cancel"),
            json!({"reason":"Mudou de cidade","refund_credit":true}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(c["status"], "cancelled");
    assert_eq!(c["refund_cents"], 48000 - 6400);
    let cl = s
        .get(&app, &format!("/api/clients/{}", st.cliente))
        .await
        .ok()
        .clone();
    assert_eq!(cl["balances"]["credit_cents"], 48000 - 6400);
    s.post(
        &app,
        &format!("/api/packages/{pid}/cancel"),
        json!({"reason":"de novo"}),
    )
    .await
    .status(409);
    let av = s
        .get(
            &app,
            &format!("/api/packages/available?client_id={}", st.cliente),
        )
        .await
        .ok()
        .clone();
    assert!(av.as_array().unwrap().is_empty());
}
