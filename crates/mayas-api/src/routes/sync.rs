//! Sincronização do modo offline (seção 4.3): o aparelho manda o log de
//! operações e o servidor aplica na ordem do relógio lógico, com as regras de
//! conflito de `mayas-sync`.
//!
//! Cada operação passa pelo mesmo endpoint que a tela usaria online, com a
//! sessão de quem mandou: permissões, validações, auditoria e a regra de
//! unidade valem igual. O que muda é a ordem, o registro único por operação
//! (reenvio não duplica) e o aviso quando alguma é barrada.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Request, header};
use mayas_db::TenantTx;
use mayas_db::repo::{notifications, sync as repo};
use mayas_domain::access::{Action, Module};
use mayas_domain::agenda::Status;
use mayas_sync::hlc::{Clock, Hlc};
use mayas_sync::op::{Op, OpKind, Outcome, sort_ops};
use mayas_sync::rules::{self, Reply};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::Ctx;
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult, AppState};

/// Operações por envio.
const MAX_OPS: usize = 200;

#[derive(Debug, Deserialize, ToSchema)]
pub struct PushInput {
    pub device_id: Uuid,
    #[schema(value_type = Vec<Object>)]
    pub ops: Vec<Op>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpResult {
    pub id: Uuid,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PushResult {
    pub results: Vec<OpResult>,
    /// Relógio do servidor, para o aparelho acertar o dele.
    pub server_hlc: String,
    /// Por que o envio parou antes do fim (o resto continua na fila do aparelho).
    pub stopped: Option<String>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0))
}

fn result(id: Uuid, o: &Outcome) -> OpResult {
    let (status, message) = match o {
        Outcome::Applied => ("applied", None),
        Outcome::Duplicate => ("duplicate", None),
        Outcome::Conflict { message } => ("conflict", Some(message.clone())),
        Outcome::Rejected { message } => ("rejected", Some(message.clone())),
    };
    OpResult {
        id,
        status: status.into(),
        message,
    }
}

fn from_row(r: &repo::SyncOp) -> Outcome {
    match r.outcome.as_str() {
        "applied" | "duplicate" => Outcome::Duplicate,
        "conflict" => Outcome::Conflict {
            message: r.message.clone(),
        },
        _ => Outcome::Rejected {
            message: r.message.clone(),
        },
    }
}

/// Aplica uma operação pelo endpoint normal, com as credenciais de quem mandou.
async fn dispatch(state: &AppState, headers: &HeaderMap, op: &Op, path: &str) -> Option<Reply> {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json");
    for name in [header::COOKIE, header::AUTHORIZATION, header::USER_AGENT] {
        if let Some(v) = headers.get(&name) {
            req = req.header(name, v);
        }
    }
    if let Some(v) = headers.get("x-mayas-unit") {
        req = req.header("x-mayas-unit", v);
    }
    let body = serde_json::to_vec(&op.payload).ok()?;
    let req = req.body(Body::from(body)).ok()?;
    let app = crate::routes::router().with_state(state.clone());
    let res = app.oneshot(req).await.ok()?;
    let http = res.status().as_u16();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.ok()?;
    let message = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("message").and_then(|m| m.as_str().map(str::to_owned)))
        .unwrap_or_default();
    Some(Reply { http, message })
}

/// Recebe o log do aparelho e aplica na ordem do relógio lógico.
#[utoipa::path(post, path = "/api/sync/push", tag = "sync", request_body = PushInput,
    responses((status = 200, body = PushResult)))]
pub async fn push(
    mut ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PushInput>,
) -> ApiResult<Json<PushResult>> {
    if input.ops.len() > MAX_OPS {
        return Err(ApiError::invalid("ops", "Envie até 200 operações por vez."));
    }
    let tenant = ctx.tenant();
    let user = ctx.user.id.into_uuid();
    let mut ops = input.ops;
    sort_ops(&mut ops);
    let ids: Vec<Uuid> = ops.iter().map(|o| o.id).collect();
    let known = repo::find(&mut ctx.tx, &ids).await?;
    // O servidor é um nó do relógio: junta o que recebe e devolve o dele.
    let mut clock = Clock::new(0);
    ctx.commit().await?;

    let mut results = Vec::with_capacity(ops.len());
    let mut stopped = None;
    for op in ops {
        if let Some(r) = known.iter().find(|k| k.id == op.id) {
            results.push(result(op.id, &from_row(r)));
            continue;
        }
        let outcome = apply(&state, &headers, &op, &mut clock).await;
        let Some(outcome) = outcome else {
            stopped =
                Some("O servidor não conseguiu aplicar; o resto continua na fila.".to_owned());
            break;
        };
        let (name, message) = match &outcome {
            Outcome::Applied => ("applied", String::new()),
            Outcome::Duplicate => ("duplicate", String::new()),
            Outcome::Conflict { message } => ("conflict", message.clone()),
            Outcome::Rejected { message } => ("rejected", message.clone()),
        };
        let mut tx = TenantTx::begin(&state.pool, tenant).await?;
        repo::record(
            &mut tx,
            op.id,
            input.device_id,
            user,
            &op.hlc,
            op.kind.as_str(),
            op.entity_id,
            &op.label,
            name,
            &message,
        )
        .await?;
        if !outcome.done() {
            let label = if op.label.is_empty() {
                op.kind.as_str().to_owned()
            } else {
                op.label.clone()
            };
            notifications::push(
                &mut tx,
                user,
                "sync.conflict",
                "Lançamento feito sem internet não foi aplicado",
                &format!("{label}: {message}"),
                Some("/agenda"),
            )
            .await?;
        }
        tx.commit().await?;
        results.push(result(op.id, &outcome));
    }
    let server_hlc = clock
        .tick(now_ms())
        .map_or_else(|_| String::new(), |h| h.to_string());
    Ok(Json(PushResult {
        results,
        server_hlc,
        stopped,
    }))
}

/// Decide e aplica uma operação. `None` = não deu para decidir (parar o envio).
async fn apply(
    state: &AppState,
    headers: &HeaderMap,
    op: &Op,
    clock: &mut Clock,
) -> Option<Outcome> {
    let remote: Hlc = match op.hlc.parse() {
        Ok(h) => h,
        Err(e) => {
            return Some(Outcome::Rejected {
                message: e.to_string(),
            });
        }
    };
    if let Err(e) = clock.recv(now_ms(), remote) {
        return Some(Outcome::Rejected {
            message: e.to_string(),
        });
    }
    let Some(path) = op.kind.path(op.entity_id) else {
        return Some(Outcome::Rejected {
            message: "Falta o agendamento da operação.".into(),
        });
    };
    // Faturada nunca é sobrescrita; cancelada por outra pessoa não volta sozinha.
    if op.kind == OpKind::AppointmentStatus
        && let (Some(entity), Some(want)) = (
            op.entity_id,
            op.payload
                .get("status")
                .and_then(|s| s.as_str())
                .and_then(Status::parse),
        )
        && let Some(server) = current_status(state, headers, entity).await
        && let Some(message) = rules::status_conflict(server, want)
    {
        return Some(Outcome::Conflict { message });
    }
    let reply = dispatch(state, headers, op, &path).await?;
    rules::classify(op.kind, &reply)
}

/// Status do agendamento agora, lido pela API com as credenciais de quem mandou.
async fn current_status(state: &AppState, headers: &HeaderMap, id: Uuid) -> Option<Status> {
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(format!("/agenda/appointments/{id}"));
    for name in [header::COOKIE, header::AUTHORIZATION] {
        if let Some(v) = headers.get(&name) {
            req = req.header(name, v);
        }
    }
    let app = crate::routes::router().with_state(state.clone());
    let res = app.oneshot(req.body(Body::empty()).ok()?).await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("status")
        .and_then(|s| s.as_str())
        .and_then(Status::parse)
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Só conflitos e recusas.
    #[serde(default)]
    pub problems: bool,
}

/// Operações recebidas dos aparelhos, para conferir os conflitos.
#[utoipa::path(get, path = "/api/sync/ops", tag = "sync", params(ListQuery),
    responses((status = 200, body = Vec<repo::SyncOp>)))]
pub async fn list(mut ctx: Ctx, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<repo::SyncOp>>> {
    ctx.require(Module::Audit, Action::Access)?;
    let rows = repo::recent(&mut ctx.tx, q.problems, 200).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}
