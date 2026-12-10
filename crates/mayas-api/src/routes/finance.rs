//! Financeiro (FN-01 a FN-03, FN-06, FN-07): contas, formas de pagamento,
//! categorias, contas a receber e a pagar com recorrência, vales,
//! transferências, regras e cobranças Pix.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::finance::{
    self as repo, Account, AccountFields, Category, CategoryFields, Entry, EntryEdit, EntryFilter,
    MethodFields, NewTransaction, PaymentMethod, Summary,
};
use mayas_db::repo::{cash, orders, pix, professionals};
use mayas_domain::access::{Action, Module};
use mayas_domain::finance::{self as dom, FinanceError, FinanceRules, Frequency};
use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

pub(crate) fn fin_error(e: FinanceError) -> ApiError {
    match e {
        FinanceError::NonPositive | FinanceError::FeeAboveGross => {
            ApiError::invalid("gross_cents", e.to_string())
        }
        FinanceError::SameAccount => ApiError::invalid("to_account_id", e.to_string()),
        FinanceError::BadRecurrence => ApiError::invalid("recurrence", e.to_string()),
        _ => ApiError::rule(e.to_string()),
    }
}

async fn today(ctx: &mut Ctx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    Ok(agenda_repo::local_now(&mut ctx.tx, &tz).await?.0)
}

fn name(s: &str, field: &'static str, max: usize) -> ApiResult<String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > max {
        return Err(ApiError::invalid(
            field,
            format!("Informe um nome de até {max} caracteres."),
        ));
    }
    Ok(s.to_string())
}

// ---- Contas ----

#[utoipa::path(get, path = "/api/finance/accounts", tag = "finance", responses((status = 200, body = [Account])))]
pub async fn accounts(mut ctx: Ctx) -> ApiResult<Json<Vec<Account>>> {
    if !ctx.can(Module::Finance, Action::Access) && !ctx.can(Module::Cash, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(repo::accounts(&mut ctx.tx).await?))
}

fn check_ledger(code: Option<&str>) -> ApiResult<()> {
    if let Some(c) = code
        && (c.trim().chars().count() > 30
            || !c
                .trim()
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ".-/".contains(ch)))
    {
        return Err(ApiError::invalid(
            "ledger_code",
            "Código contábil com até 30 letras, números, ponto ou traço.",
        ));
    }
    Ok(())
}

fn check_plan(f: &CategoryFields) -> ApiResult<()> {
    check_ledger(f.ledger_code.as_deref())?;
    if let Some(g) = &f.dre_group
        && mayas_domain::fiscal::DreGroup::parse(g).is_none()
    {
        return Err(ApiError::invalid("dre_group", "Linha da DRE inválida."));
    }
    Ok(())
}

fn check_account(f: &AccountFields) -> ApiResult<()> {
    name(&f.name, "name", 80)?;
    check_ledger(f.ledger_code.as_deref())?;
    if !["cash", "bank", "acquirer", "other"].contains(&f.kind.as_str()) {
        return Err(ApiError::invalid("kind", "Tipo de conta inválido."));
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/finance/accounts", tag = "finance", request_body = AccountFields,
    responses((status = 201, body = [Account])))]
pub async fn create_account(
    mut ctx: Ctx,
    Json(f): Json<AccountFields>,
) -> ApiResult<(StatusCode, Json<Vec<Account>>)> {
    ctx.require(Module::Finance, Action::Edit)?;
    check_account(&f)?;
    let id = Uuid::now_v7();
    repo::insert_account(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.account_created",
        "finance_account",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": f.name, "kind": f.kind})),
    )
    .await?;
    let v = repo::accounts(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[utoipa::path(put, path = "/api/finance/accounts/{id}", tag = "finance", request_body = AccountFields,
    responses((status = 200, body = [Account])))]
pub async fn update_account(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(f): Json<AccountFields>,
) -> ApiResult<Json<Vec<Account>>> {
    ctx.require(Module::Finance, Action::Edit)?;
    check_account(&f)?;
    repo::update_account(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.account_updated",
        "finance_account",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": f.name, "active": f.active})),
    )
    .await?;
    let v = repo::accounts(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(delete, path = "/api/finance/accounts/{id}", tag = "finance", responses((status = 204), (status = 409)))]
pub async fn delete_account(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Finance, Action::Delete)?;
    if repo::account_usage(&mut ctx.tx, id).await? > 0 {
        return Err(ApiError::rule(
            "A conta tem lançamentos, formas de pagamento ou caixa aberto. Desative em vez de excluir.",
        ));
    }
    repo::delete_account(&mut ctx.tx, id).await?;
    ctx.audit(
        "finance.account_deleted",
        "finance_account",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Formas de pagamento ----

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MethodQuery {
    /// Inclui as inativas (tela de configuração).
    #[serde(default)]
    pub all: bool,
}

#[utoipa::path(get, path = "/api/finance/payment-methods", tag = "finance", params(MethodQuery),
    responses((status = 200, body = [PaymentMethod])))]
pub async fn payment_methods(
    mut ctx: Ctx,
    Query(q): Query<MethodQuery>,
) -> ApiResult<Json<Vec<PaymentMethod>>> {
    if !ctx.can(Module::Sales, Action::Access)
        && !ctx.can(Module::Finance, Action::Access)
        && !ctx.can(Module::Cash, Action::Access)
    {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(repo::payment_methods(&mut ctx.tx, !q.all).await?))
}

fn check_method(f: &MethodFields) -> ApiResult<()> {
    name(&f.name, "name", 60)?;
    if ![
        "cash", "pix", "debit", "credit", "voucher", "transfer", "exchange", "other",
    ]
    .contains(&f.kind.as_str())
    {
        return Err(ApiError::invalid("kind", "Tipo de forma inválido."));
    }
    if !(0..=120).contains(&f.settle_days) {
        return Err(ApiError::invalid(
            "settle_days",
            "Prazo de recebimento entre 0 e 120 dias.",
        ));
    }
    if !(1..=24).contains(&f.max_installments) {
        return Err(ApiError::invalid(
            "max_installments",
            "Parcelas entre 1 e 24.",
        ));
    }
    let mut last = 0;
    for (n, bp) in &f.fees {
        if *n <= last || i32::from(*n) > f.max_installments || !(0..=3000).contains(bp) {
            return Err(ApiError::invalid(
                "fees",
                "Faixas de taxa em ordem crescente de parcelas, até o máximo, com taxa entre 0% e 30%.",
            ));
        }
        last = *n;
    }
    if f.kind == "cash" && (f.settle_days != 0 || !f.fees.is_empty() || f.max_installments != 1) {
        return Err(ApiError::invalid(
            "kind",
            "Dinheiro entra na hora, sem taxa nem parcelas.",
        ));
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/finance/payment-methods", tag = "finance", request_body = MethodFields,
    responses((status = 201, body = [PaymentMethod])))]
pub async fn create_method(
    mut ctx: Ctx,
    Json(f): Json<MethodFields>,
) -> ApiResult<(StatusCode, Json<Vec<PaymentMethod>>)> {
    ctx.require(Module::Finance, Action::Edit)?;
    check_method(&f)?;
    let id = Uuid::now_v7();
    repo::insert_method(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.method_created",
        "payment_method",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": f.name, "kind": f.kind, "fees": f.fees})),
    )
    .await?;
    let v = repo::payment_methods(&mut ctx.tx, false).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[utoipa::path(put, path = "/api/finance/payment-methods/{id}", tag = "finance", request_body = MethodFields,
    responses((status = 200, body = [PaymentMethod])))]
pub async fn update_method(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(f): Json<MethodFields>,
) -> ApiResult<Json<Vec<PaymentMethod>>> {
    ctx.require(Module::Finance, Action::Edit)?;
    check_method(&f)?;
    let before = repo::payment_method(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::update_method(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.method_updated",
        "payment_method",
        Some(id),
        Some(&serde_json::json!({"name": before.name, "fees": before.fees.0, "settle_days": before.settle_days, "active": before.active})),
        Some(&serde_json::json!({"name": f.name, "fees": f.fees, "settle_days": f.settle_days, "active": f.active})),
    )
    .await?;
    let v = repo::payment_methods(&mut ctx.tx, false).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(delete, path = "/api/finance/payment-methods/{id}", tag = "finance", responses((status = 204)))]
pub async fn delete_method(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Finance, Action::Delete)?;
    repo::delete_method(&mut ctx.tx, id).await?;
    ctx.audit(
        "finance.method_deleted",
        "payment_method",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Categorias ----

#[utoipa::path(get, path = "/api/finance/categories", tag = "finance", responses((status = 200, body = [Category])))]
pub async fn categories(mut ctx: Ctx) -> ApiResult<Json<Vec<Category>>> {
    if !ctx.can(Module::Finance, Action::Access) && !ctx.can(Module::Cash, Action::Access) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(repo::categories(&mut ctx.tx).await?))
}

#[utoipa::path(post, path = "/api/finance/categories", tag = "finance", request_body = CategoryFields,
    responses((status = 201, body = [Category])))]
pub async fn create_category(
    mut ctx: Ctx,
    Json(f): Json<CategoryFields>,
) -> ApiResult<(StatusCode, Json<Vec<Category>>)> {
    ctx.require(Module::Finance, Action::Edit)?;
    name(&f.name, "name", 80)?;
    check_plan(&f)?;
    if f.direction != "in" && f.direction != "out" {
        return Err(ApiError::invalid(
            "direction",
            "Escolha receita ou despesa.",
        ));
    }
    let id = Uuid::now_v7();
    repo::insert_category(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.category_created",
        "finance_category",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": f.name, "direction": f.direction})),
    )
    .await?;
    let v = repo::categories(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[utoipa::path(put, path = "/api/finance/categories/{id}", tag = "finance", request_body = CategoryFields,
    responses((status = 200, body = [Category])))]
pub async fn update_category(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(f): Json<CategoryFields>,
) -> ApiResult<Json<Vec<Category>>> {
    ctx.require(Module::Finance, Action::Edit)?;
    name(&f.name, "name", 80)?;
    check_plan(&f)?;
    let c = repo::category(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if c.system_key.is_some() && !f.active {
        return Err(ApiError::rule(
            "Categoria usada pelo sistema não pode ser desativada.",
        ));
    }
    repo::update_category(&mut ctx.tx, id, &f).await?;
    ctx.audit(
        "finance.category_updated",
        "finance_category",
        Some(id),
        Some(&serde_json::json!({"name": c.name})),
        Some(&serde_json::json!({"name": f.name, "active": f.active, "dre_group": f.dre_group, "fixed": f.fixed, "ledger_code": f.ledger_code})),
    )
    .await?;
    let v = repo::categories(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(delete, path = "/api/finance/categories/{id}", tag = "finance", responses((status = 204), (status = 409)))]
pub async fn delete_category(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Finance, Action::Delete)?;
    let c = repo::category(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if c.system_key.is_some() {
        return Err(ApiError::rule(
            "Categoria usada pelo sistema não pode ser excluída.",
        ));
    }
    let used = repo::categories(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|x| x.id == id)
        .map_or(0, |x| x.uses);
    if used > 0 {
        return Err(ApiError::rule(
            "A categoria tem lançamentos. Desative em vez de excluir.",
        ));
    }
    repo::delete_category(&mut ctx.tx, id).await?;
    ctx.audit(
        "finance.category_deleted",
        "finance_category",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Lançamentos ----

#[utoipa::path(get, path = "/api/finance/entries", tag = "finance", params(EntryFilter), responses((status = 200, body = [Entry])))]
pub async fn entries(mut ctx: Ctx, Query(f): Query<EntryFilter>) -> ApiResult<Json<Vec<Entry>>> {
    ctx.require(Module::Finance, Action::Access)?;
    let today = today(&mut ctx).await?;
    Ok(Json(repo::entries(&mut ctx.tx, today, &f, None).await?))
}

#[utoipa::path(get, path = "/api/finance/entries/{id}", tag = "finance", responses((status = 200, body = Entry)))]
pub async fn entry(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Entry>> {
    ctx.require(Module::Finance, Action::Access)?;
    let today = today(&mut ctx).await?;
    Ok(Json(
        repo::entry(&mut ctx.tx, today, id)
            .await?
            .ok_or(ApiError::NotFound)?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RecurrenceInput {
    /// `weekly`, `monthly` ou `yearly`.
    #[schema(value_type = String)]
    pub frequency: Frequency,
    #[serde(default = "one")]
    pub interval: u8,
    pub count: u16,
}
const fn one() -> u8 {
    1
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EntryInput {
    /// `entry` (receita/despesa), `advance` (vale) ou `adjust` (organizacional, sem mover conta).
    #[serde(default = "entry_kind")]
    pub kind: String,
    /// `in` ou `out` (vale é sempre `out`).
    pub direction: String,
    pub description: String,
    pub category_id: Option<Uuid>,
    pub account_id: Option<Uuid>,
    pub method_id: Option<Uuid>,
    pub gross_cents: i64,
    #[serde(default)]
    pub fee_cents: i64,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: Date,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub competence_on: Option<Date>,
    /// Já pago/recebido nesta data.
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub settled_on: Option<Date>,
    #[serde(default)]
    pub counterparty: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub document: String,
    pub professional_id: Option<Uuid>,
    pub client_id: Option<Uuid>,
    pub recurrence: Option<RecurrenceInput>,
}
fn entry_kind() -> String {
    "entry".into()
}

/// Vale descontado ou pagamento de comissão só muda pelo fechamento.
async fn closing_guard(ctx: &mut Ctx, id: Uuid) -> ApiResult<()> {
    if let Some(n) = mayas_db::repo::commissions::transaction_closing(&mut ctx.tx, id).await? {
        return Err(ApiError::rule(format!(
            "Este lançamento está no fechamento de comissões nº {n}. Desfaça o pagamento ou cancele o fechamento primeiro."
        )));
    }
    Ok(())
}

/// Conta a pagar de compra muda pela compra (valor e cancelamento).
async fn purchase_guard(ctx: &mut Ctx, id: Uuid) -> ApiResult<()> {
    let n: Option<i32> = sqlx::query_scalar(
        "SELECT p.number FROM transactions t JOIN purchases p ON p.id = t.purchase_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    if let Some(n) = n {
        return Err(ApiError::rule(format!(
            "Esta conta veio da compra nº {n}. Para mudar valor ou cancelar, cancele a compra no Estoque."
        )));
    }
    Ok(())
}

/// Caixa do operador em que um lançamento em dinheiro deve entrar.
pub(crate) async fn cash_link(
    ctx: &mut Ctx,
    account: Option<Uuid>,
    settled: bool,
    rules: &FinanceRules,
) -> ApiResult<Option<Uuid>> {
    let Some(acc) = account.filter(|_| settled) else {
        return Ok(None);
    };
    let accounts = repo::accounts(&mut ctx.tx).await?;
    let Some(a) = accounts.iter().find(|a| a.id == acc) else {
        return Err(ApiError::invalid("account_id", "Conta não encontrada."));
    };
    if a.kind != "cash" {
        return Ok(None);
    }
    let me = ctx.user.id.into_uuid();
    let Some(sid) = cash::open_of(&mut ctx.tx, me).await? else {
        if rules.require_open_cash {
            return Err(fin_error(FinanceError::CashClosed));
        }
        return Ok(None);
    };
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let s = cash::get(&mut ctx.tx, &tz, sid)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((s.account_id == acc).then_some(sid))
}

#[utoipa::path(post, path = "/api/finance/entries", tag = "finance", request_body = EntryInput,
    responses((status = 201, body = [Entry]), (status = 400), (status = 409)))]
pub async fn create_entry(
    mut ctx: Ctx,
    Json(i): Json<EntryInput>,
) -> ApiResult<(StatusCode, Json<Vec<Entry>>)> {
    ctx.require(Module::Finance, Action::Create)?;
    let special = ctx.can(Module::Finance, Action::Special);
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    let description = i.description.trim();
    if description.is_empty() || description.chars().count() > 160 {
        return Err(ApiError::invalid(
            "description",
            "Descreva o lançamento (até 160 caracteres).",
        ));
    }
    if !["entry", "advance", "adjust"].contains(&i.kind.as_str()) {
        return Err(ApiError::invalid("kind", "Tipo de lançamento inválido."));
    }
    let direction = if i.kind == "advance" {
        "out"
    } else {
        i.direction.as_str()
    };
    if direction != "in" && direction != "out" {
        return Err(ApiError::invalid(
            "direction",
            "Escolha receita ou despesa.",
        ));
    }
    dom::net(i.gross_cents, i.fee_cents).map_err(fin_error)?;
    let mut category = i.category_id;
    if i.kind == "advance" {
        let Some(p) = i.professional_id else {
            return Err(ApiError::invalid(
                "professional_id",
                "Escolha a profissional que recebe o vale.",
            ));
        };
        professionals::get(&mut ctx.tx, p.into())
            .await?
            .ok_or_else(|| ApiError::invalid("professional_id", "Profissional não encontrada."))?;
        if category.is_none() {
            category = repo::category_by_key(&mut ctx.tx, "advances").await?;
        }
    }
    if let Some(c) = category {
        let c = repo::category(&mut ctx.tx, c)
            .await?
            .ok_or_else(|| ApiError::invalid("category_id", "Categoria não encontrada."))?;
        if c.direction != direction {
            return Err(ApiError::invalid(
                "category_id",
                "A categoria não combina com o tipo (receita ou despesa).",
            ));
        }
    }
    let account = if i.kind == "adjust" {
        None
    } else {
        i.account_id
    };
    let settled_on = if i.kind == "adjust" {
        Some(i.settled_on.unwrap_or(i.due_on))
    } else {
        i.settled_on
    };
    rules
        .check_date(today, i.due_on, special)
        .map_err(fin_error)?;
    if let Some(s) = settled_on {
        rules.check_date(today, s, special).map_err(fin_error)?;
        if s > today {
            return Err(ApiError::invalid(
                "settled_on",
                "A baixa não pode ser em data futura.",
            ));
        }
    }
    let dates = match &i.recurrence {
        Some(r) => {
            dom::recurrence(i.due_on, r.frequency, r.interval, r.count).map_err(fin_error)?
        }
        None => vec![i.due_on],
    };
    let recurrence_id = (dates.len() > 1).then(Uuid::now_v7);
    let session = cash_link(&mut ctx, account, settled_on.is_some(), &rules).await?;
    let unit = agenda_repo::default_unit(&mut ctx.tx).await?;
    let by = Some(ctx.user.id.into_uuid());
    let n = i32::try_from(dates.len()).unwrap_or(1);
    let mut ids = Vec::new();
    for (k, due) in dates.iter().enumerate() {
        let id = Uuid::now_v7();
        let first = k == 0;
        let competence = i
            .competence_on
            .map_or(*due, |c| if first { c } else { *due });
        repo::insert_transaction(
            &mut ctx.tx,
            &NewTransaction {
                id,
                unit_id: unit,
                direction,
                description,
                category_id: category,
                account_id: account,
                method_id: i.method_id,
                gross_cents: i.gross_cents,
                fee_cents: i.fee_cents,
                due_on: *due,
                competence_on: competence,
                // Só a primeira de uma série pode nascer paga.
                settled_on: if first { settled_on } else { None },
                order_id: None,
                payment_id: None,
                installment: i32::try_from(k + 1).unwrap_or(1),
                installments: n,
                client_id: i.client_id,
                professional_id: i.professional_id,
                created_by: by,
                kind: &i.kind,
                counterparty: i.counterparty.trim(),
                notes: i.notes.trim(),
                document: i.document.trim(),
                recurrence_id,
                transfer_id: None,
                cash_session_id: if first { session } else { None },
            },
        )
        .await?;
        ids.push(id);
    }
    ctx.audit(
        "finance.entry_created",
        "transaction",
        ids.first().copied(),
        NONE,
        Some(
            &serde_json::json!({"kind": i.kind, "direction": direction, "description": description,
            "gross_cents": i.gross_cents, "due_on": i.due_on.to_string(), "repeat": ids.len()}),
        ),
    )
    .await?;
    let mut out = Vec::new();
    for id in ids {
        out.extend(repo::entry(&mut ctx.tx, today, id).await?);
    }
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EntryUpdate {
    pub description: String,
    pub category_id: Option<Uuid>,
    pub account_id: Option<Uuid>,
    pub gross_cents: i64,
    #[serde(default)]
    pub fee_cents: i64,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub due_on: Date,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub competence_on: Date,
    #[serde(default)]
    pub counterparty: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub document: String,
    pub professional_id: Option<Uuid>,
    pub version: i64,
    /// `this` (padrão) ou `following`: este e os próximos da recorrência.
    #[serde(default)]
    pub scope: Option<String>,
}

async fn editable(ctx: &mut Ctx, today: Date, id: Uuid, rules: &FinanceRules) -> ApiResult<Entry> {
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    closing_guard(ctx, id).await?;
    purchase_guard(ctx, id).await?;
    if e.order_id.is_some() {
        return Err(ApiError::rule(
            "Lançamento de comanda muda pela comanda: reabra a comanda para corrigir.",
        ));
    }
    if e.transfer_id.is_some() || e.kind == "supply" || e.kind == "bleed" {
        return Err(ApiError::rule(
            "Transferências e movimentos de caixa não se editam: cancele e lance de novo.",
        ));
    }
    if e.status == "cancelled" {
        return Err(ApiError::rule("Lançamento cancelado."));
    }
    rules
        .check_locked(
            e.checked_at.is_some(),
            ctx.can(Module::Finance, Action::Special),
        )
        .map_err(fin_error)?;
    Ok(e)
}

#[utoipa::path(put, path = "/api/finance/entries/{id}", tag = "finance", request_body = EntryUpdate,
    responses((status = 200, body = [Entry]), (status = 409)))]
pub async fn update_entry(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<EntryUpdate>,
) -> ApiResult<Json<Vec<Entry>>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let special = ctx.can(Module::Finance, Action::Special);
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    let e = editable(&mut ctx, today, id, &rules).await?;
    let description = i.description.trim();
    if description.is_empty() || description.chars().count() > 160 {
        return Err(ApiError::invalid(
            "description",
            "Descreva o lançamento (até 160 caracteres).",
        ));
    }
    dom::net(i.gross_cents, i.fee_cents).map_err(fin_error)?;
    if i.due_on != e.due_on {
        rules
            .check_date(today, i.due_on, special)
            .map_err(fin_error)?;
    }
    if let Some(c) = i.category_id {
        let c = repo::category(&mut ctx.tx, c)
            .await?
            .ok_or_else(|| ApiError::invalid("category_id", "Categoria não encontrada."))?;
        if c.direction != e.direction {
            return Err(ApiError::invalid(
                "category_id",
                "A categoria não combina com o tipo (receita ou despesa).",
            ));
        }
    }
    let targets = match (i.scope.as_deref(), e.recurrence_id) {
        (Some("following"), Some(r)) => repo::recurrence_from(&mut ctx.tx, r, e.due_on).await?,
        _ => vec![id],
    };
    let shift = i.due_on - e.due_on;
    for t in &targets {
        let cur = repo::entry(&mut ctx.tx, today, *t)
            .await?
            .ok_or(ApiError::NotFound)?;
        let (due, competence, version) = if *t == id {
            (i.due_on, i.competence_on, i.version)
        } else {
            (cur.due_on + shift, cur.competence_on + shift, cur.version)
        };
        repo::update_entry(
            &mut ctx.tx,
            *t,
            &EntryEdit {
                description,
                category_id: i.category_id,
                account_id: i.account_id,
                gross_cents: i.gross_cents,
                fee_cents: i.fee_cents,
                due_on: due,
                competence_on: competence,
                counterparty: i.counterparty.trim(),
                notes: i.notes.trim(),
                document: i.document.trim(),
                professional_id: i.professional_id,
            },
            version,
        )
        .await?;
    }
    ctx.audit(
        "finance.entry_updated",
        "transaction",
        Some(id),
        Some(&serde_json::json!({"description": e.description, "gross_cents": e.gross_cents, "due_on": e.due_on.to_string(), "category_id": e.category_id})),
        Some(&serde_json::json!({"description": description, "gross_cents": i.gross_cents, "due_on": i.due_on.to_string(), "category_id": i.category_id, "count": targets.len()})),
    )
    .await?;
    let mut out = Vec::new();
    for t in targets {
        out.extend(repo::entry(&mut ctx.tx, today, t).await?);
    }
    ctx.commit().await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SettleInput {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub settled_on: Option<Date>,
    pub account_id: Option<Uuid>,
    /// Taxa real cobrada (conferência da maquininha).
    pub fee_cents: Option<i64>,
}

#[utoipa::path(post, path = "/api/finance/entries/{id}/settle", tag = "finance", request_body = SettleInput,
    responses((status = 200, body = Entry), (status = 409)))]
pub async fn settle(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<SettleInput>,
) -> ApiResult<Json<Entry>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let special = ctx.can(Module::Finance, Action::Special);
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if e.status != "open" {
        return Err(ApiError::rule("Só lançamentos em aberto recebem baixa."));
    }
    let on = i.settled_on.unwrap_or(today);
    if on > today {
        return Err(ApiError::invalid(
            "settled_on",
            "A baixa não pode ser em data futura.",
        ));
    }
    rules.check_date(today, on, special).map_err(fin_error)?;
    if let Some(f) = i.fee_cents {
        dom::net(e.gross_cents, f).map_err(fin_error)?;
    }
    let account = i.account_id.or(e.account_id);
    if account.is_none() {
        return Err(ApiError::invalid(
            "account_id",
            "Escolha a conta em que o dinheiro entrou ou saiu.",
        ));
    }
    let session = cash_link(&mut ctx, account, true, &rules).await?;
    repo::settle(&mut ctx.tx, id, on, account, i.fee_cents).await?;
    if session.is_some() {
        sqlx::query("UPDATE transactions SET cash_session_id = $2 WHERE id = $1")
            .bind(id)
            .bind(session)
            .execute(ctx.tx.conn())
            .await
            .map_err(mayas_db::DbError::from)?;
    }
    ctx.audit("finance.entry_settled", "transaction", Some(id), NONE,
        Some(&serde_json::json!({"settled_on": on.to_string(), "account_id": account, "fee_cents": i.fee_cents})))
        .await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(e))
}

#[utoipa::path(post, path = "/api/finance/entries/{id}/unsettle", tag = "finance", responses((status = 200, body = Entry)))]
pub async fn unsettle(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Entry>> {
    ctx.require(Module::Finance, Action::Edit)?;
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    closing_guard(&mut ctx, id).await?;
    if e.transfer_id.is_some() || e.kind == "supply" || e.kind == "bleed" || e.kind == "adjust" {
        return Err(ApiError::rule(
            "Este lançamento não tem baixa para estornar: cancele se precisar.",
        ));
    }
    rules
        .check_locked(
            e.checked_at.is_some(),
            ctx.can(Module::Finance, Action::Special),
        )
        .map_err(fin_error)?;
    repo::unsettle(&mut ctx.tx, id).await?;
    sqlx::query(
        "UPDATE transactions SET cash_session_id = NULL WHERE id = $1 AND order_id IS NULL",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    ctx.audit(
        "finance.entry_unsettled",
        "transaction",
        Some(id),
        Some(&serde_json::json!({"settled_on": e.settled_on.map(|d| d.to_string())})),
        NONE,
    )
    .await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(e))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ScopeQuery {
    /// `following` cancela também os próximos da recorrência.
    pub scope: Option<String>,
}

#[utoipa::path(delete, path = "/api/finance/entries/{id}", tag = "finance", params(ScopeQuery), responses((status = 204), (status = 409)))]
pub async fn cancel_entry(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Query(q): Query<ScopeQuery>,
) -> ApiResult<StatusCode> {
    ctx.require(Module::Finance, Action::Delete)?;
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    closing_guard(&mut ctx, id).await?;
    purchase_guard(&mut ctx, id).await?;
    if e.order_id.is_some() {
        return Err(ApiError::rule(
            "Lançamento de comanda sai pela comanda: reabra ou cancele a comanda.",
        ));
    }
    rules
        .check_locked(
            e.checked_at.is_some(),
            ctx.can(Module::Finance, Action::Special),
        )
        .map_err(fin_error)?;
    if let Some(sid) = e.cash_session_id {
        let tz = agenda_repo::timezone(&mut ctx.tx).await?;
        if cash::get(&mut ctx.tx, &tz, sid)
            .await?
            .is_some_and(|s| s.status == "closed")
            && !ctx.can(Module::Cash, Action::Special)
        {
            return Err(ApiError::rule(
                "O caixa deste lançamento já foi fechado. Reabra o caixa para mexer.",
            ));
        }
    }
    let targets = match (e.transfer_id, q.scope.as_deref(), e.recurrence_id) {
        (Some(t), _, _) => repo::transfer_pair(&mut ctx.tx, t).await?,
        (None, Some("following"), Some(r)) => {
            repo::recurrence_from(&mut ctx.tx, r, e.due_on).await?
        }
        _ => vec![id],
    };
    for t in &targets {
        repo::cancel_entry(&mut ctx.tx, *t).await?;
    }
    ctx.audit("finance.entry_cancelled", "transaction", Some(id),
        Some(&serde_json::json!({"description": e.description, "gross_cents": e.gross_cents, "status": e.status})),
        Some(&serde_json::json!({"count": targets.len()})))
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckInput {
    pub checked: bool,
}

/// Conferência do lançamento (FN-06): trava alterações para quem não tem a ação especial.
#[utoipa::path(post, path = "/api/finance/entries/{id}/check", tag = "finance", request_body = CheckInput,
    responses((status = 200, body = Entry)))]
pub async fn check_entry(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CheckInput>,
) -> ApiResult<Json<Entry>> {
    ctx.require(Module::Finance, Action::Special)?;
    let today = today(&mut ctx).await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if e.status != "settled" && i.checked {
        return Err(ApiError::rule(
            "Só lançamentos baixados podem ser conferidos.",
        ));
    }
    repo::check_entry(&mut ctx.tx, id, ctx.user.id.into_uuid(), i.checked).await?;
    ctx.audit(
        if i.checked {
            "finance.entry_checked"
        } else {
            "finance.entry_unchecked"
        },
        "transaction",
        Some(id),
        NONE,
        NONE,
    )
    .await?;
    let e = repo::entry(&mut ctx.tx, today, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(e))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferInput {
    pub from_account_id: Uuid,
    pub to_account_id: Uuid,
    pub amount_cents: i64,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub on: Option<Date>,
    #[serde(default)]
    pub description: String,
}

/// Grava os dois lados de uma movimentação entre contas, já baixados.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn insert_transfer(
    tx: &mut TenantTx,
    unit: Uuid,
    from: (Uuid, &str, Option<Uuid>),
    to: (Uuid, &str, Option<Uuid>),
    amount: i64,
    on: Date,
    description: &str,
    by: Option<Uuid>,
) -> ApiResult<Uuid> {
    let transfer = Uuid::now_v7();
    for (direction, (account, kind, session)) in [("out", from), ("in", to)] {
        repo::insert_transaction(
            tx,
            &NewTransaction {
                id: Uuid::now_v7(),
                unit_id: unit,
                direction,
                description,
                category_id: None,
                account_id: Some(account),
                method_id: None,
                gross_cents: amount,
                fee_cents: 0,
                due_on: on,
                competence_on: on,
                settled_on: Some(on),
                order_id: None,
                payment_id: None,
                installment: 1,
                installments: 1,
                client_id: None,
                professional_id: None,
                created_by: by,
                kind,
                counterparty: "",
                notes: "",
                document: "",
                recurrence_id: None,
                transfer_id: Some(transfer),
                cash_session_id: session,
            },
        )
        .await?;
    }
    Ok(transfer)
}

#[utoipa::path(post, path = "/api/finance/transfers", tag = "finance", request_body = TransferInput,
    responses((status = 201, body = [Account]), (status = 400)))]
pub async fn transfer(
    mut ctx: Ctx,
    Json(i): Json<TransferInput>,
) -> ApiResult<(StatusCode, Json<Vec<Account>>)> {
    ctx.require(Module::Finance, Action::Create)?;
    let special = ctx.can(Module::Finance, Action::Special);
    let today = today(&mut ctx).await?;
    let rules = repo::rules(&mut ctx.tx).await?;
    dom::transfer(&i.from_account_id, &i.to_account_id, i.amount_cents).map_err(fin_error)?;
    let on = i.on.unwrap_or(today);
    if on > today {
        return Err(ApiError::invalid(
            "on",
            "A transferência não pode ser em data futura.",
        ));
    }
    rules.check_date(today, on, special).map_err(fin_error)?;
    let accounts = repo::accounts(&mut ctx.tx).await?;
    let (Some(a), Some(b)) = (
        accounts.iter().find(|a| a.id == i.from_account_id),
        accounts.iter().find(|a| a.id == i.to_account_id),
    ) else {
        return Err(ApiError::invalid(
            "from_account_id",
            "Conta não encontrada.",
        ));
    };
    let desc = if i.description.trim().is_empty() {
        format!("Transferência {} → {}", a.name, b.name)
    } else {
        i.description.trim().to_string()
    };
    let s_from = cash_link(&mut ctx, Some(a.id), true, &rules).await?;
    let s_to = cash_link(&mut ctx, Some(b.id), true, &rules).await?;
    let unit = agenda_repo::default_unit(&mut ctx.tx).await?;
    let by = Some(ctx.user.id.into_uuid());
    let (from_kind, to_kind) = (
        if s_from.is_some() {
            "bleed"
        } else {
            "transfer"
        },
        if s_to.is_some() { "supply" } else { "transfer" },
    );
    let t = insert_transfer(
        &mut ctx.tx,
        unit,
        (a.id, from_kind, s_from),
        (b.id, to_kind, s_to),
        i.amount_cents,
        on,
        &desc,
        by,
    )
    .await?;
    ctx.audit("finance.transfer", "transaction", Some(t), NONE,
        Some(&serde_json::json!({"from": a.name, "to": b.name, "amount_cents": i.amount_cents, "on": on.to_string()})))
        .await?;
    let v = repo::accounts(&mut ctx.tx).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeriodQuery {
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "mayas_db::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Overview {
    pub summary: Summary,
    pub accounts: Vec<Account>,
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub today: Date,
}

#[utoipa::path(get, path = "/api/finance/summary", tag = "finance", params(PeriodQuery), responses((status = 200, body = Overview)))]
pub async fn summary(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<Overview>> {
    ctx.require(Module::Finance, Action::Access)?;
    let today = today(&mut ctx).await?;
    let from = q
        .from
        .unwrap_or_else(|| today.replace_day(1).unwrap_or(today));
    let to = q.to.unwrap_or(today);
    let summary = repo::summary(&mut ctx.tx, today, from, to).await?;
    let accounts = repo::accounts(&mut ctx.tx).await?;
    Ok(Json(Overview {
        summary,
        accounts,
        today,
    }))
}

// ---- Regras e Pix ----

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FinanceSettings {
    pub require_open_cash: bool,
    pub backdate_days: i32,
    pub lock_checked: bool,
    pub multiple_cash: bool,
    pub blind_close: bool,
    pub pix_key: Option<String>,
    /// Provedor Pix em uso (somente leitura).
    #[serde(default)]
    pub pix_provider: String,
    #[serde(default)]
    pub pix_simulated: bool,
}

#[utoipa::path(get, path = "/api/finance/settings", tag = "finance", responses((status = 200, body = FinanceSettings)))]
pub async fn get_settings(
    State(state): State<AppState>,
    mut ctx: Ctx,
) -> ApiResult<Json<FinanceSettings>> {
    if !ctx.can(Module::Finance, Action::Access)
        && !ctx.can(Module::Cash, Action::Access)
        && !ctx.can(Module::Sales, Action::Access)
    {
        return Err(ApiError::Forbidden);
    }
    let r = repo::rules(&mut ctx.tx).await?;
    let pix_key = repo::pix_key(&mut ctx.tx).await?;
    Ok(Json(FinanceSettings {
        require_open_cash: r.require_open_cash,
        backdate_days: r.backdate_days,
        lock_checked: r.lock_checked,
        multiple_cash: r.multiple_cash,
        blind_close: r.blind_close,
        pix_key,
        pix_provider: state.pix.name().into(),
        pix_simulated: state.pix.simulated(),
    }))
}

#[utoipa::path(put, path = "/api/finance/settings", tag = "finance", request_body = FinanceSettings,
    responses((status = 200, body = FinanceSettings)))]
pub async fn put_settings(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<FinanceSettings>,
) -> ApiResult<Json<FinanceSettings>> {
    ctx.require(Module::Settings, Action::Edit)?;
    if !(0..=365).contains(&i.backdate_days) {
        return Err(ApiError::invalid("backdate_days", "Entre 0 e 365 dias."));
    }
    let key = i
        .pix_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if key.is_some_and(|k| k.len() > 77) {
        return Err(ApiError::invalid("pix_key", "Chave Pix muito longa."));
    }
    let before = repo::rules(&mut ctx.tx).await?;
    let r = FinanceRules {
        require_open_cash: i.require_open_cash,
        backdate_days: i.backdate_days,
        lock_checked: i.lock_checked,
        multiple_cash: i.multiple_cash,
        blind_close: i.blind_close,
    };
    repo::set_rules(&mut ctx.tx, &r).await?;
    repo::set_pix_key(&mut ctx.tx, key).await?;
    ctx.audit(
        "finance.settings_updated",
        "tenant",
        None,
        Some(&before),
        Some(&r),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(FinanceSettings {
        pix_key: key.map(str::to_string),
        pix_provider: state.pix.name().into(),
        pix_simulated: state.pix.simulated(),
        ..i
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PixView {
    #[serde(flatten)]
    pub charge: pix::Charge,
    /// QR do "copia e cola" em SVG, pronto para exibir.
    pub qr_svg: String,
}

impl From<pix::Charge> for PixView {
    fn from(charge: pix::Charge) -> Self {
        let qr_svg = qrcode::QrCode::new(charge.payload.as_bytes())
            .map(|q| {
                q.render::<qrcode::render::svg::Color<'_>>()
                    .min_dimensions(220, 220)
                    .quiet_zone(true)
                    .build()
            })
            .unwrap_or_default();
        Self { charge, qr_svg }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PixInput {
    pub method_id: Uuid,
    pub amount_cents: i64,
}

/// Gera a cobrança Pix (QR dinâmico) de uma parte da comanda.
#[utoipa::path(post, path = "/api/orders/{id}/pix", tag = "finance", request_body = PixInput,
    responses((status = 201, body = PixView), (status = 409)))]
pub async fn create_pix(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<PixInput>,
) -> ApiResult<(StatusCode, Json<PixView>)> {
    ctx.require(Module::Sales, Action::Edit)?;
    ctx.require(Module::Cash, Action::Create)?;
    let order = orders::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if order.status != "open" {
        return Err(ApiError::rule("A comanda não está aberta."));
    }
    if i.amount_cents <= 0 {
        return Err(ApiError::invalid(
            "amount_cents",
            "Valor precisa ser maior que zero.",
        ));
    }
    let m = repo::payment_method(&mut ctx.tx, i.method_id)
        .await?
        .filter(|m| m.active && m.kind == "pix")
        .ok_or_else(|| {
            ApiError::invalid("method_id", "Escolha uma forma de pagamento Pix ativa.")
        })?;
    let Some(key) = repo::pix_key(&mut ctx.tx).await? else {
        return Err(ApiError::rule(
            "Cadastre a chave Pix do salão em Configurações > Financeiro.",
        ));
    };
    let (salon, city): (String, Option<String>) =
        sqlx::query_as("SELECT name, address->>'city' FROM tenants")
            .fetch_one(ctx.tx.conn())
            .await
            .map_err(mayas_db::DbError::from)?;
    let cid = Uuid::now_v7();
    let txid = format!("MC{}", cid.simple())
        .chars()
        .take(25)
        .collect::<String>();
    let created = state
        .pix
        .create(&crate::integrations::pix::ChargeRequest {
            txid: &txid,
            amount_cents: i.amount_cents,
            key: &key,
            merchant: &salon,
            city: city.as_deref().unwrap_or("BRASIL"),
            expires_in_secs: 15 * 60,
        })
        .await
        .map_err(|e| ApiError::rule(format!("O banco não gerou o Pix: {e}")))?;
    pix::insert(
        &mut ctx.tx,
        &pix::NewCharge {
            id: cid,
            txid: &txid,
            order_id: Some(id),
            method_id: m.id,
            amount_cents: i.amount_cents,
            payload: &created.payload,
            provider: state.pix.name(),
            expires_at: OffsetDateTime::now_utc() + Duration::seconds(created.expires_in_secs),
            created_by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await?;
    ctx.audit(
        "pix.charge_created",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"txid": txid, "amount_cents": i.amount_cents})),
    )
    .await?;
    let c = pix::get(&mut ctx.tx, cid)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(c.into())))
}

#[utoipa::path(get, path = "/api/pix/charges/{id}", tag = "finance", responses((status = 200, body = PixView)))]
pub async fn get_pix(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<PixView>> {
    ctx.require(Module::Sales, Action::Access)?;
    Ok(Json(
        pix::get(&mut ctx.tx, id)
            .await?
            .ok_or(ApiError::NotFound)?
            .into(),
    ))
}

/// Confirma o pagamento sem banco real (só com o provedor simulado).
#[utoipa::path(post, path = "/api/pix/charges/{id}/simulate", tag = "finance", responses((status = 200, body = PixView), (status = 404)))]
pub async fn simulate_pix(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<PixView>> {
    ctx.require(Module::Sales, Action::Edit)?;
    if !state.pix.simulated() {
        return Err(ApiError::NotFound);
    }
    let c = pix::get(&mut ctx.tx, id).await?.ok_or(ApiError::NotFound)?;
    let e2e = format!("E{}", Uuid::now_v7().simple());
    pix::mark_paid(
        &mut ctx.tx,
        &c.txid,
        c.amount_cents,
        &e2e,
        Some("Pagamento simulado"),
        OffsetDateTime::now_utc(),
    )
    .await?;
    crate::routes::booking::settle_pix(&mut ctx.tx, c.id).await?;
    ctx.audit(
        "pix.charge_paid",
        "order",
        c.order_id,
        NONE,
        Some(&serde_json::json!({"txid": c.txid, "simulated": true})),
    )
    .await?;
    let c = pix::get(&mut ctx.tx, id).await?.ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(c.into()))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookResult {
    pub received: usize,
    pub confirmed: usize,
}

/// Webhook do banco (formato da API Pix do Banco Central). Exige o cabeçalho
/// `x-webhook-token` configurado em `PIX_WEBHOOK_TOKEN`.
#[utoipa::path(post, path = "/api/public/pix/webhook", tag = "finance", responses((status = 200, body = WebhookResult), (status = 401)))]
pub async fn pix_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<Json<WebhookResult>> {
    let Some(expected) = state.config.pix_webhook_token.as_deref() else {
        return Err(ApiError::NotFound);
    };
    let got = headers
        .get("x-webhook-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ok = got.len() == expected.len()
        && got
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if !ok {
        return Err(ApiError::Unauthorized);
    }
    let paid = crate::integrations::pix::parse_webhook(&body);
    let mut confirmed = 0;
    for p in &paid {
        let Some(tenant) = pix::tenant_of(&state.pool, &p.txid).await? else {
            continue;
        };
        let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
        if let Some(cid) = pix::mark_paid(
            &mut tx,
            &p.txid,
            p.amount_cents,
            &p.end_to_end_id,
            p.payer_name.as_deref(),
            p.at,
        )
        .await?
        {
            // Sinal de reserva online: confirma o horário e vira crédito.
            crate::routes::booking::settle_pix(&mut tx, cid).await?;
            mayas_db::repo::audit::log(
                &mut tx,
                None,
                "pix.charge_paid",
                "pix_charge",
                Some(cid),
                NONE,
                Some(&serde_json::json!({"txid": p.txid, "e2e": p.end_to_end_id})),
            )
            .await?;
            confirmed += 1;
        }
        tx.commit().await?;
    }
    Ok(Json(WebhookResult {
        received: paid.len(),
        confirmed,
    }))
}

/// Baixa automática diária das formas com `auto_settle` (cartões no vencimento).
pub async fn auto_settle_all(pool: &mayas_db::PgPool) -> Result<u64, mayas_db::DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        let tz = agenda_repo::timezone(&mut tx).await?;
        let today = agenda_repo::local_now(&mut tx, &tz).await?.0;
        n += repo::auto_settle_due(&mut tx, today).await?;
        tx.commit().await?;
    }
    Ok(n)
}
