//! Comissões V1.5: metas com bônus e anéis de progresso (CO-08) e
//! contrato de parceria da Lei 13.352/2016 (CO-09).

mod common;

use axum::http::Method;
use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

async fn today(app: &TestApp, s: &Session) -> time::Date {
    let o = s.get(app, "/api/finance/summary").await.ok().clone();
    time::Date::parse(
        o["today"].as_str().unwrap(),
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap()
}

fn month(d: time::Date) -> String {
    format!("{:04}-{:02}", d.year(), u8::from(d.month()))
}

async fn sql(pool: &PgPool, s: &Session, q: &str) -> Result<(), sqlx::Error> {
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.into())
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(q.to_owned()))
        .execute(tx.conn())
        .await?;
    tx.commit().await.unwrap();
    Ok(())
}

async fn pro(app: &TestApp, s: &Session, name: &str) -> String {
    sid(s
        .post(
            app,
            "/api/team/professionals",
            json!({"display_name": name, "phone": "(11) 91234-5678", "document": "529.982.247-25"}),
        )
        .await
        .status(201))
}

async fn bill(app: &TestApp, s: &Session, svc: &str, pro: &str, cash: &str) -> String {
    let o = s
        .post(
            app,
            "/api/orders",
            json!({"items": [{"kind":"service","service_id": svc, "professional_id": pro}]}),
        )
        .await
        .status(201)
        .clone();
    s.post(
        app,
        &format!("/api/orders/{}/bill", sid(&o)),
        json!({"payments":[{"kind":"method","method_id": cash,"amount_cents": 10000}]}),
    )
    .await
    .ok();
    sid(&o)
}

async fn cash_method(app: &TestApp, s: &Session) -> String {
    let m = s
        .get(app, "/api/finance/payment-methods")
        .await
        .ok()
        .clone();
    sid(m
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "cash")
        .unwrap())
}

fn goal<'a>(r: &'a Value, metric: &str) -> &'a Value {
    r["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["metric"] == metric)
        .unwrap()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn metas_com_progresso_e_bonus(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("meta-a").await;
    let ana = pro(&app, &s, "Ana Lima").await;
    let bia = pro(&app, &s, "Bia Reis").await;
    let svc = sid(s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Corte","duration_min":60,"price_cents":10000,"commission_bp":4000}),
        )
        .await
        .status(201));
    let cash = cash_method(&app, &s).await;
    let t = today(&app, &s).await;
    let cur = month(t);

    // Validações.
    let base = json!({"professional_ids":[ana],"metric":"revenue","month":cur,"target":20000,"bonus_cents":5000});
    let mut bad = base.clone();
    bad["metric"] = json!("xyz");
    s.post(&app, "/api/goals", bad).await.status(400);
    let mut bad = base.clone();
    bad["target"] = json!(0);
    s.post(&app, "/api/goals", bad).await.status(400);
    let mut bad = base.clone();
    bad["month"] = json!("2020-01");
    s.post(&app, "/api/goals", bad).await.status(400);

    let created = s
        .post(&app, "/api/goals", base.clone())
        .await
        .status(201)
        .clone();
    let g_rev = sid(&created[0]);
    // Repetida para a mesma profissional e métrica: regra.
    assert!(
        s.post(&app, "/api/goals", base.clone()).await.status(409)["message"]
            .as_str()
            .unwrap()
            .contains("já tem meta")
    );
    // A mesma meta de serviços para as duas de uma vez.
    let two = s
        .post(
            &app,
            "/api/goals",
            json!({"professional_ids":[ana, bia],"metric":"services","month":cur,"target":3}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(two.as_array().unwrap().len(), 2);

    bill(&app, &s, &svc, &ana, &cash).await;
    let r = s
        .get(&app, &format!("/api/goals?month={cur}"))
        .await
        .ok()
        .clone();
    assert_eq!(r["goals"].as_array().unwrap().len(), 3);
    let rev = goal(&r, "revenue");
    assert_eq!(rev["value"], 10000);
    assert_eq!(rev["progress_bp"], 5000);
    assert_eq!(rev["reached"], false);
    assert_eq!(rev["is_money"], true);
    assert!(rev["pace"]["projected"].as_i64().unwrap() >= 10000);
    s.post(&app, &format!("/api/goals/{g_rev}/bonus"), json!({}))
        .await
        .status(409);

    // Profissional só vê as próprias metas e não cria.
    let p = app.member(&s, "professional", true).await;
    assert_eq!(
        p.get(&app, "/api/goals").await.ok()["goals"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    p.get(&app, &format!("/api/goals?professional_id={ana}"))
        .await
        .status(403);
    p.post(&app, "/api/goals", base.clone()).await.status(403);
    // Contador vê tudo, mas não mexe.
    let acc = app.member(&s, "accountant", false).await;
    assert_eq!(
        acc.get(&app, "/api/goals").await.ok()["goals"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    acc.put(
        &app,
        &format!("/api/goals/{g_rev}"),
        json!({"target": 1, "version": 1}),
    )
    .await
    .status(403);

    // Bate a meta: a rotina marca e avisa uma vez só.
    bill(&app, &s, &svc, &ana, &cash).await;
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let run = || async {
        let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
            .await
            .unwrap();
        let n = mayas_api::jobs::goals(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
        n
    };
    assert_eq!(run().await, 1);
    assert_eq!(run().await, 0);
    let notes = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        notes
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["title"] == "Ana Lima bateu a meta de faturamento")
    );
    let r = s.get(&app, "/api/goals").await.ok().clone();
    let rev = goal(&r, "revenue");
    assert_eq!(rev["reached"], true);
    assert!(rev["reached_at"].is_string());
    assert_eq!(rev["progress_bp"], 10000);

    // Bônus na mão: vira bonificação pendente nas comissões.
    let g = s
        .post(&app, &format!("/api/goals/{g_rev}/bonus"), json!({}))
        .await
        .ok()
        .clone();
    assert!(g["bonus_entry_id"].is_string());
    s.post(&app, &format!("/api/goals/{g_rev}/bonus"), json!({}))
        .await
        .status(409);
    let lines = s
        .get(
            &app,
            &format!("/api/commissions/lines?professional_id={ana}"),
        )
        .await
        .ok()
        .clone();
    let b = lines
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == "bonus")
        .unwrap();
    assert_eq!(b["amount_cents"], 5000);
    assert!(
        b["notes"]
            .as_str()
            .unwrap()
            .starts_with("Meta de faturamento de")
    );
    // Depois do bônus a meta fica travada.
    s.put(
        &app,
        &format!("/api/goals/{g_rev}"),
        json!({"target": 1, "bonus_cents": 0, "version": g["version"]}),
    )
    .await
    .status(409);
    s.delete(&app, &format!("/api/goals/{g_rev}"))
        .await
        .status(409);

    // Editar e excluir uma sem bônus; versão velha dá conflito.
    let gs = sid(goal(&r, "services"));
    let v = goal(&r, "services")["version"].clone();
    let up = s
        .put(
            &app,
            &format!("/api/goals/{gs}"),
            json!({"target": 2, "bonus_cents": 1000, "version": v}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(up["target"], 2);
    s.put(
        &app,
        &format!("/api/goals/{gs}"),
        json!({"target": 4, "version": v}),
    )
    .await
    .status(409);

    // Repetir no mês seguinte.
    let next = month(t + time::Duration::days(32));
    let c = s
        .post(&app, "/api/goals/copy", json!({"from": cur, "to": next}))
        .await
        .ok()
        .clone();
    assert_eq!(c["created"], 3);
    let c = s
        .post(&app, "/api/goals/copy", json!({"from": cur, "to": next}))
        .await
        .ok()
        .clone();
    assert_eq!(
        (c["created"].as_i64(), c["skipped"].as_i64()),
        (Some(0), Some(3))
    );

    // Mês anterior encerrado: a rotina lança o bônus sozinha.
    let first = t.replace_day(1).unwrap();
    let prev = first - time::Duration::days(1);
    let prev_first = prev.replace_day(1).unwrap();
    let o = bill(&app, &s, &svc, &bia, &cash).await;
    sql(
        &pool,
        &s,
        &format!(
            "UPDATE orders SET billed_at = '{prev} 15:00:00-03' WHERE id = '{o}';
         INSERT INTO goals (tenant_id, id, professional_id, metric, month, target, bonus_cents)
         VALUES ('{tenant}', gen_random_uuid(), '{bia}', 'services', '{prev_first}', 1, 7000);"
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        run().await,
        3,
        "marca as metas (serviços da Ana no mês e da Bia no anterior) e lança o bônus"
    );
    let lines = s
        .get(
            &app,
            &format!("/api/commissions/lines?professional_id={bia}"),
        )
        .await
        .ok()
        .clone();
    let b = lines
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == "bonus")
        .unwrap();
    assert_eq!(b["amount_cents"], 7000);
    assert_eq!(b["competence_on"], prev.to_string());
    assert_eq!(run().await, 0);
    let audit = s
        .get(&app, "/api/audit?action=goals.bonus_launched")
        .await
        .ok()
        .clone();
    assert!(audit.to_string().contains("goals.bonus_launched"));
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn contrato_de_parceria(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let s = app.signup("parc-a").await;
    sql(&pool, &s, r#"UPDATE tenants SET legal_name = 'Studio Lírio Ltda', document = '11222333000181',
        address = '{"street":"Rua das Flores","number":"10","district":"Centro","city":"São Paulo","state":"SP","cep":"01001-000"}'"#)
        .await
        .unwrap();
    let ana = pro(&app, &s, "Ana Lima").await;
    let t = today(&app, &s).await;

    let sug = s
        .get(
            &app,
            &format!("/api/partner-contracts/suggest?professional_id={ana}"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(sug["salon_name"], "Studio Lírio Ltda");
    assert_eq!(sug["professional_name"], "Ana Lima");
    assert_eq!(sug["salon_share_bp"], 4000);
    assert_eq!(sug["starts_on"], t.to_string());
    assert!(
        sug["salon_address"]
            .as_str()
            .unwrap()
            .contains("São Paulo/SP")
    );

    // Rascunho sem endereço: salva, mas não envia.
    let mut data = sug.clone();
    data["activities"] = json!("corte, escova e coloração");
    let mut bad = data.clone();
    bad["salon_share_bp"] = json!(0);
    s.post(
        &app,
        "/api/partner-contracts",
        json!({"professional_id": ana, "data": bad}),
    )
    .await
    .status(400);
    let c = s
        .post(
            &app,
            "/api/partner-contracts",
            json!({"professional_id": ana, "data": data}),
        )
        .await
        .status(201)
        .clone();
    let id = sid(&c);
    assert_eq!(c["status"], "draft");
    assert_eq!(c["state"], "draft");
    assert_eq!(c["number"], 1);
    let d = s
        .get(&app, &format!("/api/partner-contracts/{id}"))
        .await
        .ok()
        .clone();
    assert_eq!(d["problem"]["field"], "professional_address");
    assert!(
        d["body"]
            .as_str()
            .unwrap()
            .contains("40% do valor de cada serviço")
    );
    assert_eq!(
        s.post(
            &app,
            &format!("/api/partner-contracts/{id}/send"),
            json!({})
        )
        .await
        .status(400)["field"],
        "professional_address"
    );

    data["professional_address"] = json!("Rua B, 200 – São Paulo/SP");
    data["notice_days"] = json!(10);
    s.put(
        &app,
        &format!("/api/partner-contracts/{id}"),
        json!({"data": data, "version": c["version"]}),
    )
    .await
    .ok();
    assert_eq!(
        s.post(
            &app,
            &format!("/api/partner-contracts/{id}/send"),
            json!({})
        )
        .await
        .status(400)["field"],
        "notice_days"
    );
    data["notice_days"] = json!(30);
    let v = s
        .get(&app, &format!("/api/partner-contracts/{id}"))
        .await
        .ok()["contract"]["version"]
        .clone();
    s.put(
        &app,
        &format!("/api/partner-contracts/{id}"),
        json!({"data": data, "version": v}),
    )
    .await
    .ok();
    s.put(
        &app,
        &format!("/api/partner-contracts/{id}"),
        json!({"data": data, "version": v}),
    )
    .await
    .status(409);

    // Profissional sem ver todos da equipe não mexe.
    let rec = app.member(&s, "reception", false).await;
    rec.get(&app, "/api/partner-contracts").await.status(403);
    rec.post(
        &app,
        &format!("/api/partner-contracts/{id}/send"),
        json!({}),
    )
    .await
    .status(403);

    let sent = s
        .post(
            &app,
            &format!("/api/partner-contracts/{id}/send"),
            json!({}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(sent["queued"], true);
    assert_eq!(sent["contract"]["status"], "sent");
    let hash = sent["contract"]["body_hash"].as_str().unwrap().to_owned();
    assert_eq!(hash.len(), 64);
    let url = sent["url"].as_str().unwrap();
    let token = url.rsplit('/').next().unwrap();
    // Enviado não muda, nem pelo banco.
    s.put(
        &app,
        &format!("/api/partner-contracts/{id}"),
        json!({"data": data, "version": sent["contract"]["version"]}),
    )
    .await
    .status(409);
    assert!(
        sql(
            &pool,
            &s,
            &format!("UPDATE partner_contracts SET body = 'outro' WHERE id = '{id}'")
        )
        .await
        .is_err()
    );
    s.post(
        &app,
        &format!("/api/partner-contracts/{id}/send"),
        json!({}),
    )
    .await
    .status(409);

    // Segundo contrato no mesmo período não sai.
    let c2 = s
        .post(
            &app,
            "/api/partner-contracts",
            json!({"professional_id": ana, "data": data}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(c2["number"], 2);
    assert!(
        s.post(
            &app,
            &format!("/api/partner-contracts/{}/send", sid(&c2)),
            json!({})
        )
        .await
        .status(409)["message"]
            .as_str()
            .unwrap()
            .contains("nº 1")
    );
    s.post(
        &app,
        &format!("/api/partner-contracts/{}/terminate", sid(&c2)),
        json!({"on": t.to_string(), "reason": "Rascunho feito em duplicidade"}),
    )
    .await
    .ok();

    // Página pública e assinatura.
    let pub_url = format!("/api/public/partner-contract/{token}");
    let v = app
        .call(Method::GET, &pub_url, None, None)
        .await
        .ok()
        .clone();
    assert_eq!(v["status"], "sent");
    assert_eq!(v["body_hash"], hash.as_str());
    assert!(v["body"].as_str().unwrap().contains("Lei nº 13.352/2016"));
    let sig = "M10 10 L20 20 L30 15 L40 25 Q50 30 60 20";
    app.call(
        Method::POST,
        &format!("{pub_url}/sign"),
        None,
        Some(json!({"name":"A","signature":sig})),
    )
    .await
    .status(400);
    let v = app
        .call(
            Method::POST,
            &format!("{pub_url}/sign"),
            None,
            Some(json!({"name":"Ana Lima","signature":sig})),
        )
        .await
        .ok()
        .clone();
    assert_eq!(v["status"], "signed");
    assert_eq!(v["signer_name"], "Ana Lima");
    app.call(
        Method::POST,
        &format!("{pub_url}/sign"),
        None,
        Some(json!({"name":"Ana Lima","signature":sig})),
    )
    .await
    .status(409);
    let p = s
        .get(&app, &format!("/api/team/professionals/{ana}"))
        .await
        .ok()
        .clone();
    assert_eq!(p["is_partner"], true);
    let l = s
        .get(
            &app,
            &format!("/api/partner-contracts?professional_id={ana}"),
        )
        .await
        .ok()
        .clone();
    let first = l
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id.as_str())
        .unwrap();
    assert_eq!(first["state"], "active");
    assert!(first["signature_svg"].is_string());
    app.call(Method::GET, "/api/public/partner-contract/xyz", None, None)
        .await
        .status(404);

    // Renovação: novo rascunho a partir do dia seguinte ao fim.
    let end = time::Date::parse(
        first["ends_on"].as_str().unwrap(),
        &time::format_description::well_known::Iso8601::DATE,
    )
    .unwrap();
    let r = s
        .post(
            &app,
            &format!("/api/partner-contracts/{id}/renew"),
            json!({}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(r["starts_on"], (end + time::Duration::days(1)).to_string());
    assert_eq!(r["renewed_from"], id.as_str());
    s.post(
        &app,
        &format!("/api/partner-contracts/{id}/renew"),
        json!({}),
    )
    .await
    .status(409);

    // Aviso de vencimento (30 dias antes), uma vez; a renovação em andamento cala o aviso.
    let soon = t + time::Duration::days(10);
    sql(
        &pool,
        &s,
        &format!("UPDATE partner_contracts SET ends_on = '{soon}' WHERE id = '{id}'"),
    )
    .await
    .unwrap();
    let tenant: uuid::Uuid = s.tenant_id.parse().unwrap();
    let warn = || async {
        let mut tx = mayas_db::TenantTx::begin(&pool, tenant.into())
            .await
            .unwrap();
        let n = mayas_api::jobs::contracts_expiring(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
        n
    };
    assert_eq!(warn().await, 0, "já tem renovação");
    s.post(
        &app,
        &format!("/api/partner-contracts/{}/terminate", sid(&r)),
        json!({"on": t.to_string(), "reason": "Renovação não vai acontecer"}),
    )
    .await
    .ok();
    assert_eq!(warn().await, 1);
    assert_eq!(warn().await, 0);
    let notes = s.get(&app, "/api/me/notifications").await.ok().clone();
    assert!(
        notes
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["title"] == "Contrato de parceria de Ana Lima vence em 10 dias")
    );
    let l = s
        .get(
            &app,
            &format!("/api/partner-contracts?professional_id={ana}"),
        )
        .await
        .ok()
        .clone();
    assert_eq!(
        l.as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == id.as_str())
            .unwrap()["state"],
        "expiring"
    );

    // A parceira vê o próprio contrato no app; quem não é dela, não.
    let me = app.member(&s, "professional", true).await;
    assert_eq!(
        me.get(&app, "/api/partner-contracts")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    me.get(&app, &format!("/api/partner-contracts/{id}"))
        .await
        .status(404);
    me.get(
        &app,
        &format!("/api/partner-contracts?professional_id={ana}"),
    )
    .await
    .status(403);

    // Rescisão: motivo e data obrigatórios.
    s.post(
        &app,
        &format!("/api/partner-contracts/{id}/terminate"),
        json!({"on": t.to_string(), "reason": "curto"}),
    )
    .await
    .status(400);
    s.post(&app, &format!("/api/partner-contracts/{id}/terminate"), json!({"on": (t - time::Duration::days(5)).to_string(), "reason": "Fim da parceria por acordo"})).await.status(400);
    let x = s
        .post(
            &app,
            &format!("/api/partner-contracts/{id}/terminate"),
            json!({"on": t.to_string(), "reason": "Fim da parceria por acordo entre as partes"}),
        )
        .await
        .ok()
        .clone();
    assert_eq!(x["state"], "terminated");
    assert_eq!(
        s.get(&app, &format!("/api/team/professionals/{ana}"))
            .await
            .ok()["is_partner"],
        false
    );
    s.post(
        &app,
        &format!("/api/partner-contracts/{id}/terminate"),
        json!({"on": t.to_string(), "reason": "Fim da parceria por acordo entre as partes"}),
    )
    .await
    .status(409);
    let audit = s
        .get(&app, "/api/audit?entity=partner_contract")
        .await
        .ok()
        .to_string();
    for a in [
        "partner_contract.sent",
        "partner_contract.signed",
        "partner_contract.terminated",
        "partner_contract.renewed",
    ] {
        assert!(audit.contains(a), "{a}");
    }
}
