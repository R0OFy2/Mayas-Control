//! Repasse de comissões por Pix em lote (CO-07): chave da profissional,
//! conferência com total esperado, envio idempotente, falha, pendente e
//! travas contra pagamento em dobro.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn pick(list: &Value, key: &str, val: &str) -> String {
    list.as_array()
        .unwrap()
        .iter()
        .find(|m| m[key] == val)
        .map(sid)
        .unwrap()
}

async fn scalar(pool: &PgPool, s: &Session, q: &str) -> i64 {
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

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn lote_pix_com_travas(pool: PgPool) {
    let state = mayas_api::AppState::new(
        pool.clone(),
        "test",
        mayas_api::ApiConfig {
            cookie_secure: false,
            ..mayas_api::ApiConfig::default()
        },
    );
    let app = TestApp::with_state(state.clone());
    let s = app.signup("rp-a").await;
    let mut pros = Vec::new();
    for n in ["Ana", "Bia", "Carla"] {
        pros.push(sid(s
            .post(
                &app,
                "/api/team/professionals",
                json!({"display_name": n, "phone": "(11) 91234-5678"}),
            )
            .await
            .status(201)));
    }
    let (ana, bia, carla) = (pros[0].clone(), pros[1].clone(), pros[2].clone());
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,"commission_bp":5000}),
        )
        .await
        .status(201));
    let methods = s
        .get(&app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    let cash_m = pick(&methods, "kind", "cash");
    let accounts = s.get(&app, "/api/finance/accounts").await.ok().clone();
    let cash = pick(&accounts, "kind", "cash");
    let bank = pick(&accounts, "kind", "bank");
    for p in &pros {
        let o = s
            .post(
                &app,
                "/api/orders",
                json!({"items":[{"kind":"service","service_id":corte,"professional_id":p}]}),
            )
            .await
            .status(201)
            .clone();
        s.post(
            &app,
            &format!("/api/orders/{}/bill", sid(&o)),
            json!({"payments":[{"kind":"method","method_id":cash_m,"amount_cents":10000}]}),
        )
        .await
        .ok();
    }
    let t = s.get(&app, "/api/finance/summary").await.ok()["today"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = s
        .post(
            &app,
            "/api/commissions/closings",
            json!({"from": t, "to": t, "professional_ids": pros}),
        )
        .await
        .status(201)
        .clone();
    let created = r["created"].as_array().unwrap().clone();
    let closing = |p: &str| sid(created.iter().find(|c| c["professional_id"] == p).unwrap());
    let (ca, cb, cc) = (closing(&ana), closing(&bia), closing(&carla));
    assert!(created.iter().all(|c| c["total_cents"] == 5000));

    // Chaves: validação no formato do DICT.
    let r = s
        .put(
            &app,
            &format!("/api/team/professionals/{ana}/pix-key"),
            json!({"key_type":"cpf","key":"111.111.111-11"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "key");
    let k = s
        .put(
            &app,
            &format!("/api/team/professionals/{ana}/pix-key"),
            json!({"key_type":"cpf","key":"529.982.247-25","holder_name":"Ana Paula"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(k["key"], "52998224725");
    assert_eq!(k["masked"], "***.982.247-**");
    s.put(
        &app,
        &format!("/api/team/professionals/{bia}/pix-key"),
        json!({"key_type":"email","key":"falha@bia.com.br"}),
    )
    .await
    .ok();

    // A profissional cadastra a própria chave; não mexe na das outras.
    let me = app.member(&s, "professional", true).await;
    let my = me.professional_id.clone().unwrap();
    me.put(
        &app,
        &format!("/api/team/professionals/{ana}/pix-key"),
        json!({"key_type":"email","key":"golpe@x.com.br"}),
    )
    .await
    .status(403);
    me.put(
        &app,
        &format!("/api/team/professionals/{my}/pix-key"),
        json!({"key_type":"phone","key":"(11) 98765-4321"}),
    )
    .await
    .ok();
    me.put(
        &app,
        &format!("/api/team/professionals/{my}/pix-key"),
        json!({"key_type":"phone","key":"(11) 98765-0000"}),
    )
    .await
    .ok();
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'professional.pix_key_changed'"
        )
        .await,
        2
    );
    // Quem não paga comissões não vê a prévia.
    me.get(&app, &format!("/api/commissions/payouts/preview?ids={ca}"))
        .await
        .status(403);

    // Prévia: Carla sem chave fica de fora; total só do que vai sair.
    let pv = s
        .get(
            &app,
            &format!("/api/commissions/payouts/preview?ids={ca},{cb},{cc}"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(pv["total_cents"], 10000);
    assert_eq!(pv["simulated"], true);
    let items = pv["items"].as_array().unwrap();
    let carla_item = items
        .iter()
        .find(|i| i["closing_id"] == cc.as_str())
        .unwrap();
    assert_eq!(carla_item["blocked"], "sem chave Pix cadastrada");
    assert_eq!(items[0]["key_recent"], true);
    assert!(items[0]["key"]["key"].is_null());

    // Lote com item bloqueado, total velho ou conta de caixa: nada sai.
    let r = s
        .post(
            &app,
            "/api/commissions/payouts",
            json!({"ids":[ca,cb,cc],"account_id":bank,"expected_total_cents":15000}),
        )
        .await;
    assert!(r.status(409)["message"].as_str().unwrap().contains("Carla"));
    let r = s
        .post(
            &app,
            "/api/commissions/payouts",
            json!({"ids":[ca,cb],"account_id":bank,"expected_total_cents":9000}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("mudaram")
    );
    s.post(
        &app,
        "/api/commissions/payouts",
        json!({"ids":[ca,cb],"account_id":cash,"expected_total_cents":10000}),
    )
    .await
    .status(400);
    assert_eq!(scalar(&pool, &s, "SELECT count(*) FROM payouts").await, 0);

    // Envia Ana e Bia: Ana cai, Bia é recusada pelo DICT.
    let b = s
        .post(
            &app,
            "/api/commissions/payouts",
            json!({"ids":[ca,cb],"account_id":bank,"expected_total_cents":10000}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b["number"], 1);
    let it = b["items"].as_array().unwrap();
    let pa = it.iter().find(|i| i["closing_id"] == ca.as_str()).unwrap();
    let pb = it.iter().find(|i| i["closing_id"] == cb.as_str()).unwrap();
    assert_eq!(pa["status"], "sent");
    assert!(pa["end_to_end_id"].as_str().unwrap().starts_with('E'));
    assert_eq!(pb["status"], "failed");
    assert!(pb["error"].as_str().unwrap().contains("DICT"));
    let d = s
        .get(&app, &format!("/api/commissions/closings/{ca}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["status"], "paid");
    assert_eq!(d["account_id"], bank.as_str());
    let txn = d["transaction_id"].as_str().unwrap().to_owned();
    let e = s
        .get(&app, &format!("/api/finance/entries/{txn}"))
        .await
        .ok()
        .clone();
    assert_eq!(e["direction"], "out");
    assert_eq!(e["gross_cents"], 5000);
    assert!(e["document"].as_str().unwrap().starts_with("Pix E"));
    let d = s
        .get(&app, &format!("/api/commissions/closings/{cb}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["status"], "closed");
    assert_eq!(
        scalar(&pool, &s, "SELECT count(*) FROM outbound_messages WHERE kind = 'payout' AND body LIKE 'Seu repasse%'").await,
        1
    );
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM notifications WHERE event = 'commissions.payout'"
        )
        .await,
        1
    );

    // Pago por Pix não desfaz nem paga de novo.
    let r = s
        .post(
            &app,
            &format!("/api/commissions/closings/{ca}/unpay"),
            json!({"reason":"Teste"}),
        )
        .await;
    assert!(r.status(409)["message"].as_str().unwrap().contains("Pix"));
    s.post(
        &app,
        "/api/commissions/closings/pay",
        json!({"ids":[ca],"account_id":cash}),
    )
    .await
    .status(409);

    // Bia corrige a chave; o banco deixa em processamento.
    s.put(
        &app,
        &format!("/api/team/professionals/{bia}/pix-key"),
        json!({"key_type":"email","key":"pendente@bia.com.br"}),
    )
    .await
    .ok();
    let b2 = s
        .post(
            &app,
            "/api/commissions/payouts",
            json!({"ids":[cb],"account_id":bank,"expected_total_cents":5000}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(b2["number"], 2);
    let p2 = sid(&b2["items"][0]);
    assert_eq!(b2["items"][0]["status"], "pending");
    // Enquanto o banco processa: sem pagamento manual nem segundo Pix.
    let r = s
        .post(
            &app,
            "/api/commissions/closings/pay",
            json!({"ids":[cb],"account_id":cash}),
        )
        .await;
    assert!(
        r.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("andamento")
    );
    let pv = s
        .get(&app, &format!("/api/commissions/payouts/preview?ids={cb}"))
        .await
        .ok()
        .clone();
    assert_eq!(pv["items"][0]["blocked"], "já tem um Pix em andamento");
    assert_eq!(pv["total_cents"], 0);
    // A rotina consulta o banco e baixa o fechamento.
    mayas_api::jobs::payouts_all(&state).await.unwrap();
    let p = s
        .get(&app, &format!("/api/commissions/closings/{cb}/payouts"))
        .await
        .ok()
        .clone();
    let arr = p.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    let live = arr.iter().find(|x| x["id"] == p2.as_str()).unwrap();
    assert_eq!(live["status"], "sent");
    assert_eq!(live["key"], "pe***@bia.com.br");
    let d = s
        .get(&app, &format!("/api/commissions/closings/{cb}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["status"], "paid");
    // Rodar de novo não paga duas vezes.
    mayas_api::jobs::payouts_all(&state).await.unwrap();
    assert_eq!(
        scalar(&pool, &s, "SELECT count(*) FROM transactions WHERE category_id = (SELECT id FROM finance_categories WHERE system_key = 'commissions') AND status <> 'cancelled'").await,
        2
    );

    // Histórico dos lotes e auditoria.
    let l = s.get(&app, "/api/commissions/payouts").await.ok().clone();
    let first = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["number"] == 1)
        .unwrap();
    assert_eq!(first["sent"], 1);
    assert_eq!(first["failed"], 1);
    assert_eq!(first["sent_cents"], 5000);
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action = 'commissions.paid_pix'"
        )
        .await,
        2
    );
    assert_eq!(
        scalar(
            &pool,
            &s,
            "SELECT count(*) FROM audit_events WHERE action = 'commissions.payout_batch'"
        )
        .await,
        2
    );
}
