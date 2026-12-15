//! Notas fiscais (FN-11): NFS-e dos serviços, NFC-e/NF-e dos produtos,
//! com XML, cancelamento e reemissão. O provedor fica atrás de
//! `integrations::fiscal::FiscalProvider` (simulado até a escolha real).

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use mayas_db::TenantTx;
use mayas_db::repo::fiscal::{self as repo, Authorized, Doc, DocFilter, NewDoc};
use mayas_domain::access::{Action, Module};
use mayas_domain::fiscal::{self as dom, DocKind, FiscalSettings};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Query};
use crate::integrations::fiscal::{FiscalProvider, IssueError, IssueItem, IssueRequest};
use crate::{ApiError, ApiResult};

fn ferr(e: dom::FiscalError) -> ApiError {
    ApiError::invalid(e.0, e.1)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FiscalView {
    #[schema(value_type = Object)]
    pub settings: FiscalSettings,
    /// O CSC não volta para a tela; só se está cadastrado.
    pub has_csc: bool,
    pub missing_nfse: Vec<&'static str>,
    pub missing_nfce: Vec<&'static str>,
    pub provider: &'static str,
    pub simulated: bool,
}

fn view(s: FiscalSettings, p: &dyn FiscalProvider) -> FiscalView {
    let missing_nfse = s.missing(DocKind::Nfse);
    let missing_nfce = s.missing(DocKind::Nfce);
    let has_csc = !s.csc.is_empty();
    FiscalView {
        settings: FiscalSettings {
            csc: String::new(),
            ..s
        },
        has_csc,
        missing_nfse,
        missing_nfce,
        provider: p.name(),
        simulated: p.simulated(),
    }
}

fn can_read(ctx: &Ctx) -> ApiResult<()> {
    if ctx.can(Module::Settings, Action::Access) || ctx.can(Module::Finance, Action::ViewAll) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

#[utoipa::path(get, path = "/api/fiscal/settings", tag = "fiscal",
    responses((status = 200, body = FiscalView)))]
pub async fn settings(mut ctx: Ctx) -> ApiResult<Json<FiscalView>> {
    can_read(&ctx)?;
    let s = repo::settings(&mut ctx.tx).await?;
    Ok(Json(view(s, ctx.state.fiscal.as_ref())))
}

#[utoipa::path(put, path = "/api/fiscal/settings", tag = "fiscal",
    request_body(content = Object, description = "FiscalSettings; CSC em branco mantém o atual"),
    responses((status = 200, body = FiscalView), (status = 400)))]
pub async fn set_settings(
    mut ctx: Ctx,
    Json(i): Json<FiscalSettings>,
) -> ApiResult<Json<FiscalView>> {
    ctx.require(Module::Settings, Action::Edit)?;
    let old = repo::settings(&mut ctx.tx).await?;
    let mut s = i.normalized().map_err(ferr)?;
    if s.csc.is_empty() {
        s.csc.clone_from(&old.csc);
    }
    repo::set_settings(&mut ctx.tx, &s).await?;
    let mask = |x: &FiscalSettings| {
        let mut v = serde_json::to_value(x).unwrap_or_default();
        v["csc"] = serde_json::json!(if x.csc.is_empty() { "" } else { "***" });
        v
    };
    ctx.audit(
        "fiscal.settings_updated",
        "tenant",
        None,
        Some(&mask(&old)),
        Some(&mask(&s)),
    )
    .await?;
    let provider = ctx.state.fiscal.clone();
    ctx.commit().await?;
    Ok(Json(view(s, provider.as_ref())))
}

/// Itens da comanda que vão na nota deste tipo.
fn lines_for(kind: DocKind, lines: &[repo::OrderLine]) -> Vec<&repo::OrderLine> {
    lines
        .iter()
        .filter(|l| match kind {
            DocKind::Nfse => l.kind != "product",
            DocKind::Nfce | DocKind::Nfe => l.kind == "product",
        })
        .collect()
}

/// Envia ao provedor e grava o resultado. Falha de comunicação deixa em
/// processamento para a rotina tentar de novo.
pub(crate) async fn process(
    tx: &mut TenantTx,
    provider: &dyn FiscalProvider,
    id: Uuid,
) -> ApiResult<()> {
    let Some(status) = repo::lock_doc(tx, id).await? else {
        return Err(ApiError::NotFound);
    };
    if status != "processing" {
        return Ok(());
    }
    let d = repo::docs(
        tx,
        &DocFilter {
            id: Some(id),
            ..DocFilter::default()
        },
    )
    .await?
    .pop()
    .ok_or(ApiError::NotFound)?;
    let kind = DocKind::parse(&d.kind).ok_or(ApiError::NotFound)?;
    let s = repo::settings(tx).await?;
    let missing = s.missing(kind);
    if !missing.is_empty() {
        repo::set_failed(
            tx,
            id,
            true,
            &format!("Falta no cadastro fiscal: {}.", missing.join(", ")),
        )
        .await?;
        return Ok(());
    }
    let company = mayas_db::repo::tenants::company(tx).await?;
    let name = company
        .settings
        .legal_name
        .clone()
        .unwrap_or(company.settings.name.clone());
    let number = repo::next_number(tx, &d.kind, &d.series, &d.environment).await?;
    let items: Vec<IssueItem> = d.payload["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| IssueItem {
                    description: x["description"].as_str().unwrap_or("").to_owned(),
                    qty_milli: x["qty_milli"].as_i64().unwrap_or(1000),
                    total_cents: x["total_cents"].as_i64().unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();
    let now = time::OffsetDateTime::now_utc();
    let yymm = format!("{:02}{:02}", now.year() % 100, u8::from(now.month()));
    let code = u32::from_le_bytes(id.as_bytes()[12..16].try_into().unwrap_or([0; 4])) % 100_000_000;
    let req = IssueRequest {
        kind,
        settings: &s,
        company_name: &name,
        series: &d.series,
        number,
        amount_cents: d.amount_cents,
        tax_cents: d.tax_cents,
        taker_name: d.payload["taker_name"].as_str(),
        taker_document: d.payload["taker_document"].as_str(),
        items: &items,
        code,
        yymm: &yymm,
    };
    match provider.issue(&req).await {
        Ok(ok) => {
            repo::set_authorized(
                tx,
                id,
                &Authorized {
                    number,
                    access_key: ok.access_key.as_deref(),
                    protocol: &ok.protocol,
                    verify_code: &ok.verify_code,
                    xml: &ok.xml,
                },
            )
            .await?;
            mayas_db::repo::audit::log(tx, None, "fiscal.authorized", "fiscal_document", Some(id), crate::auth::NONE,
                Some(&serde_json::json!({"kind": d.kind, "number": number, "series": d.series, "amount_cents": d.amount_cents})))
                .await?;
        }
        Err(IssueError::Rejected(m)) => {
            repo::set_failed(tx, id, true, &m).await?;
            mayas_db::repo::audit::log(
                tx,
                None,
                "fiscal.rejected",
                "fiscal_document",
                Some(id),
                crate::auth::NONE,
                Some(&serde_json::json!({"kind": d.kind, "error": m})),
            )
            .await?;
        }
        Err(IssueError::Unavailable(m)) => {
            repo::set_failed(tx, id, false, &m).await?;
        }
    }
    Ok(())
}

/// Cria a nota (em processamento) a partir da comanda faturada.
async fn create_for_order(
    ctx: &mut Ctx,
    order: Uuid,
    kind: DocKind,
    document: Option<&str>,
    reissue_of: Option<Uuid>,
) -> ApiResult<Option<Uuid>> {
    let o = repo::order_fiscal(&mut ctx.tx, order)
        .await?
        .ok_or(ApiError::NotFound)?;
    if o.status != "billed" {
        return Err(ApiError::rule("Só comanda faturada recebe nota fiscal."));
    }
    let lines = lines_for(kind, &o.lines);
    if lines.is_empty() {
        return Ok(None);
    }
    let s = repo::settings(&mut ctx.tx).await?;
    let missing = s.missing(kind);
    if !missing.is_empty() {
        return Err(ApiError::rule(format!(
            "Para emitir {}, complete em Configurações > Notas fiscais: {}.",
            kind.label(),
            missing.join(", ")
        )));
    }
    let doc = document.or(o.client_document.as_deref());
    let taker = dom::check_taker(kind, doc).map_err(ferr)?;
    let amount: i64 = lines.iter().map(|l| l.net_cents).sum();
    let tax = if kind == DocKind::Nfse {
        dom::iss(amount, &s)
    } else {
        0
    };
    let payload = serde_json::json!({
        "taker_name": o.client_name,
        "taker_document": taker,
        "items": lines.iter().map(|l| serde_json::json!({
            "description": l.description, "qty_milli": l.qty_milli, "total_cents": l.net_cents
        })).collect::<Vec<_>>(),
    });
    let id = Uuid::now_v7();
    let series = s.series(kind);
    repo::insert_doc(
        &mut ctx.tx,
        &NewDoc {
            id,
            kind: kind.as_str(),
            order_id: Some(order),
            series: &series,
            amount_cents: amount,
            tax_cents: tax,
            payload: &payload,
            reissue_of,
            environment: s.environment.as_str(),
            created_by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await
    .map_err(|e| match e {
        mayas_db::DbError::Conflict => ApiError::rule(format!(
            "Esta comanda já tem {} emitida ou em processamento.",
            kind.label()
        )),
        e => e.into(),
    })?;
    Ok(Some(id))
}

/// Emissão automática ao faturar (se ligada e com o cadastro completo).
/// Nunca impede o faturamento: o que faltar fica para emitir à mão.
pub(crate) async fn auto_issue(ctx: &mut Ctx, order: Uuid) -> ApiResult<()> {
    let s = repo::settings(&mut ctx.tx).await?;
    if !s.auto_issue {
        return Ok(());
    }
    let provider = ctx.state.fiscal.clone();
    for kind in [DocKind::Nfse, DocKind::Nfce] {
        if !s.missing(kind).is_empty() {
            continue;
        }
        let o = repo::order_fiscal(&mut ctx.tx, order).await?;
        let doc_ok = o
            .as_ref()
            .is_none_or(|o| dom::check_taker(kind, o.client_document.as_deref()).is_ok());
        if !doc_ok {
            continue;
        }
        if let Some(id) = create_for_order(ctx, order, kind, None, None).await? {
            process(&mut ctx.tx, provider.as_ref(), id).await?;
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct IssueInput {
    /// `nfse`, `nfce` ou `nfe`.
    pub kind: String,
    /// CPF/CNPJ do tomador, se diferente do cadastro da cliente.
    pub document: Option<String>,
}

fn can_issue(ctx: &Ctx) -> ApiResult<()> {
    if ctx.can(Module::Sales, Action::Edit) || ctx.can(Module::Finance, Action::Create) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

async fn one(tx: &mut TenantTx, id: Uuid) -> ApiResult<Doc> {
    repo::docs(
        tx,
        &DocFilter {
            id: Some(id),
            ..DocFilter::default()
        },
    )
    .await?
    .pop()
    .ok_or(ApiError::NotFound)
}

#[utoipa::path(post, path = "/api/orders/{id}/invoices", tag = "fiscal", request_body = IssueInput,
    responses((status = 201, body = Doc), (status = 409)))]
pub async fn issue(
    mut ctx: Ctx,
    Path(order): Path<Uuid>,
    Json(i): Json<IssueInput>,
) -> ApiResult<(StatusCode, Json<Doc>)> {
    can_issue(&ctx)?;
    let kind = DocKind::parse(&i.kind)
        .ok_or_else(|| ApiError::invalid("kind", "Tipo de nota inválido."))?;
    let doc = i
        .document
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let id = create_for_order(&mut ctx, order, kind, doc, None)
        .await?
        .ok_or_else(|| {
            ApiError::rule(match kind {
                DocKind::Nfse => "A comanda não tem serviços com valor para a NFS-e.",
                _ => "A comanda não tem produtos com valor para esta nota.",
            })
        })?;
    ctx.audit(
        "fiscal.requested",
        "fiscal_document",
        Some(id),
        NONE,
        Some(&serde_json::json!({"kind": kind.as_str(), "order_id": order})),
    )
    .await?;
    let provider = ctx.state.fiscal.clone();
    process(&mut ctx.tx, provider.as_ref(), id).await?;
    let d = one(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DocQuery {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub order_id: Option<Uuid>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

#[utoipa::path(get, path = "/api/fiscal/documents", tag = "fiscal", params(DocQuery),
    responses((status = 200, body = [Doc])))]
pub async fn documents(mut ctx: Ctx, Query(q): Query<DocQuery>) -> ApiResult<Json<Vec<Doc>>> {
    // Na comanda, quem vende vê as notas dela; a lista geral é do financeiro.
    if q.order_id.is_some() {
        if !ctx.can(Module::Sales, Action::Access) && !ctx.can(Module::Finance, Action::ViewAll) {
            return Err(ApiError::Forbidden);
        }
    } else {
        ctx.require(Module::Finance, Action::ViewAll)?;
    }
    let f = DocFilter {
        id: None,
        order_id: q.order_id,
        status: q.status.filter(|s| !s.is_empty()),
        kind: q.kind.filter(|s| !s.is_empty()),
        from: q.from,
        to: q.to,
    };
    Ok(Json(repo::docs(&mut ctx.tx, &f).await?))
}

#[utoipa::path(get, path = "/api/fiscal/documents/{id}/xml", tag = "fiscal",
    responses((status = 200, content_type = "application/xml", body = String), (status = 404)))]
pub async fn xml(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Response> {
    if !ctx.can(Module::Sales, Action::Access) && !ctx.can(Module::Finance, Action::ViewAll) {
        return Err(ApiError::Forbidden);
    }
    let (kind, number, xml) = repo::xml(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let xml = xml.ok_or(ApiError::NotFound)?;
    let name = format!("{}-{}.xml", kind, number.unwrap_or(0));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        xml,
    )
        .into_response())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInput {
    pub reason: String,
}

#[utoipa::path(post, path = "/api/fiscal/documents/{id}/cancel", tag = "fiscal", request_body = CancelInput,
    responses((status = 200, body = Doc), (status = 409)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CancelInput>,
) -> ApiResult<Json<Doc>> {
    ctx.require(Module::Finance, Action::Special)?;
    let reason = dom::check_cancel_reason(&i.reason).map_err(ferr)?;
    let status = repo::lock_doc(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if status != "authorized" {
        return Err(ApiError::rule("Só nota autorizada pode ser cancelada."));
    }
    let d = one(&mut ctx.tx, id).await?;
    let kind = DocKind::parse(&d.kind).ok_or(ApiError::NotFound)?;
    let key = d
        .access_key
        .clone()
        .or(d.number.map(|n| n.to_string()))
        .unwrap_or_default();
    let provider = ctx.state.fiscal.clone();
    match provider.cancel(kind, &key, &reason).await {
        Ok(_) => {}
        Err(IssueError::Rejected(m) | IssueError::Unavailable(m)) => {
            return Err(ApiError::rule(format!("O cancelamento foi recusado: {m}")));
        }
    }
    repo::set_cancelled(&mut ctx.tx, id, &reason, Some(ctx.user.id.into_uuid())).await?;
    ctx.audit(
        "fiscal.cancelled",
        "fiscal_document",
        Some(id),
        Some(&serde_json::json!({"status": status})),
        Some(&serde_json::json!({"kind": d.kind, "number": d.number, "reason": reason})),
    )
    .await?;
    let d = one(&mut ctx.tx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/fiscal/documents/{id}/reissue", tag = "fiscal",
    responses((status = 201, body = Doc), (status = 409)))]
pub async fn reissue(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<(StatusCode, Json<Doc>)> {
    can_issue(&ctx)?;
    let d = one(&mut ctx.tx, id).await?;
    if d.status != "rejected" && d.status != "cancelled" {
        return Err(ApiError::rule("Reemita só nota recusada ou cancelada."));
    }
    let order = d
        .order_id
        .ok_or_else(|| ApiError::rule("Nota sem comanda."))?;
    let kind = DocKind::parse(&d.kind).ok_or(ApiError::NotFound)?;
    let doc = d.payload["taker_document"].as_str().map(str::to_owned);
    let new = create_for_order(&mut ctx, order, kind, doc.as_deref(), Some(id))
        .await?
        .ok_or_else(|| ApiError::rule("A comanda não tem mais itens para esta nota."))?;
    ctx.audit(
        "fiscal.reissued",
        "fiscal_document",
        Some(new),
        NONE,
        Some(&serde_json::json!({"kind": d.kind, "reissue_of": id})),
    )
    .await?;
    let provider = ctx.state.fiscal.clone();
    process(&mut ctx.tx, provider.as_ref(), new).await?;
    let n = one(&mut ctx.tx, new).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(n)))
}

/// Rotina: tenta de novo as notas que ficaram em processamento.
pub async fn retry_all(
    pool: &mayas_db::PgPool,
    provider: &dyn FiscalProvider,
) -> Result<usize, ApiError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await
        .map_err(mayas_db::DbError::from)?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        for id in repo::processing(&mut tx).await? {
            process(&mut tx, provider, id).await?;
            n += 1;
        }
        tx.commit().await?;
    }
    Ok(n)
}
