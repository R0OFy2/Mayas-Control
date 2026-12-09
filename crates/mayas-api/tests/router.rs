use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

fn app() -> axum::Router {
    // Pool preguiçoso: estes testes não tocam no banco.
    let pool = mayas_db::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
    mayas_api::router(mayas_api::AppState::new(
        pool,
        "test",
        mayas_api::ApiConfig::default(),
    ))
}

async fn get(uri: &str) -> (StatusCode, serde_json::Value, Option<String>) {
    let resp = app()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let request_id = resp
        .headers()
        .get("x-request-id")
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap(), request_id)
}

#[tokio::test]
async fn rota_inexistente_da_api_responde_404_em_json() {
    let (status, body, _) = get("/api/nao-existe").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "not_found");
}

#[tokio::test]
async fn publica_o_contrato_openapi() {
    let (status, body, request_id) = get("/api/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["paths"]["/api/health"].is_object());
    assert!(request_id.is_some(), "toda resposta leva x-request-id");
}
