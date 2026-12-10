//! Conciliação (FN-08): importa o extrato do banco (OFX/CSV) ou o arquivo
//! da maquininha (CSV), casa cada linha com um lançamento do sistema e
//! aponta as taxas cobradas diferentes das cadastradas.

use axum::extract::Path;
use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::finance::{self as fin, NewTransaction};
use mayas_db::repo::reconcile::{self as repo, Divergence, Import, Line, NewLine, Open};
use mayas_domain::access::{Action, Module};
use mayas_domain::statement::{self as dom, Candidate, StatementLine};
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Query};
use crate::{ApiError, ApiResult};

/// Janela de dias para casar pelo valor.
const BANK_DAYS: i64 = 3;
const ACQUIRER_DAYS: i64 = 5;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportInput {
    pub account_id: Uuid,
    /// `bank` (extrato) ou `acquirer` (maquininha).
    pub kind: String,
    #[serde(default)]
    pub file_name: String,
    /// Conteúdo do arquivo (OFX ou CSV).
    pub content: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportResult {
    pub import: Import,
    /// Linhas que o banco já tinha mandado em outro arquivo.
    pub duplicates: usize,
    /// Casadas sozinhas pelo valor e data.
    pub matched: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportDetail {
    pub import: Import,
    pub lines: Vec<Line>,
    /// Lançamentos da conta ainda sem par, para casar à mão.
    pub open: Vec<Open>,
}

async fn today(ctx: &mut Ctx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    Ok(agenda_repo::local_now(&mut ctx.tx, &tz).await?.0)
}

fn bad(e: &dom::StatementError) -> ApiError {
    ApiError::invalid("content", e.to_string())
}

/// Liga a linha ao lançamento: baixa o que estava em aberto na data do
/// extrato e marca como conciliado.
async fn link(ctx: &mut Ctx, line: &Line, t: &Open) -> ApiResult<()> {
    let sign = if t.direction == "in" { 1 } else { -1 };
    let acquirer = line.kind == "acquirer";
    if !acquirer && line.amount_cents != sign * t.net_cents {
        return Err(ApiError::rule(
            "O valor da linha não bate com o líquido do lançamento.",
        ));
    }
    if acquirer && line.gross_cents != Some(t.gross_cents) {
        return Err(ApiError::rule(
            "O bruto da maquininha não bate com o bruto da venda.",
        ));
    }
    if t.status == "open" {
        fin::settle(
            &mut ctx.tx,
            t.id,
            line.posted_on,
            Some(line.account_id),
            None,
        )
        .await?;
    }
    repo::set_line(
        &mut ctx.tx,
        line.id,
        "matched",
        Some(t.id),
        acquirer.then_some(t.fee_cents),
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    repo::set_reconciled(&mut ctx.tx, t.id, true).await?;
    Ok(())
}

#[utoipa::path(post, path = "/api/finance/statements", tag = "finance", request_body = ImportInput,
    responses((status = 201, body = ImportResult), (status = 400)))]
pub async fn import(
    mut ctx: Ctx,
    Json(i): Json<ImportInput>,
) -> ApiResult<(StatusCode, Json<ImportResult>)> {
    ctx.require(Module::Finance, Action::Edit)?;
    if i.kind != "bank" && i.kind != "acquirer" {
        return Err(ApiError::invalid(
            "kind",
            "Escolha extrato do banco ou maquininha.",
        ));
    }
    if i.content.len() > 3_000_000 {
        return Err(ApiError::invalid(
            "content",
            "Arquivo grande demais (até 3 MB).",
        ));
    }
    let accounts = fin::accounts(&mut ctx.tx).await?;
    let acc = accounts
        .iter()
        .find(|a| a.id == i.account_id && a.active)
        .ok_or_else(|| ApiError::invalid("account_id", "Conta não encontrada."))?;
    if acc.kind == "cash" {
        return Err(ApiError::invalid(
            "account_id",
            "Conta caixa não tem extrato: escolha a conta do banco ou da maquininha.",
        ));
    }
    let upper = i
        .content
        .get(..4000)
        .unwrap_or(&i.content)
        .to_ascii_uppercase();
    let ofx = upper.contains("<OFX") || upper.contains("<STMTTRN");
    let (format, lines): (&str, Vec<StatementLine>) = match (i.kind.as_str(), ofx) {
        ("bank", true) => ("ofx", dom::parse_ofx(&i.content).map_err(|e| bad(&e))?),
        ("bank", false) => ("csv", dom::parse_bank_csv(&i.content).map_err(|e| bad(&e))?),
        (_, true) => {
            return Err(ApiError::invalid(
                "content",
                "Arquivo OFX é extrato do banco. Da maquininha, use o CSV de vendas ou recebíveis.",
            ));
        }
        _ => (
            "csv",
            dom::parse_acquirer_csv(&i.content).map_err(|e| bad(&e))?,
        ),
    };
    let first = lines.iter().map(|l| l.posted_on).min();
    let last = lines.iter().map(|l| l.posted_on).max();
    let id = Uuid::now_v7();
    let file_name: String = i.file_name.trim().chars().take(200).collect();
    let by = Some(ctx.user.id.into_uuid());
    repo::insert_import(
        &mut ctx.tx,
        id,
        acc.id,
        &i.kind,
        format,
        &file_name,
        first,
        last,
        by,
    )
    .await?;
    let mut duplicates = 0;
    let mut kept: Vec<(Uuid, &StatementLine)> = Vec::new();
    for l in &lines {
        let lid = Uuid::now_v7();
        let inserted = repo::insert_line(
            &mut ctx.tx,
            &NewLine {
                id: lid,
                import_id: id,
                account_id: acc.id,
                kind: &i.kind,
                posted_on: l.posted_on,
                amount_cents: l.amount_cents,
                description: &l.description,
                reference: &l.reference,
                gross_cents: l.gross_cents,
                fee_cents: l.fee_cents,
                brand: &l.brand,
                installment: l.installment,
                installments: l.installments,
            },
        )
        .await?;
        if inserted {
            kept.push((lid, l));
        } else {
            duplicates += 1;
        }
    }
    // Sugestão automática pelo valor e data mais próxima.
    let mut matched = 0;
    if let (Some(f), Some(t)) = (first, last) {
        let acquirer = i.kind == "acquirer";
        let days = if acquirer { ACQUIRER_DAYS } else { BANK_DAYS };
        let open = repo::open_items(
            &mut ctx.tx,
            acc.id,
            f - Duration::days(days),
            t + Duration::days(days),
            acquirer,
        )
        .await?;
        let cands: Vec<Candidate<usize>> = open
            .iter()
            .enumerate()
            .map(|(k, o)| Candidate {
                key: k,
                amount_cents: if o.direction == "in" {
                    o.net_cents
                } else {
                    -o.net_cents
                },
                on: o.settled_on.unwrap_or(o.due_on),
                gross_cents: o.gross_cents,
                installment: o.installment,
            })
            .collect();
        let only: Vec<StatementLine> = kept.iter().map(|(_, l)| (*l).clone()).collect();
        let picks = dom::suggest(&only, &cands, days);
        for ((lid, _), pick) in kept.iter().zip(picks) {
            if let Some(k) = pick {
                let line = repo::lines(&mut ctx.tx, None, Some(*lid))
                    .await?
                    .pop()
                    .ok_or(ApiError::NotFound)?;
                link(&mut ctx, &line, &open[k]).await?;
                matched += 1;
            }
        }
    }
    ctx.audit(
        "finance.statement_imported",
        "statement_import",
        Some(id),
        NONE,
        Some(&serde_json::json!({
            "account": acc.name, "kind": i.kind, "format": format, "file": file_name,
            "lines": kept.len(), "duplicates": duplicates, "matched": matched
        })),
    )
    .await?;
    let import = repo::imports(&mut ctx.tx, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(ImportResult {
            import,
            duplicates,
            matched,
        }),
    ))
}

#[utoipa::path(get, path = "/api/finance/statements", tag = "finance",
    responses((status = 200, body = [Import])))]
pub async fn imports(mut ctx: Ctx) -> ApiResult<Json<Vec<Import>>> {
    ctx.require(Module::Finance, Action::ViewAll)?;
    Ok(Json(repo::imports(&mut ctx.tx, None).await?))
}

#[utoipa::path(get, path = "/api/finance/statements/{id}", tag = "finance",
    responses((status = 200, body = ImportDetail)))]
pub async fn import_detail(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ImportDetail>> {
    ctx.require(Module::Finance, Action::ViewAll)?;
    let import = repo::imports(&mut ctx.tx, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    let lines = repo::lines(&mut ctx.tx, Some(id), None).await?;
    let today = today(&mut ctx).await?;
    let f = import.first_on.unwrap_or(today) - Duration::days(15);
    let t = import.last_on.unwrap_or(today) + Duration::days(15);
    let open = repo::open_items(
        &mut ctx.tx,
        import.account_id,
        f,
        t,
        import.kind == "acquirer",
    )
    .await?;
    Ok(Json(ImportDetail {
        import,
        lines,
        open,
    }))
}

async fn locked_line(ctx: &mut Ctx, id: Uuid) -> ApiResult<Line> {
    repo::lock_line(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::lines(&mut ctx.tx, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MatchInput {
    pub transaction_id: Uuid,
}

#[utoipa::path(post, path = "/api/finance/statement-lines/{id}/match", tag = "finance", request_body = MatchInput,
    responses((status = 200, body = Line), (status = 409)))]
pub async fn match_line(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<MatchInput>,
) -> ApiResult<Json<Line>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let line = locked_line(&mut ctx, id).await?;
    if line.status != "pending" {
        return Err(ApiError::rule("Esta linha já foi conciliada ou ignorada."));
    }
    let open = repo::open_items(
        &mut ctx.tx,
        line.account_id,
        line.posted_on - Duration::days(400),
        line.posted_on + Duration::days(400),
        false,
    )
    .await?;
    let t = open
        .iter()
        .find(|o| o.id == i.transaction_id)
        .ok_or_else(|| ApiError::rule("Lançamento não encontrado nesta conta ou já conciliado."))?;
    link(&mut ctx, &line, t).await?;
    ctx.audit(
        "finance.statement_matched",
        "statement_line",
        Some(id),
        NONE,
        Some(&serde_json::json!({"transaction_id": t.id, "amount_cents": line.amount_cents})),
    )
    .await?;
    let l = repo::lines(&mut ctx.tx, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[utoipa::path(post, path = "/api/finance/statement-lines/{id}/unmatch", tag = "finance",
    responses((status = 200, body = Line)))]
pub async fn unmatch_line(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Line>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let line = locked_line(&mut ctx, id).await?;
    if line.status == "pending" {
        return Err(ApiError::rule("Esta linha ainda não foi conciliada."));
    }
    if let Some(t) = line.transaction_id {
        repo::set_reconciled(&mut ctx.tx, t, false).await?;
        if line.status == "created" {
            // O lançamento nasceu da linha: sai junto.
            fin::cancel_entry(&mut ctx.tx, t).await?;
        }
    }
    repo::set_line(&mut ctx.tx, id, "pending", None, None, None).await?;
    ctx.audit(
        "finance.statement_unmatched",
        "statement_line",
        Some(id),
        Some(&serde_json::json!({"status": line.status, "transaction_id": line.transaction_id})),
        NONE,
    )
    .await?;
    let l = repo::lines(&mut ctx.tx, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[utoipa::path(post, path = "/api/finance/statement-lines/{id}/ignore", tag = "finance",
    responses((status = 200, body = Line)))]
pub async fn ignore_line(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Line>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let line = locked_line(&mut ctx, id).await?;
    if line.status != "pending" {
        return Err(ApiError::rule("Esta linha já foi conciliada ou ignorada."));
    }
    repo::set_line(
        &mut ctx.tx,
        id,
        "ignored",
        None,
        None,
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    ctx.audit("finance.statement_ignored", "statement_line", Some(id), NONE,
        Some(&serde_json::json!({"description": line.description, "amount_cents": line.amount_cents}))).await?;
    let l = repo::lines(&mut ctx.tx, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateFromLine {
    pub category_id: Uuid,
    pub description: Option<String>,
}

/// Lançamento que só apareceu no banco (tarifa, Pix recebido sem comanda):
/// cria já baixado e conciliado.
#[utoipa::path(post, path = "/api/finance/statement-lines/{id}/create", tag = "finance", request_body = CreateFromLine,
    responses((status = 200, body = Line)))]
pub async fn create_from_line(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CreateFromLine>,
) -> ApiResult<Json<Line>> {
    ctx.require(Module::Finance, Action::Create)?;
    ctx.require(Module::Finance, Action::Edit)?;
    let line = locked_line(&mut ctx, id).await?;
    if line.status != "pending" {
        return Err(ApiError::rule("Esta linha já foi conciliada ou ignorada."));
    }
    if line.kind != "bank" {
        return Err(ApiError::rule(
            "Linha da maquininha casa com a venda; não vira lançamento novo.",
        ));
    }
    let direction = if line.amount_cents > 0 { "in" } else { "out" };
    let cat = fin::category(&mut ctx.tx, i.category_id)
        .await?
        .filter(|c| c.active)
        .ok_or_else(|| ApiError::invalid("category_id", "Categoria não encontrada."))?;
    if cat.direction != direction {
        return Err(ApiError::invalid(
            "category_id",
            if direction == "in" {
                "Escolha uma categoria de receita."
            } else {
                "Escolha uma categoria de despesa."
            },
        ));
    }
    let desc = i
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&line.description);
    let desc: String = if desc.is_empty() {
        cat.name.clone()
    } else {
        desc.chars().take(200).collect()
    };
    let tid = Uuid::now_v7();
    let unit = agenda_repo::default_unit(&mut ctx.tx).await?;
    fin::insert_transaction(
        &mut ctx.tx,
        &NewTransaction {
            id: tid,
            unit_id: unit,
            direction,
            description: &desc,
            category_id: Some(cat.id),
            account_id: Some(line.account_id),
            method_id: None,
            gross_cents: line.amount_cents.abs(),
            fee_cents: 0,
            due_on: line.posted_on,
            competence_on: line.posted_on,
            settled_on: Some(line.posted_on),
            order_id: None,
            payment_id: None,
            installment: 1,
            installments: 1,
            client_id: None,
            professional_id: None,
            created_by: Some(ctx.user.id.into_uuid()),
            kind: "entry",
            counterparty: "",
            notes: "Criado pela conciliação do extrato",
            document: &line.reference,
            recurrence_id: None,
            transfer_id: None,
            cash_session_id: None,
        },
    )
    .await?;
    repo::set_line(
        &mut ctx.tx,
        id,
        "created",
        Some(tid),
        None,
        Some(ctx.user.id.into_uuid()),
    )
    .await?;
    repo::set_reconciled(&mut ctx.tx, tid, true).await?;
    ctx.audit(
        "finance.statement_entry_created",
        "statement_line",
        Some(id),
        NONE,
        Some(&serde_json::json!({"transaction_id": tid, "category": cat.name, "amount_cents": line.amount_cents})),
    )
    .await?;
    let l = repo::lines(&mut ctx.tx, None, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DivQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DivReport {
    pub rows: Vec<Divergence>,
    /// Cobrado a mais (positivo) ou a menos no período.
    pub diff_cents: i64,
}

#[utoipa::path(get, path = "/api/finance/fee-divergences", tag = "finance", params(DivQuery),
    responses((status = 200, body = DivReport)))]
pub async fn divergences(mut ctx: Ctx, Query(q): Query<DivQuery>) -> ApiResult<Json<DivReport>> {
    ctx.require(Module::Finance, Action::ViewAll)?;
    let today = today(&mut ctx).await?;
    let from = q.from.unwrap_or(today - Duration::days(90));
    let to = q.to.unwrap_or(today + Duration::days(400));
    let rows = repo::divergences(&mut ctx.tx, from, to).await?;
    let diff_cents = rows.iter().map(|r| r.diff_cents).sum();
    Ok(Json(DivReport { rows, diff_cents }))
}
