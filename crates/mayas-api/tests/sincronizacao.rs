//! Sincronização do modo offline (seção 4.3): operações com relógio lógico,
//! aplicadas na ordem, sem duplicar e com as regras de conflito por entidade.

mod common;

use common::*;
use mayas_sync::Clock;
use serde_json::{Value, json};
use uuid::Uuid;

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

struct Dev {
    id: Uuid,
    clock: Clock,
}

impl Dev {
    fn new() -> Self {
        let id = Uuid::now_v7();
        Self {
            id,
            clock: Clock::new(mayas_sync::hlc::node_of(id)),
        }
    }
    fn tick(&mut self, ms: u64) -> String {
        self.clock.tick(ms).unwrap().to_string()
    }
}

fn now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

fn op(id: Uuid, hlc: &str, kind: &str, entity: Option<&str>, label: &str, payload: Value) -> Value {
    json!({"id": id, "hlc": hlc, "kind": kind, "entity_id": entity, "label": label, "payload": payload})
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn log_offline_sobe_na_ordem_sem_duplicar_e_com_regras_de_conflito(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("sy-a").await;
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana Ribeiro"}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":8000}),
        )
        .await
        .status(201));
    let maria = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Maria Lima"}))
        .await
        .status(201));
    let lia = sid(s
        .post(&app, "/api/clients", json!({"full_name":"Lia Rocha"}))
        .await
        .status(201));
    let prod = sid(s
        .post(&app, "/api/catalog/products", json!({"name":"Shampoo","measure":"un","content_milli":1000,"cost_cents":2000,"sale_price_cents":6900,"barcode":"7891234567895"}))
        .await
        .status(201));
    s.post(
        &app,
        "/api/stock/adjustments",
        json!({"product_id":prod,"mode":"in","qty_milli":10000,"notes":"Saldo"}),
    )
    .await
    .status(201);
    s.post(&app, "/api/cash/sessions", json!({"opening_cents":10000}))
        .await
        .status(201);
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash = sid(methods
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "cash")
        .unwrap());
    let g = s.get(&app, "/api/agenda").await.ok().clone();
    let today = g["today"].as_str().unwrap().to_owned();
    let appt = |client: &str, at: i64| {
        json!({"id": Uuid::now_v7(), "client_id": client, "fit_in": true, "status":"unconfirmed",
               "items":[{"service_id":corte,"professional_id":pro,"date":today,"start_min":at}]})
    };

    // Dois aparelhos: a recepção A marca às 10h; o aparelho B, sem internet,
    // marca a Lia no mesmo horário. A chega primeiro, então fica com o horário.
    let mut a = Dev::new();
    let mut b = Dev::new();
    let t = now_ms();
    let a_book = appt(&maria, 600);
    let a_id = a_book["id"].as_str().unwrap().to_owned();
    let op_a = Uuid::now_v7();
    let r = s
        .post(
            &app,
            "/api/sync/push",
            json!({"device_id": a.id, "ops":[op(op_a, &a.tick(t), "appointment_create", None, "Maria · 10:00", {
                let mut v = a_book.clone();
                v["fit_in"] = json!(false);
                v
            })]}),
        )
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "applied");
    assert!(r["server_hlc"].as_str().unwrap().len() == 30);

    // Reenvio da mesma operação: não duplica.
    let again = s
        .post(&app, "/api/sync/push", json!({"device_id": a.id, "ops":[op(op_a, &a.tick(t + 1), "appointment_create", None, "", appt(&maria, 600))]}))
        .await
        .status(200)
        .clone();
    assert_eq!(again["results"][0]["status"], "duplicate");
    let ag = s.get(&app, "/api/agenda").await.ok().clone();
    assert_eq!(
        ag["items"].as_array().unwrap().len(),
        1,
        "um agendamento só"
    );

    // B tinha tirado o horário offline (relógio mais antigo): conflito, o primeiro fica.
    let op_b = Uuid::now_v7();
    let lia_book = {
        let mut v = appt(&lia, 630);
        v["fit_in"] = json!(false);
        v
    };
    let conf = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(op_b, &b.tick(t - 5000), "appointment_create", None, "Lia · 10:30", lia_book)]}))
        .await
        .status(200)
        .clone();
    assert_eq!(conf["results"][0]["status"], "conflict", "{conf}");
    assert!(
        conf["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("primeiro a confirmar")
    );
    assert_eq!(
        s.get(&app, "/api/agenda").await.ok()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // O operador é avisado.
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        n.as_array()
            .unwrap()
            .iter()
            .any(|x| x["event"] == "sync.conflict"
                && x["body"].as_str().unwrap().contains("Lia · 10:30"))
    );
    // E o reenvio de uma operação barrada devolve o mesmo resultado, sem tentar de novo.
    let conf2 = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(op_b, &b.tick(t), "appointment_create", None, "", json!({}))]}))
        .await
        .status(200)
        .clone();
    assert_eq!(conf2["results"][0]["status"], "conflict");

    // Ordem do relógio: confirmar e depois cancelar, mandados fora de ordem.
    let (confirm, cancel) = (Uuid::now_v7(), Uuid::now_v7());
    let h1 = a.tick(t + 10);
    let h2 = a.tick(t + 20);
    let both = s
        .post(
            &app,
            "/api/sync/push",
            json!({"device_id": a.id, "ops":[
                op(cancel, &h2, "appointment_status", Some(&a_id), "Cancelado", json!({"status":"cancelled"})),
                op(confirm, &h1, "appointment_status", Some(&a_id), "Confirmado", json!({"status":"confirmed"})),
            ]}),
        )
        .await
        .status(200)
        .clone();
    assert_eq!(
        both["results"][0]["id"],
        confirm.to_string(),
        "aplica na ordem do relógio"
    );
    assert_eq!(both["results"][0]["status"], "applied");
    assert_eq!(both["results"][1]["status"], "applied");
    assert_eq!(
        s.get(&app, &format!("/api/agenda/appointments/{a_id}"))
            .await
            .ok()["status"],
        "cancelled"
    );

    // Cancelado por outra pessoa não volta a andar pelo offline.
    let late = Uuid::now_v7();
    let r = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(late, &b.tick(t + 30), "appointment_status", Some(&a_id), "Cliente chegou", json!({"status":"waiting"}))]}))
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "conflict");
    assert!(
        r["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("cancelado")
    );

    // Comanda faturada nunca é sobrescrita.
    let fresh = s
        .post(&app, "/api/agenda/appointments", appt(&lia, 900))
        .await
        .status(201)
        .clone();
    let fid = fresh["ids"][0].as_str().unwrap().to_owned();
    let order = s
        .post(
            &app,
            &format!("/api/orders/from-appointment/{fid}"),
            json!({}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        &format!("/api/orders/{}/bill", sid(&order)),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":8000}]}),
    )
    .await
    .ok();
    let billed = s
        .get(&app, &format!("/api/agenda/appointments/{fid}"))
        .await
        .ok()
        .clone();
    assert_eq!(billed["status"], "billed");
    let r = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(Uuid::now_v7(), &b.tick(t + 40), "appointment_status", Some(&fid), "Cancelado", json!({"status":"cancelled"}))]}))
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "conflict");
    assert!(
        r["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("faturada")
    );
    assert_eq!(
        s.get(&app, &format!("/api/agenda/appointments/{fid}"))
            .await
            .ok()["status"],
        "billed"
    );

    // Caixa é do operador local: a venda de balcão feita offline entra e o reenvio não duplica.
    let sale_id = Uuid::now_v7();
    let sale = json!({"id": sale_id, "items":[{"product_id": prod}], "payments":[{"kind":"method","method_id":cash,"amount_cents":6900}]});
    let sale_op = Uuid::now_v7();
    let h = b.tick(t + 50);
    let r = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(sale_op, &h, "quick_sale", None, "Venda de balcão", sale.clone())]}))
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "applied");
    // Operação nova com o mesmo id de venda (reenvio com outro id de operação): idempotente pela venda.
    let r = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(Uuid::now_v7(), &b.tick(t + 60), "quick_sale", None, "Venda de balcão", sale)]}))
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "duplicate");
    let orders = s.get(&app, "/api/orders?status=billed").await.ok().clone();
    assert_eq!(
        orders
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["total_cents"] == 6900)
            .count(),
        1
    );

    // Operação desconhecida, relógio ilegível e relógio adiantado são recusados.
    let r = s
        .post(
            &app,
            "/api/sync/push",
            json!({"device_id": b.id, "ops":[
                {"id": Uuid::now_v7(), "hlc": "lixo", "kind": "quick_sale", "payload": {}},
            ]}),
        )
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "rejected");
    let future = mayas_sync::Hlc {
        wall_ms: now_ms() + 3 * 3600 * 1000,
        counter: 0,
        node: 1,
    }
    .to_string();
    let r = s
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(Uuid::now_v7(), &future, "quick_sale", None, "", json!({"items":[],"payments":[]}))]}))
        .await
        .status(200)
        .clone();
    assert_eq!(r["results"][0]["status"], "rejected");
    assert!(
        r["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("adiantado")
    );
    s.post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[{"id": Uuid::now_v7(), "hlc": b.tick(t), "kind": "drop_table", "payload": {}}]}))
        .await
        .status(400);

    // Quem não tem permissão não passa: profissional não vende no balcão.
    let pr = app.member(&s, "professional", true).await;
    let r = pr
        .post(&app, "/api/sync/push", json!({"device_id": b.id, "ops":[op(Uuid::now_v7(), &b.tick(t + 70), "appointment_create", None, "", json!({"items":[]}))]}))
        .await
        .status(200)
        .clone();
    assert_ne!(r["results"][0]["status"], "applied");

    // Conferência: dono vê as operações com problema.
    let probs = s
        .get(&app, "/api/sync/ops?problems=true")
        .await
        .ok()
        .clone();
    assert!(probs.as_array().unwrap().len() >= 4);
    assert!(
        probs
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["outcome"] == "conflict" || o["outcome"] == "rejected")
    );
    let all = s.get(&app, "/api/sync/ops").await.ok().clone();
    assert!(all.as_array().unwrap().len() > probs.as_array().unwrap().len());
    // Limite de tamanho.
    let many: Vec<Value> = (0..201)
        .map(|_| {
            op(
                Uuid::now_v7(),
                &b.tick(t),
                "quick_sale",
                None,
                "",
                json!({}),
            )
        })
        .collect();
    s.post(
        &app,
        "/api/sync/push",
        json!({"device_id": b.id, "ops": many}),
    )
    .await
    .status(400);
    // Sem sessão não entra.
    app.call(
        axum::http::Method::POST,
        "/api/sync/push",
        None,
        Some(json!({"device_id": b.id, "ops": []})),
    )
    .await
    .status(401);
}
