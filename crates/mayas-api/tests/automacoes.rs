//! Lembretes com 1 toque (MK-04), automações (MK-05) e central de
//! mensagens com reenvio por SMS e webhook de status (MK-06).

mod common;

use std::sync::Arc;

use common::*;
use hmac::{Hmac, Mac};
use mayas_api::integrations::messaging::{Messenger, SendFuture, SendOutcome, deliver_pending};
use serde_json::{Value, json};

const DOMAIN: &str = "mayascontrol.com.br";

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn week() -> Value {
    let day = json!([{"start":480,"end":1200}]);
    json!({"days":[day, day, day, day, day, day, day]})
}

/// WhatsApp falha de vez; SMS aceita com um id do provedor.
struct FlakyMessenger;
impl Messenger for FlakyMessenger {
    fn send<'a>(&'a self, channel: &'a str, _r: &'a str, _b: &'a str) -> SendFuture<'a> {
        Box::pin(async move {
            if channel == "whatsapp" {
                SendOutcome::Failed {
                    error: "Número sem WhatsApp".into(),
                    retry: false,
                }
            } else {
                SendOutcome::Sent(format!("sms-{}", uuid::Uuid::now_v7()))
            }
        })
    }
}

/// Aceita tudo com id do provedor (para o webhook de status).
struct OkMessenger;
impl Messenger for OkMessenger {
    fn send<'a>(&'a self, _c: &'a str, _r: &'a str, _b: &'a str) -> SendFuture<'a> {
        Box::pin(async { SendOutcome::Sent(format!("wamid.{}", uuid::Uuid::now_v7())) })
    }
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

async fn run(pool: &PgPool, s: &Session) -> u64 {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let n = mayas_api::jobs::run(&mut tx, DOMAIN, Some(10))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    n
}

async fn bodies(pool: &PgPool, s: &Session, kind: &str) -> Vec<String> {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    let v: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM outbound_messages WHERE kind = $1 AND resent_from IS NULL ORDER BY created_at",
    )
    .bind(kind)
    .fetch_all(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    v
}

fn token_after(body: &str, marker: &str) -> String {
    body.split(marker)
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn lembrete_com_link_e_automacoes(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("au-a").await;
    let pro = sid(s
        .post(
            &app,
            "/api/team/professionals",
            json!({"display_name":"Ana","schedule":week()}),
        )
        .await
        .status(201));
    let corte = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,
                   "post_care":"Evite chapinha por 2 dias."}),
        )
        .await
        .status(201));
    let bia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Beatriz Souza","phone":"(11) 98888-7777","birthday":"1990-01-01"}),
        )
        .await
        .status(201));
    let carla = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Carla Reis","phone":"(11) 97777-6666","birthday":"1991-01-01"}),
        )
        .await
        .status(201));
    // Aniversário das duas é hoje (horário do salão).
    sql(
        &pool,
        &s,
        "UPDATE clients SET birthday = make_date(1990, extract(month FROM (now() AT TIME ZONE 'America/Sao_Paulo'))::int,
                                                      extract(day FROM (now() AT TIME ZONE 'America/Sao_Paulo'))::int)",
    )
    .await;

    // Lista com os padrões: serviço ligadas, promocionais desligadas.
    let l = s.get(&app, "/api/automations").await.ok().clone();
    let list = l["automations"].as_array().unwrap();
    assert_eq!(list.len(), 10);
    let find = |k: &str| list.iter().find(|a| a["kind"] == k).unwrap().clone();
    assert_eq!(find("reminder")["enabled"], true);
    assert_eq!(find("birthday")["enabled"], false);
    assert_eq!(find("birthday")["promotional"], true);
    assert!(
        find("reminder")["preview"]
            .as_str()
            .unwrap()
            .contains("Beatriz")
    );
    assert_eq!(l["simulated"], true);

    // Validação do modelo e permissão.
    let bday = find("birthday");
    let r = s
        .put(
            &app,
            "/api/automations/birthday",
            json!({"enabled":true,"template":"Oi {nome}! {cupom}","send_hour":9,"version":bday["version"]}),
        )
        .await;
    assert!(r.status(400).to_string().contains("{cupom}"));
    let rec = app.member(&s, "reception", false).await;
    rec.put(
        &app,
        "/api/automations/birthday",
        json!({"enabled":true,"template":"Oi {nome}!","send_hour":9,"version":bday["version"]}),
    )
    .await
    .status(403);
    s.put(
        &app,
        "/api/automations/birthday",
        json!({"enabled":true,"template":"Parabéns, {nome}! Presente no {salao}: {link}","send_hour":9,"version":bday["version"]}),
    )
    .await
    .ok();
    let rem = find("reminder");
    s.put(
        &app,
        "/api/automations/reminder",
        json!({"enabled":true,"template":rem["template"],"offset_value":48,"version":rem["version"]}),
    )
    .await
    .ok();

    // Só a Beatriz deu consentimento de marketing.
    s.post(
        &app,
        &format!("/api/clients/{bia}/consents"),
        json!({"purpose":"marketing","granted":true}),
    )
    .await
    .status(204);

    // Horário da Beatriz daqui a 30 horas.
    let a = s
        .post(
            &app,
            "/api/agenda/appointments",
            json!({"client_id": bia, "items":[{"service_id":corte,"professional_id":pro,"date":"2030-01-07","start_min":600}]}),
        )
        .await
        .status(201)
        .clone();
    let appt = a["ids"][0].as_str().unwrap().to_owned();
    sql(
        &pool,
        &s,
        &format!(
            "UPDATE appointment_items SET starts_at = now() + interval '30 hours', ends_at = now() + interval '31 hours'
             WHERE appointment_id = '{appt}';
             UPDATE appointments SET created_at = now() - interval '1 hour' WHERE id = '{appt}'"
        ),
    )
    .await;

    // Rotina: lembrete + aniversário (só quem consentiu). Segunda vez, nada.
    assert_eq!(run(&pool, &s).await, 2);
    assert_eq!(run(&pool, &s).await, 0);
    let bd = bodies(&pool, &s, "birthday").await;
    assert_eq!(bd.len(), 1);
    assert!(bd[0].starts_with("Parabéns, Beatriz!"), "{}", bd[0]);
    assert!(bd[0].contains("/s/au-a"), "{}", bd[0]);
    let _ = carla;
    let rb = bodies(&pool, &s, "reminder").await;
    assert_eq!(rb.len(), 1);
    assert!(rb[0].contains("Corte com Ana"), "{}", rb[0]);
    let token = token_after(&rb[0], "/horario/");

    // Link do lembrete: ver, confirmar, pedir para remarcar, cancelar.
    let p = app
        .call(
            axum::http::Method::GET,
            &format!("/api/public/appointment/{token}"),
            None,
            None,
        )
        .await
        .ok()
        .clone();
    assert_eq!(p["client_first_name"], "Beatriz");
    assert_eq!(p["can_confirm"], true);
    assert_eq!(p["can_cancel"], true);
    let act = |action: &'static str| {
        let app = &app;
        let token = token.clone();
        async move {
            app.call(
                axum::http::Method::POST,
                &format!("/api/public/appointment/{token}"),
                None,
                Some(json!({ "action": action })),
            )
            .await
        }
    };
    assert_eq!(act("confirm").await.ok()["status"], "confirmed");
    assert_eq!(act("confirm").await.ok()["status"], "confirmed");
    assert_eq!(act("reschedule").await.ok()["reschedule_requested"], true);
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(n.to_string().contains("quer remarcar"), "{n}");
    assert_eq!(act("cancel").await.ok()["status"], "cancelled");
    act("confirm").await.status(409);
    act("x").await.status(400);
    let au = s
        .get(&app, "/api/audit?entity_type=appointment")
        .await
        .ok()
        .clone();
    assert!(au.to_string().contains("\"via\":\"link\""), "{au}");
    app.call(
        axum::http::Method::GET,
        "/api/public/appointment/token-falso",
        None,
        None,
    )
    .await
    .status(404);

    // Cuidados: comanda faturada com serviço que tem texto de cuidados.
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
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let o = s
        .post(
            &app,
            "/api/orders",
            json!({"client_id": bia, "items":[{"kind":"service","service_id":corte,"professional_id":pro}]}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        &app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments":[{"kind":"method","method_id":cash,"amount_cents":10000}]}),
    )
    .await
    .ok();
    sql(
        &pool,
        &s,
        "UPDATE orders SET billed_at = now() - interval '1 day' WHERE status = 'billed'",
    )
    .await;
    // Cuidados (dia seguinte) e pedido de avaliação (sem recibo enviado).
    assert_eq!(run(&pool, &s).await, 2);
    let care = bodies(&pool, &s, "care").await;
    assert!(care[0].contains("Evite chapinha"), "{}", care[0]);
    let review = bodies(&pool, &s, "review").await;
    let rt = token_after(&review[0], "/avaliar/");
    app.call(
        axum::http::Method::GET,
        &format!("/api/public/review/{rt}"),
        None,
        None,
    )
    .await
    .ok();
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn central_de_mensagens_reenvio_e_webhook(pool: PgPool) {
    let secret = "segredo-do-app-meta";
    let app = TestApp::with_config(
        pool.clone(),
        mayas_api::ApiConfig {
            cookie_secure: false,
            whatsapp_app_secret: Some(secret.into()),
            whatsapp_verify_token: Some("verifica-123".into()),
            ..mayas_api::ApiConfig::default()
        },
    );
    let s = app.signup("au-b").await;
    let bia = sid(s
        .post(
            &app,
            "/api/clients",
            json!({"full_name":"Beatriz","phone":"(11) 98888-7777"}),
        )
        .await
        .status(201));
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let enqueue = |body: &'static str| {
        let pool = pool.clone();
        let bia = bia.clone();
        async move {
            let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
                .await
                .unwrap();
            mayas_db::repo::agenda::enqueue_message(
                &mut tx,
                "whatsapp",
                "+5511988887777",
                Some(bia.parse().unwrap()),
                "birthday",
                body,
                None,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }
    };

    // WhatsApp falha de vez → reenvio automático por SMS e alerta ao dono.
    enqueue("Feliz aniversário!").await;
    let flaky: Arc<dyn Messenger> = Arc::new(FlakyMessenger);
    deliver_pending(&pool, &flaky).await.unwrap();
    deliver_pending(&pool, &flaky).await.unwrap();
    let c = s.get(&app, "/api/messages").await.ok().clone();
    assert_eq!(c["health"]["failed"], 1);
    assert_eq!(c["health"]["sent"], 1);
    assert_eq!(c["sms_fallback"], true);
    let items = c["items"].as_array().unwrap();
    let failed = items.iter().find(|m| m["status"] == "failed").unwrap();
    assert!(failed["resent_at"].is_string());
    let sms = items.iter().find(|m| m["channel"] == "sms").unwrap();
    assert_eq!(sms["resent_from"], failed["id"]);
    assert_eq!(c["failures_by_kind"].as_array().unwrap().len(), 0);
    let n = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(n.to_string().contains("não foi entregue"), "{n}");
    // Já reenviada: não reenvia de novo.
    s.post(
        &app,
        &format!("/api/messages/{}/resend", sid(failed)),
        json!({"channel":"sms"}),
    )
    .await
    .status(409);

    // Sem reenvio automático: a falha fica para reenviar à mão.
    s.put(
        &app,
        "/api/messages/settings",
        json!({"sms_fallback": false}),
    )
    .await
    .ok();
    enqueue("Saudade de você!").await;
    deliver_pending(&pool, &flaky).await.unwrap();
    let c = s
        .get(&app, "/api/messages?status=failed")
        .await
        .ok()
        .clone();
    let pending = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["resent_at"].is_null())
        .unwrap()
        .clone();
    assert_eq!(c["failures_by_kind"][0]["kind"], "birthday");
    let rec = app.member(&s, "reception", false).await;
    rec.post(
        &app,
        &format!("/api/messages/{}/resend", sid(&pending)),
        json!({"channel":"sms"}),
    )
    .await
    .status(403);
    let r = s
        .post(
            &app,
            &format!("/api/messages/{}/resend", sid(&pending)),
            json!({"channel":"sms"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(r["channel"], "sms");
    assert_eq!(r["status"], "queued");

    // Webhook da Meta: entregue e lida; nunca volta; assinatura obrigatória.
    enqueue("Lembrete").await;
    let ok: Arc<dyn Messenger> = Arc::new(OkMessenger);
    deliver_pending(&pool, &ok).await.unwrap();
    let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
        .await
        .unwrap();
    let wamid: String =
        sqlx::query_scalar("SELECT provider_id FROM outbound_messages WHERE body = 'Lembrete'")
            .fetch_one(tx.conn())
            .await
            .unwrap();
    tx.commit().await.unwrap();
    let hook = |status: &str| {
        let body = json!({"object":"whatsapp_business_account","entry":[{"changes":[{"value":{
            "statuses":[{"id": wamid, "status": status}]}}]}]})
        .to_string();
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body.as_bytes());
        (
            body,
            format!("sha256={}", hex::encode(mac.finalize().into_bytes())),
        )
    };
    for (st, applied) in [("delivered", 1), ("read", 1), ("delivered", 0)] {
        let (body, sig) = hook(st);
        let r = app
            .hook(
                axum::http::Method::POST,
                "/api/public/messages/whatsapp",
                body,
                &[("x-hub-signature-256", &sig)],
            )
            .await;
        assert_eq!(r.1["applied"], applied, "{st}: {}", r.1);
    }
    let (body, _) = hook("failed");
    let r = app
        .hook(
            axum::http::Method::POST,
            "/api/public/messages/whatsapp",
            body,
            &[("x-hub-signature-256", "sha256=00")],
        )
        .await;
    assert_eq!(r.0, 401);
    let c = s.get(&app, "/api/messages").await.ok().clone();
    let m = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["body"] == "Lembrete")
        .unwrap()
        .clone();
    assert_eq!(m["status"], "read");
    assert!(m["read_at"].is_string() && m["delivered_at"].is_string());
    // Verificação da URL pela Meta.
    let v = app
        .hook(
            axum::http::Method::GET,
            "/api/public/messages/whatsapp?hub.mode=subscribe&hub.verify_token=verifica-123&hub.challenge=42",
            String::new(),
            &[],
        )
        .await;
    assert_eq!(v.0, 200);
    let v = app
        .hook(
            axum::http::Method::GET,
            "/api/public/messages/whatsapp?hub.mode=subscribe&hub.verify_token=errado&hub.challenge=42",
            String::new(),
            &[],
        )
        .await;
    assert_eq!(v.0, 403);
}
