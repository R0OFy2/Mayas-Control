//! Catálogo (SV-01 a SV-08): serviços, produtos, personalização por
//! profissional, consumo fracionado, fiscal, massa e importação.

mod common;

use common::*;
use serde_json::{Value, json};

fn sid(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn servico_completo_com_produtos_e_margem(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cat-a").await;

    let cats = s
        .post(
            &app,
            "/api/catalog/categories",
            json!({"kind":"service","name":"Cabelo"}),
        )
        .await;
    let cabelo = sid(&cats.status(201)[0]);
    s.post(
        &app,
        "/api/catalog/categories",
        json!({"kind":"service","name":"cabelo"}),
    )
    .await
    .status(400);

    let tinta = s
        .post(
            &app,
            "/api/catalog/products",
            json!({
                "name":"Tinta 7.1", "brand_name":"Marca X", "measure":"g", "content_milli":60000,
                "cost_cents":3000, "sale_price_cents":0, "sellable":false, "for_use":true,
                "barcode":"7891000315507", "fiscal":{"ncm":"3305.90.00","cfop":"5102"}
            }),
        )
        .await;
    let tinta = tinta.status(201).clone();
    assert_eq!(tinta["brand_name"], "Marca X");
    let ox = s.post(&app, "/api/catalog/products", json!({
        "name":"Oxidante 20 vol", "measure":"ml", "content_milli":900000, "cost_cents":2590, "for_use":true
    })).await.status(201).clone();

    // Validações.
    let r = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"X","duration_min":32}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "duration_min");
    let r = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"X","duration_min":30,"processing_min":40}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "processing_min");
    let r = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"X","fiscal":{"service_code":"601"}}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "service_code");
    let r = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"X","price_type":"barato"}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "price_type");

    let d = s.post(&app, "/api/catalog/services", json!({
        "name":"Coloração raiz", "category_id": cabelo, "price_type":"from", "price_cents":20000,
        "additional_cost_cents":1000, "duration_min":90, "processing_min":35, "processing_offset_min":20,
        "commission_kind":"percent", "commission_bp":4000, "commission_deducts_cost":true,
        "bookable_online":true, "pre_care":"Não lavar o cabelo no dia", "post_care":"Shampoo sem sulfato",
        "return_days":30, "return_message":"Hora de retocar a raiz!",
        "fiscal":{"service_code":"06.01","approx_tax_bp":1345},
        "products":[{"product_id": tinta["id"], "qty_milli":45000},{"product_id": ox["id"], "qty_milli":90000}]
    })).await;
    let d = d.status(201).clone();
    assert_eq!(d["public_price"], "a partir de R$ 200,00");
    assert_eq!(d["products_cost_cents"], 2250 + 259);
    assert_eq!(d["products"].as_array().unwrap().len(), 2);
    let id = sid(&d);

    // Margem com taxa de cartão simulada de 3%.
    let m = s
        .get(&app, &format!("/api/catalog/services/{id}?fee_bp=300"))
        .await;
    let full = m.ok().clone();
    let m = full["margin"].clone();
    // Preço mínimo sugerido para 30% de margem (SV-07): custos 3509, comissão
    // 40% sobre o preço menos custos, taxa 3% -> 3509 * 0,6 / 0,27 ≈ 7798.
    let min = full["min_price_cents"].as_i64().unwrap();
    assert!((7798..=7800).contains(&min), "{min}");
    assert_eq!(full["target_margin_bp"], 3000);
    let r = s
        .get(
            &app,
            &format!("/api/catalog/services/{id}?fee_bp=300&target_bp=5000"),
        )
        .await
        .ok()
        .clone();
    assert!(r["min_price_cents"].as_i64().unwrap() > min);
    // base comissão = 20000 - 2509 - 1000 = 16491 -> 40% = 6596
    assert_eq!(m["commission_cents"], 6596);
    assert_eq!(m["fee_cents"], 600);
    assert_eq!(m["margin_cents"], 20000 - 2509 - 1000 - 6596 - 600);

    // Produto consumido não pode ser excluído.
    s.delete(&app, &format!("/api/catalog/products/{}", sid(&tinta)))
        .await
        .status(409);

    // Personalização por profissional (SV-02).
    let pro = s.me["professional_id"].as_str().unwrap().to_owned();
    let u = s.put(&app, &format!("/api/catalog/services/{id}"), json!({
        "name":"Coloração raiz", "category_id": cabelo, "price_type":"from", "price_cents":20000,
        "duration_min":90, "commission_bp":4000, "bookable_online":true, "version": d["version"],
        "professionals":[{"professional_id": pro, "enabled": true, "price_cents": 25000, "duration_min": 120, "bookable_online": false}]
    })).await;
    let u = u.ok().clone();
    let p = &u["professionals"][0];
    assert_eq!(p["effective"]["price_cents"], 25000);
    assert_eq!(p["effective"]["duration_min"], 120);
    assert_eq!(p["effective"]["bookable_online"], false);
    // Produtos ficaram como estavam (campo ausente não apaga).
    assert_eq!(u["products"].as_array().unwrap().len(), 2);

    // Versão velha é recusada.
    s.put(
        &app,
        &format!("/api/catalog/services/{id}"),
        json!({"name":"Outro","version": d["version"]}),
    )
    .await
    .status(409);

    // Auditoria.
    let log = s.get(&app, "/api/audit?entity_type=service").await;
    assert!(
        log.ok()
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "catalog.service_updated")
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn profissional_ve_catalogo_sem_custos_e_nao_edita(pool: PgPool) {
    let app = TestApp::new(pool);
    let owner = app.signup("cat-b").await;
    let pro = app.member(&owner, "professional", true).await;
    let d = owner.post(&app, "/api/catalog/services", json!({
        "name":"Corte", "price_cents":8000, "additional_cost_cents":500, "commission_bp":5000, "duration_min":45
    })).await.status(201).clone();

    let list = pro.get(&app, "/api/catalog/services").await;
    let c = &list.ok()[0];
    assert_eq!(c["price_cents"], 8000);
    assert_eq!(c["commission_bp"], 0);
    assert_eq!(c["additional_cost_cents"], 0);
    let det = pro
        .get(&app, &format!("/api/catalog/services/{}", sid(&d)))
        .await;
    let det = det.ok().clone();
    assert!(det["margin"].is_null());
    assert!(
        det["min_price_cents"].is_null(),
        "preço mínimo revela custo"
    );

    pro.post(&app, "/api/catalog/services", json!({"name":"Novo"}))
        .await
        .status(403);
    pro.put(
        &app,
        &format!("/api/catalog/services/{}", sid(&d)),
        json!({"name":"X"}),
    )
    .await
    .status(403);
    pro.delete(&app, &format!("/api/catalog/services/{}", sid(&d)))
        .await
        .status(403);
    pro.post(
        &app,
        "/api/catalog/services/bulk",
        json!({"ids":[d["id"]], "active": false}),
    )
    .await
    .status(403);

    // Outro salão não vê nada.
    let other = app.signup("cat-b2").await;
    assert!(
        other
            .get(&app, "/api/catalog/services")
            .await
            .ok()
            .as_array()
            .unwrap()
            .is_empty()
    );
    other
        .get(&app, &format!("/api/catalog/services/{}", sid(&d)))
        .await
        .status(404);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn produto_valida_codigos_e_unidades(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cat-c").await;
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","barcode":"7891000315508","sellable":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "barcode");
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","measure":"kg","sellable":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "measure");
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","sellable":false,"for_use":false}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "sellable");
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Luva","measure":"un","content_milli":1500,"for_use":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "content_milli");
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Shampoo","fiscal":{"ncm":"123"},"sellable":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "ncm");

    s.post(&app, "/api/catalog/products", json!({"name":"Shampoo 300 ml","barcode":"7891000315507","sellable":true,
        "sale_price_cents":5990,"cost_cents":2500,"professional_price_cents":3500,"min_stock_milli":3000})).await.status(201);
    let r = s
        .post(
            &app,
            "/api/catalog/products",
            json!({"name":"Outro","barcode":"7891000315507","sellable":true}),
        )
        .await;
    assert_eq!(r.status(400)["field"], "barcode");

    // Busca pelo código de barras.
    let found = s.get(&app, "/api/catalog/products?q=7891000315507").await;
    assert_eq!(found.ok()[0]["name"], "Shampoo 300 ml");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn edicao_em_massa_reajusta_e_recategoriza(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cat-d").await;
    let unhas = sid(&s
        .post(
            &app,
            "/api/catalog/categories",
            json!({"kind":"service","name":"Unhas"}),
        )
        .await
        .status(201)[0]);
    let a = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Mão","price_cents":3990}),
        )
        .await
        .status(201)
        .clone();
    let b = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Pé","price_cents":4490}),
        )
        .await
        .status(201)
        .clone();
    let r = s.post(&app, "/api/catalog/services/bulk", json!({
        "ids":[a["id"], b["id"]], "category_id": unhas, "price_change_bp": 1000, "round_to_cents": 100, "commission_bp": 3500
    })).await;
    assert_eq!(r.ok()["updated"], 2);
    let list = s.get(&app, "/api/catalog/services").await;
    let list = list.ok().as_array().unwrap().clone();
    let mao = list.iter().find(|x| x["name"] == "Mão").unwrap();
    assert_eq!(mao["price_cents"], 4400); // 43,89 -> 44,00
    assert_eq!(mao["category_id"], unhas.as_str());
    assert_eq!(mao["commission_bp"], 3500);

    // Tirar a categoria e desativar.
    s.post(
        &app,
        "/api/catalog/services/bulk",
        json!({"ids":[a["id"]], "category_id": null, "active": false}),
    )
    .await
    .ok();
    let all = s.get(&app, "/api/catalog/services?all=true").await;
    let mao = all
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "Mão")
        .unwrap()
        .clone();
    assert!(mao["category_id"].is_null());
    assert_eq!(mao["active"], false);
    assert_eq!(
        s.get(&app, "/api/catalog/services")
            .await
            .ok()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    s.post(
        &app,
        "/api/catalog/services/bulk",
        json!({"ids":[], "active": true}),
    )
    .await
    .status(400);
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn importacao_de_servicos_e_produtos(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cat-e").await;
    s.post(&app, "/api/catalog/services", json!({"name":"Escova"}))
        .await
        .status(201);
    let rows = json!([
        {"name":"Corte feminino","category":"Cabelo","price_cents":9000,"duration_min":60,"commission_bp":5000},
        {"name":"escova","price_cents":5000},
        {"name":"Hidratação","category":"cabelo","price_cents":12000,"duration_min":47},
        {"name":"Manicure","category":"Unhas","price_cents":3500,"duration_min":40}
    ]);
    let dry = s
        .post(
            &app,
            "/api/catalog/import",
            json!({"kind":"services","rows":rows,"dry_run":true}),
        )
        .await;
    assert_eq!(dry.ok()["created"], 2);
    let r = s
        .post(
            &app,
            "/api/catalog/import",
            json!({"kind":"services","rows":rows}),
        )
        .await;
    let r = r.ok();
    assert_eq!(r["created"], 2);
    assert_eq!(r["skipped_duplicates"], 1);
    assert_eq!(r["errors"][0]["row"], 4);
    let cats = s.get(&app, "/api/catalog/categories?kind=service").await;
    assert_eq!(
        cats.ok().as_array().unwrap().len(),
        2,
        "Cabelo e Unhas, sem duplicar por maiúscula"
    );

    let p = s.post(&app, "/api/catalog/import", json!({"kind":"products","rows":[
        {"name":"Máscara 500 g","brand":"Marca Y","category":"Tratamento","price_cents":8990,"cost_cents":4000,"measure":"g","content_milli":500000,"min_stock_milli":2000}
    ]})).await;
    assert_eq!(p.ok()["created"], 1);
    let prods = s.get(&app, "/api/catalog/products").await;
    assert_eq!(prods.ok()[0]["brand_name"], "Marca Y");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn recursos_e_foto_do_servico(pool: PgPool) {
    let app = TestApp::new(pool);
    let s = app.signup("cat-f").await;
    let r = s
        .post(
            &app,
            "/api/catalog/resources",
            json!({"name":"Lavatório","kind":"station","quantity":2}),
        )
        .await;
    let lav = sid(&r.status(201)[0]);
    s.post(
        &app,
        "/api/catalog/resources",
        json!({"name":"X","kind":"nave"}),
    )
    .await
    .status(400);
    let d = s
        .post(
            &app,
            "/api/catalog/services",
            json!({"name":"Lavagem","resource_ids":[lav]}),
        )
        .await
        .status(201)
        .clone();
    assert_eq!(d["resource_ids"][0], lav.as_str());

    let url = format!("/api/catalog/services/{}/photo", sid(&d));
    app.upload(&url, &s.token, None, "x.pdf", "application/pdf", b"%PDF")
        .await
        .status(400);
    let r = app
        .upload(&url, &s.token, None, "corte.png", "image/png", b"\x89PNG")
        .await;
    let fid = r.ok()["photo_file_id"].as_str().unwrap().to_owned();
    let (st, bytes) = app.raw(&format!("/api/files/{fid}"), &s.token).await;
    assert_eq!(st, 200);
    assert_eq!(bytes, b"\x89PNG");

    s.delete(&app, &format!("/api/catalog/resources/{lav}"))
        .await
        .status(204);
    let d2 = s
        .get(&app, &format!("/api/catalog/services/{}", sid(&d)))
        .await;
    assert!(d2.ok()["resource_ids"].as_array().unwrap().is_empty());
}
