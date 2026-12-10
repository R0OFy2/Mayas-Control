//! Multiunidade (PL-04): cadastro das unidades, unidades de cada pessoa e
//! relatório consolidado. Estoque, caixa, comandas e agenda já gravam e
//! filtram pela unidade escolhida no topo (cabeçalho `x-mayas-unit`).

use mayas_db::repo::{subscriptions, units as repo, users};
use mayas_domain::access::{Action, Module};
use mayas_domain::account::Plan;
use mayas_domain::{UnitId, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::auth::Ctx;
use crate::extract::{Json, Path, Query};
use crate::routes::reports::{Period, PeriodQuery, period};
use crate::{ApiError, ApiResult};
use axum::http::StatusCode;
use uuid::Uuid;

#[derive(Debug, Serialize, ToSchema)]
pub struct UnitRow {
    #[serde(flatten)]
    pub unit: repo::Unit,
    pub professionals: i64,
    pub open_cash: i64,
    pub stock_items: i64,
    /// A pessoa pode trabalhar nesta unidade.
    pub allowed: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnitsView {
    pub units: Vec<UnitRow>,
    /// Pode criar, editar e arquivar.
    pub can_manage: bool,
    /// Limite do plano (ausente = sem limite).
    pub max_units: Option<u32>,
    pub plan: String,
    /// Unidade em vigor nas telas (a escolhida no topo ou a única permitida).
    pub current: Option<Uuid>,
}

async fn plan(ctx: &mut Ctx) -> ApiResult<Plan> {
    Ok(subscriptions::current(&mut ctx.tx)
        .await?
        .and_then(|s| Plan::parse(&s.plan))
        .unwrap_or(Plan::Solo))
}

#[utoipa::path(get, path = "/api/units", tag = "units", responses((status = 200, body = UnitsView)))]
pub async fn list(mut ctx: Ctx) -> ApiResult<Json<UnitsView>> {
    let all = repo::list(&mut ctx.tx).await?;
    let usage = repo::usage(&mut ctx.tx).await?;
    let p = plan(&mut ctx).await?;
    let current = ctx.unit_scope().await?;
    let units = all
        .into_iter()
        .map(|u| {
            let id = u.id.into_uuid();
            let us = usage
                .iter()
                .find(|x| x.unit_id == id)
                .cloned()
                .unwrap_or_default();
            UnitRow {
                allowed: ctx.unit_allowed(id),
                unit: u,
                professionals: us.professionals,
                open_cash: us.open_cash,
                stock_items: us.stock_items,
            }
        })
        .collect();
    Ok(Json(UnitsView {
        units,
        can_manage: ctx.can(Module::Settings, Action::Edit),
        max_units: p.max_units(),
        plan: p.as_str().to_string(),
        current,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnitInput {
    pub name: String,
    pub phone: Option<String>,
    #[serde(default)]
    #[schema(value_type = Object)]
    pub address: serde_json::Value,
    pub version: Option<i64>,
}

struct Clean {
    name: String,
    phone: Option<String>,
    address: serde_json::Value,
}

fn clean(i: &UnitInput) -> ApiResult<Clean> {
    let name = i.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::invalid(
            "name",
            "Dê um nome de até 80 letras à unidade.",
        ));
    }
    let phone = i
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(p) = &phone {
        let digits = p.chars().filter(char::is_ascii_digit).count();
        if !(10..=13).contains(&digits) {
            return Err(ApiError::invalid("phone", "Telefone com DDD, só números."));
        }
    }
    let address = match &i.address {
        serde_json::Value::Null => json!({}),
        serde_json::Value::Object(m) => {
            let mut out = serde_json::Map::new();
            for k in ["street", "number", "district", "city", "state", "zip"] {
                if let Some(v) = m.get(k).and_then(|v| v.as_str()) {
                    let v: String = v.trim().chars().take(120).collect();
                    if !v.is_empty() {
                        out.insert(k.into(), json!(v));
                    }
                }
            }
            serde_json::Value::Object(out)
        }
        _ => return Err(ApiError::invalid("address", "Endereço inválido.")),
    };
    Ok(Clean {
        name,
        phone,
        address,
    })
}

async fn name_taken(ctx: &mut Ctx, name: &str, except: Option<Uuid>) -> ApiResult<bool> {
    Ok(repo::list(&mut ctx.tx)
        .await?
        .iter()
        .any(|u| Some(u.id.into_uuid()) != except && u.name.eq_ignore_ascii_case(name)))
}

#[utoipa::path(post, path = "/api/units", tag = "units", request_body = UnitInput,
    responses((status = 201, body = repo::Unit), (status = 409, description = "Limite do plano")))]
pub async fn create(
    mut ctx: Ctx,
    Json(i): Json<UnitInput>,
) -> ApiResult<(StatusCode, Json<repo::Unit>)> {
    ctx.require(Module::Settings, Action::Edit)?;
    let c = clean(&i)?;
    let p = plan(&mut ctx).await?;
    let n = repo::list(&mut ctx.tx).await?.len();
    if let Some(max) = p.max_units()
        && n >= max as usize
    {
        return Err(ApiError::rule(
            "Seu plano tem uma unidade. Mais unidades fazem parte do plano Rede, em Minha assinatura.",
        ));
    }
    if name_taken(&mut ctx, &c.name, None).await? {
        return Err(ApiError::invalid(
            "name",
            "Já existe uma unidade com esse nome.",
        ));
    }
    let id = UnitId::new();
    repo::create(&mut ctx.tx, id, &c.name).await?;
    repo::set_contact(&mut ctx.tx, id.into_uuid(), c.phone.as_deref(), &c.address).await?;
    let u = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::Internal)?;
    ctx.audit(
        "unit.created",
        "unit",
        Some(id.into_uuid()),
        None::<&()>,
        Some(&u),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(u)))
}

#[utoipa::path(put, path = "/api/units/{id}", tag = "units", request_body = UnitInput,
    responses((status = 200, body = repo::Unit), (status = 409)))]
pub async fn update(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<UnitInput>,
) -> ApiResult<Json<repo::Unit>> {
    ctx.require(Module::Settings, Action::Edit)?;
    let c = clean(&i)?;
    let before = repo::get(&mut ctx.tx, id.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    if name_taken(&mut ctx, &c.name, Some(id)).await? {
        return Err(ApiError::invalid(
            "name",
            "Já existe uma unidade com esse nome.",
        ));
    }
    let version = i.version.unwrap_or_else(|| before.version.get());
    if !repo::update(
        &mut ctx.tx,
        id,
        &c.name,
        c.phone.as_deref(),
        &c.address,
        version,
    )
    .await?
    {
        return Err(ApiError::Conflict);
    }
    let after = repo::get(&mut ctx.tx, id.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "unit.updated",
        "unit",
        Some(id),
        Some(&before),
        Some(&after),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(after))
}

#[utoipa::path(delete, path = "/api/units/{id}", tag = "units",
    responses((status = 204), (status = 409, description = "Única unidade, profissionais ativas, caixa aberto ou estoque")))]
pub async fn archive(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    ctx.require(Module::Settings, Action::Edit)?;
    let before = repo::get(&mut ctx.tx, id.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    if repo::list(&mut ctx.tx).await?.len() <= 1 {
        return Err(ApiError::rule("O salão precisa de pelo menos uma unidade."));
    }
    let us = repo::usage(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|u| u.unit_id == id)
        .unwrap_or_default();
    if us.professionals > 0 {
        return Err(ApiError::rule(format!(
            "Passe as {} profissionais ativas para outra unidade antes de arquivar.",
            us.professionals
        )));
    }
    if us.open_cash > 0 {
        return Err(ApiError::rule(
            "Feche o caixa aberto desta unidade antes de arquivar.",
        ));
    }
    if us.stock_items > 0 {
        return Err(ApiError::rule(format!(
            "Ainda há {} produtos com saldo nesta unidade. Transfira ou dê baixa antes de arquivar.",
            us.stock_items
        )));
    }
    repo::archive(&mut ctx.tx, id).await?;
    ctx.audit(
        "unit.archived",
        "unit",
        Some(id),
        Some(&before),
        None::<&()>,
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserUnitsInput {
    /// Vazio = todas as unidades.
    pub unit_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserUnits {
    pub user_id: Uuid,
    pub unit_ids: Vec<Uuid>,
}

#[utoipa::path(get, path = "/api/team/user-units", tag = "units", responses((status = 200, body = [UserUnits])))]
pub async fn user_units(mut ctx: Ctx) -> ApiResult<Json<Vec<UserUnits>>> {
    ctx.require(Module::Team, Action::Access)?;
    let mut out: Vec<UserUnits> = Vec::new();
    for (user, unit) in repo::all_user_units(&mut ctx.tx).await? {
        match out.iter_mut().find(|x| x.user_id == user) {
            Some(x) => x.unit_ids.push(unit),
            None => out.push(UserUnits {
                user_id: user,
                unit_ids: vec![unit],
            }),
        }
    }
    Ok(Json(out))
}

#[utoipa::path(put, path = "/api/team/users/{id}/units", tag = "units", request_body = UserUnitsInput,
    responses((status = 200, body = UserUnits)))]
pub async fn set_user_units(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<UserUnitsInput>,
) -> ApiResult<Json<UserUnits>> {
    ctx.require(Module::Team, Action::Edit)?;
    let user = users::get(&mut ctx.tx, UserId::from_uuid(id))
        .await?
        .ok_or(ApiError::NotFound)?;
    if user.role == mayas_domain::people::Role::Owner {
        return Err(ApiError::rule(
            "A dona do salão trabalha em todas as unidades.",
        ));
    }
    let all = repo::list(&mut ctx.tx).await?;
    let mut wanted: Vec<Uuid> = Vec::new();
    for u in &i.unit_ids {
        if !all.iter().any(|x| x.id.into_uuid() == *u) {
            return Err(ApiError::invalid("unit_ids", "Unidade não encontrada."));
        }
        if !wanted.contains(u) {
            wanted.push(*u);
        }
    }
    // Marcar todas é o mesmo que não restringir.
    if wanted.len() == all.len() {
        wanted.clear();
    }
    let before = repo::of_user(&mut ctx.tx, id).await?;
    repo::set_user_units(&mut ctx.tx, id, &wanted).await?;
    ctx.audit(
        "user.units_changed",
        "user",
        Some(id),
        Some(&json!({ "unit_ids": before })),
        Some(&json!({ "unit_ids": wanted })),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(UserUnits {
        user_id: id,
        unit_ids: wanted,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnitReportRow {
    #[serde(flatten)]
    pub totals: repo::UnitTotals,
    /// Ticket médio (centavos).
    pub ticket_cents: i64,
    /// Parte do faturamento do período (pontos-base).
    pub share_bp: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnitReport {
    pub period: Period,
    pub units: Vec<UnitReportRow>,
    pub total: repo::UnitTotals,
    pub total_ticket_cents: i64,
}

#[utoipa::path(get, path = "/api/reports/units", tag = "units", params(PeriodQuery),
    responses((status = 200, body = UnitReport)))]
pub async fn report(mut ctx: Ctx, Query(q): Query<PeriodQuery>) -> ApiResult<Json<UnitReport>> {
    ctx.require(Module::Reports, Action::ViewAll)?;
    let (tz, per) = period(&mut ctx, q.from, q.to).await?;
    let rows: Vec<_> = repo::consolidated(&mut ctx.tx, &tz, per.from, per.to)
        .await?
        .into_iter()
        .filter(|r| ctx.unit_allowed(r.unit_id))
        .collect();
    let mut total = repo::UnitTotals {
        unit_id: Uuid::nil(),
        name: "Todas as unidades".into(),
        revenue_cents: 0,
        orders: 0,
        clients: 0,
        appointments: 0,
        no_shows: 0,
        stock_value_cents: 0,
        low_stock: 0,
        professionals: 0,
    };
    for r in &rows {
        total.revenue_cents += r.revenue_cents;
        total.orders += r.orders;
        total.clients += r.clients;
        total.appointments += r.appointments;
        total.no_shows += r.no_shows;
        total.stock_value_cents += r.stock_value_cents;
        total.low_stock += r.low_stock;
        total.professionals += r.professionals;
    }
    let ticket = |rev: i64, n: i64| if n > 0 { rev / n } else { 0 };
    let units = rows
        .into_iter()
        .map(|t| UnitReportRow {
            ticket_cents: ticket(t.revenue_cents, t.orders),
            share_bp: if total.revenue_cents > 0 {
                t.revenue_cents * 10_000 / total.revenue_cents
            } else {
                0
            },
            totals: t,
        })
        .collect();
    Ok(Json(UnitReport {
        period: per,
        units,
        total_ticket_cents: ticket(total.revenue_cents, total.orders),
        total,
    }))
}
