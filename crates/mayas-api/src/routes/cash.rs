//! Caixa por operador (FN-04, FN-05, FN-06): abrir com fundo de troco,
//! suprimento, sangria, fechamento cego com conferência por forma de
//! pagamento, relatório de quebras e conferência do gerente.

use axum::http::StatusCode;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::cash::{self as repo, CloseRow, Flow, Session, SessionFilter};
use mayas_db::repo::finance::{self, Entry, EntryFilter, NewTransaction, PaymentMethod};
use mayas_domain::access::{Action, Module};
use mayas_domain::finance::{self as dom, FinanceError};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::finance::{fin_error, insert_transfer};
use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

#[derive(Debug, Serialize, ToSchema)]
pub struct CashDetail {
    pub session: Session,
    /// Movimento por forma. Vazio no fechamento cego para quem não confere caixas.
    pub flows: Vec<Flow>,
    /// Esperado em dinheiro na gaveta (oculto no fechamento cego).
    pub expected_cash_cents: Option<i64>,
    pub blind: bool,
    pub entries: Vec<Entry>,
    /// Formas para a contagem do fechamento.
    pub methods: Vec<PaymentMethod>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashCurrent {
    pub detail: Option<CashDetail>,
    pub require_open_cash: bool,
}

fn can_see_all(ctx: &Ctx) -> bool {
    ctx.can(Module::Cash, Action::ViewAll) || ctx.can(Module::Cash, Action::Special)
}

fn expected_cash(s: &Session, flows: &[Flow]) -> i64 {
    let c = flows.iter().find(|f| f.key == "cash");
    dom::cash_expected(
        s.opening_cents,
        c.map_or(0, |f| f.supplies_cents),
        c.map_or(0, |f| f.bleeds_cents),
        c.map_or(0, |f| f.in_cents),
        c.map_or(0, |f| f.out_cents),
    )
}

async fn detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<CashDetail> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let session = repo::get(&mut ctx.tx, &tz, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let me = ctx.user.id.into_uuid();
    if session.operator_id != me && !can_see_all(ctx) {
        return Err(ApiError::NotFound);
    }
    ctx.check_unit(session.unit_id)?;
    let rules = finance::rules(&mut ctx.tx).await?;
    let blind = rules.blind_close && session.status == "open" && !can_see_all(ctx);
    let flows = repo::flows(&mut ctx.tx, id).await?;
    let expected = expected_cash(&session, &flows);
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let f = EntryFilter {
        cash_session_id: Some(id),
        limit: Some(500),
        ..EntryFilter::default()
    };
    let mut entries = finance::entries(&mut ctx.tx, today, &f, None).await?;
    if blind {
        // No cego, o operador vê os próprios movimentos de gaveta, não o total das vendas.
        entries.retain(|e| e.kind == "supply" || e.kind == "bleed");
    }
    let methods = finance::payment_methods(&mut ctx.tx, true).await?;
    Ok(CashDetail {
        session,
        flows: if blind { Vec::new() } else { flows },
        expected_cash_cents: (!blind).then_some(expected),
        blind,
        entries,
        methods,
    })
}

#[utoipa::path(get, path = "/api/cash/current", tag = "cash", responses((status = 200, body = CashCurrent)))]
pub async fn current(mut ctx: Ctx) -> ApiResult<Json<CashCurrent>> {
    ctx.require(Module::Cash, Action::Access)?;
    let rules = finance::rules(&mut ctx.tx).await?;
    let id = repo::open_of(&mut ctx.tx, ctx.user.id.into_uuid()).await?;
    let detail = match id {
        Some(id) => Some(detail(&mut ctx, id).await?),
        None => None,
    };
    Ok(Json(CashCurrent {
        detail,
        require_open_cash: rules.require_open_cash,
    }))
}

#[utoipa::path(get, path = "/api/cash/sessions", tag = "cash", params(SessionFilter), responses((status = 200, body = [Session])))]
pub async fn list(
    mut ctx: Ctx,
    Query(mut f): Query<SessionFilter>,
) -> ApiResult<Json<Vec<Session>>> {
    ctx.require(Module::Cash, Action::Access)?;
    if !can_see_all(&ctx) {
        f.operator_id = Some(ctx.user.id.into_uuid());
    }
    f.unit_id = ctx.unit_filter(f.unit_id).await?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    Ok(Json(repo::list(&mut ctx.tx, &tz, &f, None).await?))
}

#[utoipa::path(get, path = "/api/cash/sessions/{id}", tag = "cash", responses((status = 200, body = CashDetail)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<CashDetail>> {
    ctx.require(Module::Cash, Action::Access)?;
    Ok(Json(detail(&mut ctx, id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OpenInput {
    /// Conta do tipo caixa (gaveta). Padrão: a primeira conta caixa ativa.
    pub account_id: Option<Uuid>,
    /// Fundo de troco contado na abertura.
    #[serde(default)]
    pub opening_cents: i64,
}

#[utoipa::path(post, path = "/api/cash/sessions", tag = "cash", request_body = OpenInput,
    responses((status = 201, body = CashDetail), (status = 409)))]
pub async fn open(
    mut ctx: Ctx,
    Json(i): Json<OpenInput>,
) -> ApiResult<(StatusCode, Json<CashDetail>)> {
    ctx.require(Module::Cash, Action::Create)?;
    if i.opening_cents < 0 {
        return Err(ApiError::invalid(
            "opening_cents",
            "O fundo de troco não pode ser negativo.",
        ));
    }
    let rules = finance::rules(&mut ctx.tx).await?;
    let me = ctx.user.id.into_uuid();
    let unit = ctx.unit().await?;
    let mine = repo::open_of(&mut ctx.tx, me).await?.is_some();
    let others = repo::others_open(&mut ctx.tx, unit, me).await?;
    rules.check_open(mine, others).map_err(fin_error)?;
    let accounts = finance::accounts(&mut ctx.tx).await?;
    let account = match i.account_id {
        Some(a) => accounts.iter().find(|x| x.id == a && x.active),
        None => accounts.iter().find(|x| x.kind == "cash" && x.active),
    }
    .ok_or_else(|| {
        ApiError::invalid(
            "account_id",
            "Cadastre uma conta do tipo caixa em Configurações > Financeiro.",
        )
    })?;
    if account.kind != "cash" {
        return Err(ApiError::invalid(
            "account_id",
            "Escolha uma conta do tipo caixa.",
        ));
    }
    let id = Uuid::now_v7();
    repo::open(&mut ctx.tx, id, unit, account.id, me, i.opening_cents).await?;
    ctx.audit(
        "cash.opened",
        "cash_session",
        Some(id),
        NONE,
        Some(&serde_json::json!({"account": account.name, "opening_cents": i.opening_cents})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

async fn own_open(ctx: &mut Ctx, id: Uuid) -> ApiResult<Session> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let s = repo::get(&mut ctx.tx, &tz, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if s.operator_id != ctx.user.id.into_uuid() && !ctx.can(Module::Cash, Action::Special) {
        return Err(ApiError::Forbidden);
    }
    if s.status != "open" {
        return Err(fin_error(FinanceError::CashClosed));
    }
    Ok(s)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveInput {
    /// `supply` (suprimento, entra na gaveta) ou `bleed` (sangria, sai da gaveta).
    pub kind: String,
    pub amount_cents: i64,
    pub reason: String,
    /// Conta de origem do suprimento ou destino da sangria (ex.: cofre, banco).
    pub other_account_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/cash/sessions/{id}/moves", tag = "cash", request_body = MoveInput,
    responses((status = 201, body = CashDetail), (status = 409)))]
pub async fn add_move(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<MoveInput>,
) -> ApiResult<(StatusCode, Json<CashDetail>)> {
    ctx.require(Module::Cash, Action::Create)?;
    let s = own_open(&mut ctx, id).await?;
    if i.kind != "supply" && i.kind != "bleed" {
        return Err(ApiError::invalid("kind", "Escolha suprimento ou sangria."));
    }
    if i.amount_cents <= 0 {
        return Err(ApiError::invalid(
            "amount_cents",
            "O valor precisa ser maior que zero.",
        ));
    }
    let reason = i.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::invalid("reason", "Informe o motivo."));
    }
    if i.kind == "bleed" {
        let flows = repo::flows(&mut ctx.tx, id).await?;
        let available = expected_cash(&s, &flows);
        if i.amount_cents > available {
            return Err(fin_error(FinanceError::BleedAboveCash(available)));
        }
    }
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
    let by = Some(ctx.user.id.into_uuid());
    let label = if i.kind == "supply" {
        format!("Suprimento: {reason}")
    } else {
        format!("Sangria: {reason}")
    };
    if let Some(other) = i.other_account_id {
        if other == s.account_id {
            return Err(fin_error(FinanceError::SameAccount));
        }
        finance::accounts(&mut ctx.tx)
            .await?
            .iter()
            .find(|a| a.id == other && a.active)
            .ok_or_else(|| ApiError::invalid("other_account_id", "Conta não encontrada."))?;
        let mine = (s.account_id, i.kind.as_str(), Some(id));
        let theirs = (other, "transfer", None);
        let (from, to) = if i.kind == "supply" {
            (theirs, mine)
        } else {
            (mine, theirs)
        };
        insert_transfer(
            &mut ctx.tx,
            s.unit_id,
            from,
            to,
            i.amount_cents,
            today,
            &label,
            by,
        )
        .await?;
    } else {
        finance::insert_transaction(
            &mut ctx.tx,
            &NewTransaction {
                id: Uuid::now_v7(),
                unit_id: s.unit_id,
                direction: if i.kind == "supply" { "in" } else { "out" },
                description: &label,
                category_id: None,
                account_id: Some(s.account_id),
                method_id: None,
                gross_cents: i.amount_cents,
                fee_cents: 0,
                due_on: today,
                competence_on: today,
                settled_on: Some(today),
                order_id: None,
                payment_id: None,
                installment: 1,
                installments: 1,
                client_id: None,
                professional_id: None,
                created_by: by,
                kind: &i.kind,
                counterparty: "",
                notes: "",
                document: "",
                recurrence_id: None,
                transfer_id: None,
                cash_session_id: Some(id),
            },
        )
        .await?;
    }
    ctx.audit(if i.kind == "supply" { "cash.supply" } else { "cash.bleed" }, "cash_session", Some(id), NONE,
        Some(&serde_json::json!({"amount_cents": i.amount_cents, "reason": reason, "other_account_id": i.other_account_id})))
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CountInput {
    /// `cash` ou o id da forma de pagamento.
    pub key: String,
    pub counted_cents: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CloseInput {
    pub counted: Vec<CountInput>,
    #[serde(default)]
    pub notes: String,
}

/// Fechamento (FN-04/FN-05): o operador informa o contado; só depois o
/// sistema mostra o esperado e as diferenças.
#[utoipa::path(post, path = "/api/cash/sessions/{id}/close", tag = "cash", request_body = CloseInput,
    responses((status = 200, body = CashDetail), (status = 409)))]
pub async fn close(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CloseInput>,
) -> ApiResult<Json<CashDetail>> {
    ctx.require(Module::Cash, Action::Create)?;
    let s = own_open(&mut ctx, id).await?;
    if i.counted.iter().any(|c| c.counted_cents < 0) {
        return Err(ApiError::invalid(
            "counted",
            "Valores contados não podem ser negativos.",
        ));
    }
    let flows = repo::flows(&mut ctx.tx, id).await?;
    let methods = finance::payment_methods(&mut ctx.tx, false).await?;
    let label = |k: &str| -> String {
        if k == "cash" {
            "Dinheiro".into()
        } else {
            methods
                .iter()
                .find(|m| m.id.to_string() == k)
                .map_or_else(|| "Outra forma".into(), |m| m.name.clone())
        }
    };
    let mut expected: Vec<(String, i64)> = vec![("cash".into(), expected_cash(&s, &flows))];
    expected.extend(
        flows
            .iter()
            .filter(|f| f.key != "cash")
            .map(|f| (f.key.clone(), f.in_cents - f.out_cents)),
    );
    let counted: Vec<(String, i64)> = i
        .counted
        .iter()
        .map(|c| (c.key.clone(), c.counted_cents))
        .collect();
    if counted
        .iter()
        .any(|(k, _)| k != "cash" && !methods.iter().any(|m| m.id.to_string() == *k))
    {
        return Err(ApiError::invalid(
            "counted",
            "Forma de pagamento desconhecida na contagem.",
        ));
    }
    let lines: Vec<CloseRow> = dom::close(&expected, &counted)
        .into_iter()
        .filter(|l| l.key == "cash" || l.expected_cents != 0 || l.counted_cents != 0)
        .map(|l| CloseRow {
            label: label(&l.key),
            key: l.key,
            expected_cents: l.expected_cents,
            counted_cents: l.counted_cents,
            diff_cents: l.diff_cents,
        })
        .collect();
    let mut lines = lines;
    lines.sort_by_key(|l| l.key != "cash");
    let diff: i64 = lines.iter().map(|l| l.diff_cents).sum();
    repo::close(
        &mut ctx.tx,
        id,
        ctx.user.id.into_uuid(),
        &lines,
        diff,
        i.notes.trim(),
    )
    .await?;
    // Quebra ou sobra do dinheiro ajusta o saldo da gaveta (cartões e Pix só apontam divergência).
    if let Some(cash_diff) = lines
        .iter()
        .find(|l| l.key == "cash")
        .map(|l| l.diff_cents)
        .filter(|d| *d != 0)
    {
        let tz = agenda_repo::timezone(&mut ctx.tx).await?;
        let today = agenda_repo::local_now(&mut ctx.tx, &tz).await?.0;
        let label = if cash_diff < 0 {
            "Quebra de caixa"
        } else {
            "Sobra de caixa"
        };
        let desc = format!("{label} · {}", s.operator_name);
        finance::insert_transaction(
            &mut ctx.tx,
            &NewTransaction {
                id: Uuid::now_v7(),
                unit_id: s.unit_id,
                direction: if cash_diff < 0 { "out" } else { "in" },
                description: &desc,
                category_id: None,
                account_id: Some(s.account_id),
                method_id: None,
                gross_cents: cash_diff.abs(),
                fee_cents: 0,
                due_on: today,
                competence_on: today,
                settled_on: Some(today),
                order_id: None,
                payment_id: None,
                installment: 1,
                installments: 1,
                client_id: None,
                professional_id: None,
                created_by: Some(ctx.user.id.into_uuid()),
                kind: "adjust",
                counterparty: "",
                notes: i.notes.trim(),
                document: "",
                recurrence_id: None,
                transfer_id: None,
                cash_session_id: Some(id),
            },
        )
        .await?;
    }
    ctx.audit(
        "cash.closed",
        "cash_session",
        Some(id),
        NONE,
        Some(&serde_json::json!({"diff_cents": diff, "lines": lines})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/cash/sessions/{id}/check", tag = "cash", responses((status = 200, body = CashDetail), (status = 409)))]
pub async fn check(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<CashDetail>> {
    ctx.require(Module::Cash, Action::Special)?;
    repo::check(&mut ctx.tx, id, ctx.user.id.into_uuid()).await?;
    ctx.audit("cash.checked", "cash_session", Some(id), NONE, NONE)
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/cash/sessions/{id}/reopen", tag = "cash", responses((status = 200, body = CashDetail), (status = 409)))]
pub async fn reopen(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<CashDetail>> {
    ctx.require(Module::Cash, Action::Special)?;
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let s = repo::get(&mut ctx.tx, &tz, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::reopen(&mut ctx.tx, id).await.map_err(|e| match e {
        mayas_db::DbError::Conflict => {
            ApiError::rule("O operador já abriu outro caixa ou este não está fechado.")
        }
        e => e.into(),
    })?;
    ctx.audit(
        "cash.reopened",
        "cash_session",
        Some(id),
        Some(&serde_json::json!({"diff_cents": s.diff_cents, "lines": s.lines.0})),
        NONE,
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}
