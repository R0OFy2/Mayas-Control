//! Minha assinatura (CF-04) e inadimplência (CF-05): troca de plano e de
//! dia, fatura da renovação, avisos, carência, modo leitura, pagamento,
//! cancelamento com reembolso proporcional, reativação e webhook.

mod common;

use axum::http::Method;
use common::*;
use mayas_api::integrations::billing::SimulatedBilling;
use serde_json::{Value, json};
use time::{Date, Duration};

const TOKEN: &str = "segredo-do-gateway-123";

fn day(v: &Value) -> Date {
    let s = v.as_str().unwrap();
    Date::parse(
        &s[..10],
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap()
}

async fn job(pool: &PgPool, s: &Session, today: Date) {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    mayas_api::jobs::billing(
        &mut tx,
        &mayas_api::Prices::default(),
        &SimulatedBilling,
        today,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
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

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
#[allow(clippy::too_many_lines)]
async fn assinatura_completa(pool: PgPool) {
    let app = TestApp::with_config(
        pool.clone(),
        mayas_api::ApiConfig {
            cookie_secure: false,
            billing_webhook_token: Some(TOKEN.into()),
            ..mayas_api::ApiConfig::default()
        },
    );
    let s = app.signup("as-a").await;
    let p = mayas_api::Prices::default();

    // Teste gratuito: plano Equipe, sem faturas.
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    assert_eq!(v["subscription"]["status"], "trialing");
    assert_eq!(v["tenant_status"], "trial");
    assert_eq!(v["plans"].as_array().unwrap().len(), 4);
    assert!(v["invoices"].as_array().unwrap().is_empty());
    assert_eq!(v["simulated"], true);
    // Só o proprietário.
    let mgr = app.member(&s, "manager", false).await;
    mgr.get(&app, "/api/subscription").await.status(403);
    mgr.put(&app, "/api/subscription/plan", json!({"plan":"rede"}))
        .await
        .status(403);

    // No teste a troca de plano é imediata e sem cobrança.
    let v = s
        .put(&app, "/api/subscription/plan", json!({"plan":"salao"}))
        .await
        .ok()
        .clone();
    assert_eq!(v["subscription"]["plan"], "salao");
    assert!(v["invoices"].as_array().unwrap().is_empty());
    s.put(&app, "/api/subscription/plan", json!({"plan":"xyz"}))
        .await
        .status(400);
    // Dia de vencimento.
    s.put(
        &app,
        "/api/subscription/billing-day",
        json!({"billing_day": 30}),
    )
    .await
    .status(400);
    let v = s
        .put(
            &app,
            "/api/subscription/billing-day",
            json!({"billing_day": 5}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["subscription"]["billing_day"], 5);
    let due = day(&v["subscription"]["current_period_end"]);
    assert_eq!(due.day(), 5);

    // Fatura da renovação sai 5 dias antes; aviso 3 dias antes.
    job(&pool, &s, due - Duration::days(6)).await;
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    assert!(v["invoices"].as_array().unwrap().is_empty());
    job(&pool, &s, due - Duration::days(5)).await;
    job(&pool, &s, due - Duration::days(5)).await;
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    let inv = v["invoices"].as_array().unwrap();
    assert_eq!(inv.len(), 1, "não duplica");
    assert_eq!(inv[0]["amount_cents"], p.salao);
    assert_eq!(inv[0]["status"], "open");
    assert_eq!(day(&inv[0]["due_on"]), due);
    let invoice = inv[0]["id"].as_str().unwrap().to_owned();
    job(&pool, &s, due - Duration::days(3)).await;
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(n.to_string().contains("vence em 3 dias"), "{n}");
    assert_eq!(
        s.get(&app, "/api/subscription").await.ok()["tenant_status"],
        "trial"
    );

    // Atrasou: carência com agenda e clientes funcionando, vendas não.
    job(&pool, &s, due + Duration::days(1)).await;
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    assert_eq!(v["tenant_status"], "past_due");
    s.post(
        &app,
        "/api/clients",
        json!({"full_name":"Durante a carência"}),
    )
    .await
    .status(201);
    let r = s.post(&app, "/api/orders", json!({})).await;
    assert_eq!(r.status(402)["error"], "read_only");
    // Passou da carência: modo leitura (configurações continuam abertas).
    job(&pool, &s, due + Duration::days(16)).await;
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    assert_eq!(v["tenant_status"], "read_only");
    s.post(&app, "/api/clients", json!({"full_name":"Bloqueada"}))
        .await
        .status(402);
    s.get(&app, "/api/clients").await.ok();

    // Pagou: período avança e tudo volta.
    s.post(
        &app,
        &format!("/api/subscription/invoices/{invoice}/pay"),
        json!({"method":"xyz"}),
    )
    .await
    .status(400);
    let v = s
        .post(
            &app,
            &format!("/api/subscription/invoices/{invoice}/pay"),
            json!({"method":"pix"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["tenant_status"], "active");
    assert_eq!(v["subscription"]["status"], "active");
    assert_eq!(day(&v["subscription"]["current_period_start"]), due);
    assert_eq!(v["invoices"][0]["status"], "paid");
    s.post(
        &app,
        &format!("/api/subscription/invoices/{invoice}/pay"),
        json!({"method":"pix"}),
    )
    .await
    .status(409);
    s.post(&app, "/api/clients", json!({"full_name":"De volta"}))
        .await
        .status(201);

    // Rebaixar: não cabe a equipe no Solo; Equipe fica para a renovação.
    s.post(
        &app,
        "/api/team/professionals",
        json!({"display_name":"Ana"}),
    )
    .await
    .status(201);
    let r = s
        .put(&app, "/api/subscription/plan", json!({"plan":"solo"}))
        .await;
    r.status(409);
    let v = s
        .put(&app, "/api/subscription/plan", json!({"plan":"equipe"}))
        .await
        .ok()
        .clone();
    assert_eq!(v["subscription"]["plan"], "salao");
    assert_eq!(v["subscription"]["pending_plan"], "equipe");

    // Cancelar no meio do período pago: reembolso dos dias que faltam.
    sql(
        &pool,
        &s,
        "UPDATE subscriptions SET current_period_start = date_trunc('day', now() AT TIME ZONE 'America/Sao_Paulo') - interval '10 days',
                current_period_end = date_trunc('day', now() AT TIME ZONE 'America/Sao_Paulo') + interval '20 days'
           WHERE status <> 'cancelled';
         UPDATE subscription_invoices SET period_start = (now() AT TIME ZONE 'America/Sao_Paulo')::date - 10,
                period_end = (now() AT TIME ZONE 'America/Sao_Paulo')::date + 20",
    )
    .await;
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    let expected = p.salao * 19 / 30;
    assert_eq!(v["refund_preview_cents"], expected);
    let v = s
        .post(
            &app,
            "/api/subscription/cancel",
            json!({"reason":"Vou fechar o salão"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["subscription"]["status"], "cancelled");
    assert_eq!(v["subscription"]["refund_cents"], expected);
    assert_eq!(v["tenant_status"], "cancelled");
    assert_eq!(v["invoices"][0]["refunded_cents"], expected);
    s.post(&app, "/api/clients", json!({"full_name":"Depois"}))
        .await
        .status(402);
    s.post(
        &app,
        "/api/subscription/cancel",
        json!({"reason":"de novo"}),
    )
    .await
    .status(409);
    let audit = s
        .get(&app, "/api/audit?entity_type=subscription")
        .await
        .ok()
        .clone();
    assert!(audit.to_string().contains("subscription.cancelled"));

    // Reativar: primeira fatura vence hoje; sistema volta na hora.
    s.post(&app, "/api/subscription/reactivate", json!({"plan":"solo"}))
        .await
        .status(409);
    let v = s
        .post(
            &app,
            "/api/subscription/reactivate",
            json!({"plan":"equipe"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["tenant_status"], "active");
    assert_eq!(v["subscription"]["plan"], "equipe");
    let open: Vec<&Value> = v["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["status"] == "open")
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["amount_cents"], p.equipe);
    assert_eq!(open[0]["kind"], "reactivation");
    let first = open[0]["id"].as_str().unwrap().to_owned();
    s.post(&app, "/api/clients", json!({"full_name":"Reativada"}))
        .await
        .status(201);
    s.post(
        &app,
        &format!("/api/subscription/invoices/{first}/pay"),
        json!({"method":"card"}),
    )
    .await
    .ok();

    // Upgrade imediato com pró-rata (período inteiro pela frente = diferença cheia).
    let v = s
        .put(&app, "/api/subscription/plan", json!({"plan":"salao"}))
        .await
        .ok()
        .clone();
    assert_eq!(v["subscription"]["plan"], "salao");
    let up = v["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["status"] == "open")
        .unwrap()
        .clone();
    assert_eq!(up["kind"], "upgrade");
    assert_eq!(up["amount_cents"], p.salao - p.equipe);

    // Retorno do gateway.
    let hook = |token: &'static str, body: Value| {
        let app = &app;
        async move {
            app.hook(
                Method::POST,
                "/api/public/billing/webhook",
                body.to_string(),
                &[
                    ("x-webhook-token", token),
                    ("content-type", "application/json"),
                ],
            )
            .await
        }
    };
    let reference = format!("sim-{}", up["id"].as_str().unwrap());
    let (st, _) = hook(
        "errado-errado-errado",
        json!({"provider_ref": reference, "status":"paid"}),
    )
    .await;
    assert_eq!(st, 401);
    let (st, b) = hook(
        TOKEN,
        json!({"provider_ref": reference, "status":"paid", "method":"card"}),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(b["confirmed"], true);
    let (_, b) = hook(TOKEN, json!({"provider_ref": reference, "status":"paid"})).await;
    assert_eq!(b["confirmed"], false);
    let v = s.get(&app, "/api/subscription").await.ok().clone();
    assert!(
        v["invoices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["status"] != "open")
    );
}
