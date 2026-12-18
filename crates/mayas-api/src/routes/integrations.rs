//! Integrações (PL-02) e exportação total (PL-03): chaves de API, webhooks
//! assinados com histórico de entregas e o pacote com todos os dados do
//! salão. Só o proprietário mexe aqui; chaves de API não alcançam estas rotas.

use std::io::Write;

use axum::body::Body;
use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use mayas_db::repo::integrations::{self as repo, ApiKey, DataExport, Delivery, Endpoint};
use mayas_db::repo::tenants;
use mayas_domain::integration::{self as dom, EVENTS, KEY_PREFIX, KeyPreset};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE, new_token, token_hash};
use crate::extract::{Json, Path, Query};
use crate::integrations::webhooks;
use crate::{ApiError, ApiResult, AppState};

#[derive(Debug, Serialize, ToSchema)]
pub struct EventInfo {
    pub event: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IntegrationsView {
    pub keys: Vec<ApiKey>,
    pub endpoints: Vec<Endpoint>,
    pub events: Vec<EventInfo>,
    pub exports: Vec<DataExport>,
}

async fn view(ctx: &mut Ctx) -> ApiResult<IntegrationsView> {
    Ok(IntegrationsView {
        keys: repo::keys(&mut ctx.tx).await?,
        endpoints: repo::endpoints(&mut ctx.tx).await?,
        events: EVENTS
            .iter()
            .map(|(event, label)| EventInfo { event, label })
            .collect(),
        exports: repo::exports(&mut ctx.tx).await?,
    })
}

/// Chaves, webhooks, eventos disponíveis e exportações feitas.
#[utoipa::path(get, path = "/api/integrations", tag = "integrations",
    responses((status = 200, body = IntegrationsView), (status = 403)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<IntegrationsView>> {
    ctx.require_owner()?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

// ---------------------------------------------------------------- chaves

#[derive(Debug, Deserialize, ToSchema)]
pub struct KeyInput {
    pub name: String,
    /// `read_only`, `booking` ou `full`.
    pub preset: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedKey {
    pub key: ApiKey,
    /// Mostrado uma única vez.
    pub token: String,
}

/// Cria uma chave de API. O valor completo aparece só nesta resposta.
#[utoipa::path(post, path = "/api/integrations/keys", tag = "integrations", request_body = KeyInput,
    responses((status = 201, body = CreatedKey), (status = 400)))]
pub async fn create_key(
    mut ctx: Ctx,
    Json(i): Json<KeyInput>,
) -> ApiResult<(axum::http::StatusCode, Json<CreatedKey>)> {
    ctx.require_owner()?;
    let name = i.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::invalid(
            "name",
            "Dê um nome de até 80 caracteres.",
        ));
    }
    let preset = KeyPreset::parse(&i.preset)
        .ok_or_else(|| ApiError::invalid("preset", "Permissão inválida."))?;
    let token = format!("{KEY_PREFIX}{}", new_token()?);
    let hint = token.chars().take(KEY_PREFIX.len() + 6).collect::<String>();
    let id = Uuid::now_v7();
    let permissions = serde_json::to_value(preset.matrix()).map_err(|_| ApiError::Internal)?;
    let me = ctx.user_id().into_uuid();
    repo::create_key(
        &mut ctx.tx,
        &repo::NewKey {
            id,
            name,
            preset: preset.as_str(),
            permissions,
            hint: &hint,
            created_by: me,
            token_hash: &token_hash(&token),
        },
    )
    .await?;
    ctx.audit(
        "api_key.created",
        "api_key",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": name, "preset": preset.as_str(), "hint": hint})),
    )
    .await?;
    let key = repo::keys(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|k| k.id == id)
        .ok_or(ApiError::Internal)?;
    ctx.commit().await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(CreatedKey { key, token }),
    ))
}

/// Revoga a chave: para de funcionar na hora.
#[utoipa::path(delete, path = "/api/integrations/keys/{id}", tag = "integrations",
    responses((status = 200, body = IntegrationsView), (status = 404)))]
pub async fn revoke_key(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<IntegrationsView>> {
    ctx.require_owner()?;
    if !repo::revoke_key(&mut ctx.tx, id).await? {
        return Err(ApiError::NotFound);
    }
    ctx.audit("api_key.revoked", "api_key", Some(id), NONE, NONE)
        .await?;
    let v = view(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

// ---------------------------------------------------------------- webhooks

#[derive(Debug, Deserialize, ToSchema)]
pub struct EndpointInput {
    pub url: String,
    #[serde(default)]
    pub description: String,
    pub events: Vec<String>,
    #[serde(default = "yes")]
    pub active: bool,
}

const fn yes() -> bool {
    true
}

fn check(i: &EndpointInput) -> ApiResult<(String, Vec<String>)> {
    let url = i.url.trim().to_owned();
    dom::check_url(&url).map_err(|e| ApiError::invalid("url", e.to_string()))?;
    let mut events: Vec<String> = i.events.iter().map(|e| e.trim().to_owned()).collect();
    events.sort();
    events.dedup();
    if events.is_empty() {
        return Err(ApiError::invalid("events", "Escolha pelo menos um evento."));
    }
    if let Some(bad) = events.iter().find(|e| !dom::is_event(e)) {
        return Err(ApiError::invalid(
            "events",
            format!("Evento desconhecido: {bad}"),
        ));
    }
    if i.description.chars().count() > 120 {
        return Err(ApiError::invalid(
            "description",
            "Descrição de até 120 caracteres.",
        ));
    }
    Ok((url, events))
}

fn new_secret() -> ApiResult<String> {
    Ok(format!("whsec_{}", new_token()?))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EndpointSecret {
    pub endpoint: Endpoint,
    /// Segredo para conferir a assinatura `Mayas-Signature`.
    pub secret: String,
}

/// Cadastra um destino de webhook.
#[utoipa::path(post, path = "/api/integrations/webhooks", tag = "integrations", request_body = EndpointInput,
    responses((status = 201, body = EndpointSecret), (status = 400)))]
pub async fn create_endpoint(
    mut ctx: Ctx,
    Json(i): Json<EndpointInput>,
) -> ApiResult<(axum::http::StatusCode, Json<EndpointSecret>)> {
    ctx.require_owner()?;
    let (url, events) = check(&i)?;
    let id = Uuid::now_v7();
    let secret = new_secret()?;
    repo::create_endpoint(
        &mut ctx.tx,
        id,
        &url,
        i.description.trim(),
        &secret,
        &events,
    )
    .await?;
    ctx.audit(
        "webhook.created",
        "webhook",
        Some(id),
        NONE,
        Some(&serde_json::json!({"url": url, "events": events})),
    )
    .await?;
    let endpoint = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.commit().await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(EndpointSecret { endpoint, secret }),
    ))
}

/// Altera destino, eventos ou liga/desliga.
#[utoipa::path(put, path = "/api/integrations/webhooks/{id}", tag = "integrations", request_body = EndpointInput,
    responses((status = 200, body = Endpoint), (status = 404)))]
pub async fn update_endpoint(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<EndpointInput>,
) -> ApiResult<Json<Endpoint>> {
    ctx.require_owner()?;
    let (url, events) = check(&i)?;
    let before = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::update_endpoint(
        &mut ctx.tx,
        id,
        &url,
        i.description.trim(),
        &events,
        i.active,
    )
    .await?;
    ctx.audit(
        "webhook.updated",
        "webhook",
        Some(id),
        Some(&serde_json::json!({"url": before.url, "events": before.events, "active": before.active})),
        Some(&serde_json::json!({"url": url, "events": events, "active": i.active})),
    )
    .await?;
    let e = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.commit().await?;
    Ok(Json(e))
}

/// Remove o destino e o histórico de entregas dele.
#[utoipa::path(delete, path = "/api/integrations/webhooks/{id}", tag = "integrations",
    responses((status = 204), (status = 404)))]
pub async fn delete_endpoint(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<axum::http::StatusCode> {
    ctx.require_owner()?;
    let before = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::delete_endpoint(&mut ctx.tx, id).await?;
    ctx.audit(
        "webhook.deleted",
        "webhook",
        Some(id),
        Some(&serde_json::json!({"url": before.url, "events": before.events})),
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Mostra o segredo de assinatura (fica registrado na auditoria).
#[utoipa::path(get, path = "/api/integrations/webhooks/{id}/secret", tag = "integrations",
    responses((status = 200, body = EndpointSecret)))]
pub async fn reveal_secret(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<EndpointSecret>> {
    ctx.require_owner()?;
    let endpoint = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit("webhook.secret_viewed", "webhook", Some(id), NONE, NONE)
        .await?;
    ctx.commit().await?;
    let secret = endpoint.secret.clone();
    Ok(Json(EndpointSecret { endpoint, secret }))
}

/// Troca o segredo. O antigo deixa de valer na hora.
#[utoipa::path(post, path = "/api/integrations/webhooks/{id}/secret", tag = "integrations",
    responses((status = 200, body = EndpointSecret)))]
pub async fn rotate_secret(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<EndpointSecret>> {
    ctx.require_owner()?;
    let secret = new_secret()?;
    if !repo::rotate_secret(&mut ctx.tx, id, &secret).await? {
        return Err(ApiError::NotFound);
    }
    ctx.audit("webhook.secret_rotated", "webhook", Some(id), NONE, NONE)
        .await?;
    let endpoint = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.commit().await?;
    Ok(Json(EndpointSecret { endpoint, secret }))
}

/// Envia um evento `ping` agora e devolve o resultado da entrega.
#[utoipa::path(post, path = "/api/integrations/webhooks/{id}/test", tag = "integrations",
    responses((status = 200, body = Delivery)))]
pub async fn test_endpoint(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Delivery>> {
    ctx.require_owner()?;
    let e = repo::endpoint(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !e.active {
        return Err(ApiError::rule("Ligue o webhook antes de testar."));
    }
    let tenant = ctx.tenant().into_uuid();
    let payload = serde_json::json!({
        "id": Uuid::now_v7(), "type": "ping",
        "created_at": time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default(),
        "entity": {"type": "webhook", "id": id},
        "data": {"message": "Teste do Mayas Control"},
    });
    let delivery = repo::enqueue(&mut ctx.tx, id, "ping", &payload).await?;
    ctx.commit().await?;
    webhooks::deliver(&state.pool, tenant, state.webhooks.as_ref()).await?;
    let mut tx = mayas_db::TenantTx::begin(&state.pool, tenant.into()).await?;
    let d = repo::deliveries(&mut tx, Some(id), None, 50)
        .await?
        .into_iter()
        .find(|d| d.id == delivery)
        .ok_or(ApiError::Internal)?;
    tx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeliveryFilter {
    pub endpoint_id: Option<Uuid>,
    /// `pending`, `delivered` ou `failed`.
    pub status: Option<String>,
}

/// Histórico das últimas 100 entregas.
#[utoipa::path(get, path = "/api/integrations/deliveries", tag = "integrations", params(DeliveryFilter),
    responses((status = 200, body = [Delivery])))]
pub async fn deliveries(
    mut ctx: Ctx,
    Query(f): Query<DeliveryFilter>,
) -> ApiResult<Json<Vec<Delivery>>> {
    ctx.require_owner()?;
    let list = repo::deliveries(&mut ctx.tx, f.endpoint_id, f.status.as_deref(), 100).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

/// Reenvia uma entrega (vai para a fila na hora).
#[utoipa::path(post, path = "/api/integrations/deliveries/{id}/retry", tag = "integrations",
    responses((status = 204), (status = 409)))]
pub async fn retry(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<axum::http::StatusCode> {
    ctx.require_owner()?;
    if !repo::retry(&mut ctx.tx, id).await? {
        return Err(ApiError::rule("Esta entrega já está na fila."));
    }
    ctx.audit(
        "webhook.redelivered",
        "webhook_delivery",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- exportação

/// Colunas que nunca saem do sistema.
const SECRET_COLUMNS: [&str; 3] = ["password_hash", "secret", "token_hash"];

fn csv_field(v: Option<&serde_json::Value>) -> String {
    let s = match v {
        None | Some(serde_json::Value::Null) => return String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    };
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

const README: &str = "Exportação completa do Mayas Control\r\n\
\r\n\
Cada arquivo .csv é uma tabela do sistema, separada por ponto e vírgula e\r\n\
em UTF-8 (abre direto no Excel). Valores em dinheiro estão em centavos\r\n\
(colunas terminadas em _cents) e quantidades de estoque em milésimos.\r\n\
Datas e horas estão em UTC no formato ISO 8601. Senhas e segredos de\r\n\
integração não são exportados. Fotos e documentos enviados ficam no\r\n\
sistema e podem ser baixados pela ficha de cada cliente.\r\n";

/// Baixa um .zip com todas as tabelas do salão em CSV (PL-03).
#[utoipa::path(post, path = "/api/integrations/export", tag = "integrations",
    responses((status = 200, description = "Arquivo .zip"), (status = 403)))]
pub async fn export(mut ctx: Ctx) -> ApiResult<Response> {
    ctx.require_owner()?;
    let tenant = tenants::current(&mut ctx.tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tables = repo::tenant_tables(&mut ctx.tx).await?;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut total_rows: i64 = 0;
    let mut written = 0;
    for (table, columns) in &tables {
        let cols: Vec<&String> = columns
            .iter()
            .filter(|c| !SECRET_COLUMNS.contains(&c.as_str()))
            .collect();
        let rows = repo::table_rows(&mut ctx.tx, table).await?;
        let mut csv = String::from("\u{feff}");
        csv.push_str(
            &cols
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(";"),
        );
        csv.push_str("\r\n");
        for r in &rows {
            let line: Vec<String> = cols
                .iter()
                .map(|c| csv_field(r.0.get(c.as_str())))
                .collect();
            csv.push_str(&line.join(";"));
            csv.push_str("\r\n");
        }
        total_rows += i64::try_from(rows.len()).unwrap_or(0);
        zip.start_file(format!("{table}.csv"), opts)
            .map_err(|_| ApiError::Internal)?;
        zip.write_all(csv.as_bytes())
            .map_err(|_| ApiError::Internal)?;
        written += 1;
    }
    zip.start_file("LEIA-ME.txt", opts)
        .map_err(|_| ApiError::Internal)?;
    zip.write_all(README.as_bytes())
        .map_err(|_| ApiError::Internal)?;
    let bytes = zip.finish().map_err(|_| ApiError::Internal)?.into_inner();
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    let me = ctx.user_id().into_uuid();
    let id = repo::record_export(&mut ctx.tx, me, size, written, total_rows).await?;
    ctx.audit(
        "data.exported",
        "data_export",
        Some(id),
        NONE,
        Some(&serde_json::json!({"tables": written, "rows": total_rows, "size_bytes": size})),
    )
    .await?;
    ctx.commit().await?;
    let date = time::OffsetDateTime::now_utc().date();
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            format!(
                "attachment; filename=\"mayas-{}-{date}.zip\"",
                tenant.slug.as_str()
            ),
        )
        .body(Body::from(bytes))
        .map_err(|_| ApiError::Internal)
}

/// Eventos de webhook disponíveis (público, para a documentação).
#[utoipa::path(get, path = "/api/public/webhook-events", tag = "integrations",
    responses((status = 200, body = [EventInfo])))]
pub async fn events() -> Json<Vec<EventInfo>> {
    Json(
        EVENTS
            .iter()
            .map(|(event, label)| EventInfo { event, label })
            .collect(),
    )
}
