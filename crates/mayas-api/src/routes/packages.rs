//! Pacotes de sessões (PC-01 a PC-03): modelos, pacotes vendidos com saldo
//! por serviço, extrato, validade, cancelamento com crédito e aviso de
//! vencimento. A venda e o uso de sessão acontecem na comanda.

use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::packages::{
    self as repo, Available, ClientPackage, Movement, NewMove, PackageFilter, PackageItem,
    Template, TemplateFields, TemplateItem,
};
use mayas_db::repo::{catalog, clients, orders, professionals};
use mayas_domain::access::{Action, Module};
use mayas_domain::package::{self as dom, TemplateLine};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult};

async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

// ---- Modelos ----

#[derive(Debug, Serialize, ToSchema)]
pub struct TemplateDetail {
    #[serde(flatten)]
    pub template: Template,
    pub items: Vec<TemplateItem>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TemplateQuery {
    /// Inclui os inativos.
    #[serde(default)]
    pub all: bool,
}

#[utoipa::path(get, path = "/api/packages/templates", tag = "packages", params(TemplateQuery),
    responses((status = 200, body = [TemplateDetail])))]
pub async fn templates(
    mut ctx: Ctx,
    Query(q): Query<TemplateQuery>,
) -> ApiResult<Json<Vec<TemplateDetail>>> {
    // A comanda também lista os modelos para vender.
    if !ctx.can(Module::Packages, Action::Access) {
        ctx.require(Module::Sales, Action::Access)?;
    }
    let list = repo::templates(&mut ctx.tx, q.all).await?;
    let mut out = Vec::with_capacity(list.len());
    for t in list {
        let items = repo::template_items(&mut ctx.tx, t.id).await?;
        out.push(TemplateDetail { template: t, items });
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TemplateInput {
    pub id: Option<Uuid>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub price_cents: i64,
    pub validity_days: i32,
    #[serde(default)]
    pub seller_commission_bp: i32,
    #[serde(default = "yes")]
    pub active: bool,
    pub items: Vec<TemplateItem>,
    pub version: Option<i64>,
}
const fn yes() -> bool {
    true
}

async fn check_template(ctx: &mut Ctx, id: Option<Uuid>, i: &TemplateInput) -> ApiResult<()> {
    if i.name.trim().is_empty() {
        return Err(ApiError::invalid("name", "Dê um nome ao pacote."));
    }
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM package_templates WHERE active AND lower(name) = lower($1)
                        AND ($2::uuid IS NULL OR id <> $2))",
    )
    .bind(i.name.trim())
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(mayas_db::DbError::from)?;
    if taken && i.active {
        return Err(ApiError::invalid(
            "name",
            "Já existe um pacote ativo com esse nome.",
        ));
    }
    if !(0..=10_000).contains(&i.seller_commission_bp) {
        return Err(ApiError::invalid(
            "seller_commission_bp",
            "Comissão de 0% a 100%.",
        ));
    }
    let mut lines = Vec::with_capacity(i.items.len());
    for it in &i.items {
        let s = catalog::service(&mut ctx.tx, it.service_id)
            .await?
            .ok_or_else(|| ApiError::invalid("items", "Serviço não encontrado."))?;
        lines.push((
            it.service_id,
            TemplateLine {
                list_price_cents: s.price_cents,
                sessions: it.sessions,
            },
        ));
    }
    dom::validate(&lines, i.price_cents, i.validity_days).map_err(|e| match e {
        dom::PackageError::Price => ApiError::invalid("price_cents", e.to_string()),
        dom::PackageError::Validity => ApiError::invalid("validity_days", e.to_string()),
        _ => ApiError::invalid("items", e.to_string()),
    })
}

fn fields(i: &TemplateInput) -> TemplateFields<'_> {
    TemplateFields {
        name: i.name.trim(),
        description: i.description.trim(),
        price_cents: i.price_cents,
        validity_days: i.validity_days,
        seller_commission_bp: i.seller_commission_bp,
        active: i.active,
    }
}

#[utoipa::path(post, path = "/api/packages/templates", tag = "packages", request_body = TemplateInput,
    responses((status = 201, body = TemplateDetail)))]
pub async fn create_template(
    mut ctx: Ctx,
    Json(i): Json<TemplateInput>,
) -> ApiResult<(StatusCode, Json<TemplateDetail>)> {
    // Montar o catálogo de pacotes é configuração; vender é `Create`.
    ctx.require(Module::Packages, Action::Edit)?;
    check_template(&mut ctx, None, &i).await?;
    let id = i.id.unwrap_or_else(Uuid::now_v7);
    repo::insert_template(&mut ctx.tx, id, &fields(&i)).await?;
    repo::replace_template_items(&mut ctx.tx, id, &i.items).await?;
    let t = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::template_items(&mut ctx.tx, id).await?;
    ctx.audit(
        "package_template.created",
        "package_template",
        Some(id),
        NONE,
        Some(&serde_json::json!({"name": t.name, "price_cents": t.price_cents, "validity_days": t.validity_days, "items": items})),
    )
    .await?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(TemplateDetail { template: t, items }),
    ))
}

#[utoipa::path(put, path = "/api/packages/templates/{id}", tag = "packages", request_body = TemplateInput,
    responses((status = 200, body = TemplateDetail), (status = 409)))]
pub async fn update_template(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<TemplateInput>,
) -> ApiResult<Json<TemplateDetail>> {
    ctx.require(Module::Packages, Action::Edit)?;
    let before = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let before_items = repo::template_items(&mut ctx.tx, id).await?;
    check_template(&mut ctx, Some(id), &i).await?;
    repo::update_template(&mut ctx.tx, id, &fields(&i), i.version).await?;
    // Pacotes já vendidos guardam o que foi vendido; o modelo só vale
    // para as próximas vendas.
    repo::replace_template_items(&mut ctx.tx, id, &i.items).await?;
    let t = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let items = repo::template_items(&mut ctx.tx, id).await?;
    ctx.audit(
        "package_template.updated",
        "package_template",
        Some(id),
        Some(
            &serde_json::json!({"name": before.name, "price_cents": before.price_cents,
            "validity_days": before.validity_days, "active": before.active, "items": before_items}),
        ),
        Some(
            &serde_json::json!({"name": t.name, "price_cents": t.price_cents,
            "validity_days": t.validity_days, "active": t.active, "items": items}),
        ),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(TemplateDetail { template: t, items }))
}

// ---- Pacotes vendidos ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PackageRow {
    #[serde(flatten)]
    pub package: ClientPackage,
    /// `active`, `exhausted`, `expired` ou `cancelled`.
    pub status: String,
    /// Vence dentro da janela de aviso.
    pub expiring: bool,
}

fn row(p: ClientPackage, today: Date, warn_days: i32) -> PackageRow {
    let remaining = i32::try_from(p.sessions - p.used).unwrap_or(0);
    let status = dom::status(p.cancelled_at.is_some(), p.expires_on, today, remaining);
    let expiring = status == dom::Status::Active
        && (p.expires_on - today).whole_days() <= i64::from(warn_days);
    PackageRow {
        status: status.as_str().to_owned(),
        expiring,
        package: p,
    }
}

#[utoipa::path(get, path = "/api/packages", tag = "packages", params(PackageFilter),
    responses((status = 200, body = [PackageRow])))]
pub async fn list(
    mut ctx: Ctx,
    Query(f): Query<PackageFilter>,
) -> ApiResult<Json<Vec<PackageRow>>> {
    // O painel do cliente (AG-07/CL-03) também lê os pacotes dele.
    if !(ctx.can(Module::Packages, Action::Access)
        || (f.client_id.is_some() && ctx.can(Module::Clients, Action::Access)))
    {
        return Err(ApiError::Forbidden);
    }
    let today = today(&mut ctx.tx).await?;
    let warn = repo::warn_days(&mut ctx.tx).await?;
    let list = repo::list(&mut ctx.tx, &f, today, warn).await?;
    Ok(Json(
        list.into_iter().map(|p| row(p, today, warn)).collect(),
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PackageDetail {
    #[serde(flatten)]
    pub row: PackageRow,
    pub items: Vec<PackageItem>,
    pub movements: Vec<Movement>,
    /// Valor das sessões que sobram (para devolver em crédito).
    pub remaining_value_cents: i64,
}

async fn detail(ctx: &mut Ctx, id: Uuid) -> ApiResult<PackageDetail> {
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = today(&mut ctx.tx).await?;
    let warn = repo::warn_days(&mut ctx.tx).await?;
    let items = repo::items(&mut ctx.tx, id).await?;
    let movements = repo::movements(&mut ctx.tx, id).await?;
    let remaining_value_cents = dom::remaining_value(
        &items
            .iter()
            .map(|i| (i.value_cents, i.sessions, i.used))
            .collect::<Vec<_>>(),
    );
    Ok(PackageDetail {
        row: row(p, today, warn),
        items,
        movements,
        remaining_value_cents,
    })
}

#[utoipa::path(get, path = "/api/packages/{id}", tag = "packages",
    responses((status = 200, body = PackageDetail)))]
pub async fn get(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<PackageDetail>> {
    if !(ctx.can(Module::Packages, Action::Access) || ctx.can(Module::Clients, Action::Access)) {
        return Err(ApiError::Forbidden);
    }
    Ok(Json(detail(&mut ctx, id).await?))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AvailableQuery {
    pub client_id: Uuid,
}

/// Sessões que o cliente pode usar na comanda (CM-02).
#[utoipa::path(get, path = "/api/packages/available", tag = "packages", params(AvailableQuery),
    responses((status = 200, body = [Available])))]
pub async fn available(
    mut ctx: Ctx,
    Query(q): Query<AvailableQuery>,
) -> ApiResult<Json<Vec<Available>>> {
    if !ctx.can(Module::Sales, Action::Access) {
        ctx.require(Module::Packages, Action::Access)?;
    }
    let today = today(&mut ctx.tx).await?;
    Ok(Json(
        repo::available(&mut ctx.tx, q.client_id, today).await?,
    ))
}

// ---- Vender (atalho que abre a comanda) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct SellInput {
    pub client_id: Uuid,
    pub template_id: Uuid,
    /// Profissional que vendeu (recebe a comissão de venda do modelo).
    pub seller_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SellResult {
    pub order_id: Uuid,
    pub order_number: i64,
}

/// Abre uma comanda com o pacote para receber o pagamento. O pacote nasce
/// quando a comanda é faturada.
#[utoipa::path(post, path = "/api/packages/sell", tag = "packages", request_body = SellInput,
    responses((status = 201, body = SellResult)))]
pub async fn sell(
    mut ctx: Ctx,
    Json(i): Json<SellInput>,
) -> ApiResult<(StatusCode, Json<SellResult>)> {
    ctx.require(Module::Packages, Action::Create)?;
    ctx.require(Module::Sales, Action::Create)?;
    let c = clients::get(&mut ctx.tx, i.client_id)
        .await?
        .ok_or_else(|| ApiError::invalid("client_id", "Cliente não encontrado."))?;
    if c.anonymized_at.is_some() {
        return Err(ApiError::invalid("client_id", "Cliente anonimizado."));
    }
    let t = repo::template(&mut ctx.tx, i.template_id)
        .await?
        .filter(|t| t.active)
        .ok_or_else(|| ApiError::invalid("template_id", "Pacote inativo ou inexistente."))?;
    if let Some(s) = i.seller_id {
        professionals::get(&mut ctx.tx, s.into())
            .await?
            .filter(|p| p.active)
            .ok_or_else(|| ApiError::invalid("seller_id", "Profissional não encontrada."))?;
    }
    let unit = agenda_repo::default_unit(&mut ctx.tx).await?;
    let number = orders::next_number(&mut ctx.tx, unit, "order").await?;
    let id = Uuid::now_v7();
    let by = Some(ctx.user.id.into_uuid());
    orders::create(&mut ctx.tx, id, unit, number, Some(i.client_id), "", by).await?;
    orders::insert_item(
        &mut ctx.tx,
        id,
        Uuid::now_v7(),
        &orders::ItemFields {
            kind: "package",
            service_id: None,
            product_id: None,
            description: &t.name,
            professional_id: i.seller_id,
            assistant_id: None,
            qty_milli: 1000,
            unit_price_cents: t.price_cents,
            discount_cents: 0,
            courtesy: false,
            appointment_item_id: None,
            package_template_id: Some(t.id),
            package_item_id: None,
            promotion_id: None,
        },
    )
    .await?;
    ctx.audit(
        "order.opened",
        "order",
        Some(id),
        NONE,
        Some(&serde_json::json!({"number": number, "client_id": i.client_id, "package": t.name})),
    )
    .await?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(SellResult {
            order_id: id,
            order_number: number,
        }),
    ))
}

// ---- Validade, ajuste e cancelamento (ação especial) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct ExtendInput {
    #[serde(with = "mayas_db::fmt::date")]
    #[schema(value_type = String)]
    pub expires_on: Date,
    pub reason: String,
    pub version: Option<i64>,
}

fn reason(r: &str) -> ApiResult<&str> {
    let r = r.trim();
    if r.is_empty() {
        return Err(ApiError::invalid("reason", "Informe o motivo."));
    }
    Ok(r)
}

fn check_version(p: &ClientPackage, v: Option<i64>) -> ApiResult<()> {
    if v.is_some_and(|v| v != p.version) {
        return Err(ApiError::Conflict);
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/packages/{id}/extend", tag = "packages", request_body = ExtendInput,
    responses((status = 200, body = PackageDetail), (status = 409)))]
pub async fn extend(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<ExtendInput>,
) -> ApiResult<Json<PackageDetail>> {
    ctx.require(Module::Packages, Action::Special)?;
    let why = reason(&i.reason)?;
    repo::lock(&mut ctx.tx, id).await?;
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    check_version(&p, i.version)?;
    if p.cancelled_at.is_some() {
        return Err(ApiError::rule("Pacote cancelado não muda de validade."));
    }
    if i.expires_on < p.sold_on {
        return Err(ApiError::invalid(
            "expires_on",
            "A validade não pode ser antes da venda.",
        ));
    }
    repo::set_expiry(&mut ctx.tx, id, i.expires_on).await?;
    ctx.audit(
        "package.extended",
        "client_package",
        Some(id),
        Some(&serde_json::json!({"expires_on": mayas_db::fmt::br_date(p.expires_on)})),
        Some(
            &serde_json::json!({"expires_on": mayas_db::fmt::br_date(i.expires_on), "reason": why}),
        ),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdjustInput {
    pub package_item_id: Uuid,
    /// Positivo devolve sessões (uso por engano); negativo consome (sessão
    /// feita antes do sistema).
    pub sessions: i32,
    pub reason: String,
    pub version: Option<i64>,
}

#[utoipa::path(post, path = "/api/packages/{id}/adjust", tag = "packages", request_body = AdjustInput,
    responses((status = 200, body = PackageDetail), (status = 409)))]
pub async fn adjust(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<AdjustInput>,
) -> ApiResult<Json<PackageDetail>> {
    ctx.require(Module::Packages, Action::Special)?;
    let why = reason(&i.reason)?;
    repo::lock(&mut ctx.tx, id).await?;
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    check_version(&p, i.version)?;
    if p.cancelled_at.is_some() {
        return Err(ApiError::rule("Pacote cancelado não aceita ajuste."));
    }
    let item = repo::item(&mut ctx.tx, i.package_item_id)
        .await?
        .filter(|x| x.package_id == id)
        .ok_or_else(|| ApiError::invalid("package_item_id", "Serviço não está no pacote."))?;
    if i.sessions == 0 {
        return Err(ApiError::invalid("sessions", "Informe quantas sessões."));
    }
    let used_after = item.used - i.sessions;
    if used_after < 0 {
        return Err(ApiError::invalid(
            "sessions",
            format!("Só há {} sessão(ões) usada(s) para devolver.", item.used),
        ));
    }
    if used_after > item.sessions {
        return Err(ApiError::invalid(
            "sessions",
            format!("Restam {} sessão(ões).", item.sessions - item.used),
        ));
    }
    let value = if i.sessions < 0 {
        dom::session_value(item.value_cents, item.sessions, item.used, -i.sessions)
    } else {
        -dom::session_value(item.value_cents, item.sessions, used_after, i.sessions)
    };
    repo::add_move(
        &mut ctx.tx,
        &NewMove {
            package_id: id,
            package_item_id: item.id,
            kind: "adjust",
            sessions: i.sessions,
            value_cents: value,
            order_id: None,
            order_item_id: None,
            professional_id: None,
            notes: why,
            created_by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await?;
    ctx.audit(
        "package.adjusted",
        "client_package",
        Some(id),
        Some(&serde_json::json!({"service": item.service_name, "used": item.used})),
        Some(&serde_json::json!({"service": item.service_name, "used": used_after, "reason": why})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInput {
    pub reason: String,
    /// Devolve o valor das sessões que sobram como crédito do cliente.
    #[serde(default)]
    pub refund_credit: bool,
    pub version: Option<i64>,
}

#[utoipa::path(post, path = "/api/packages/{id}/cancel", tag = "packages", request_body = CancelInput,
    responses((status = 200, body = PackageDetail), (status = 409)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CancelInput>,
) -> ApiResult<Json<PackageDetail>> {
    ctx.require(Module::Packages, Action::Special)?;
    let why = reason(&i.reason)?;
    repo::lock(&mut ctx.tx, id).await?;
    let p = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    check_version(&p, i.version)?;
    if p.cancelled_at.is_some() {
        return Err(ApiError::rule("Pacote já cancelado."));
    }
    let items = repo::items(&mut ctx.tx, id).await?;
    let by = Some(ctx.user.id.into_uuid());
    let mut refund = 0_i64;
    for it in &items {
        let left = it.sessions - it.used;
        if left <= 0 {
            continue;
        }
        let value = dom::session_value(it.value_cents, it.sessions, it.used, left);
        refund += value;
        repo::add_move(
            &mut ctx.tx,
            &NewMove {
                package_id: id,
                package_item_id: it.id,
                kind: "cancel",
                sessions: -left,
                value_cents: value,
                order_id: None,
                order_item_id: None,
                professional_id: None,
                notes: why,
                created_by: by,
            },
        )
        .await?;
    }
    let refund = if i.refund_credit { refund } else { 0 };
    if refund > 0 {
        clients::lock_wallet(&mut ctx.tx, p.client_id).await?;
        clients::ledger_add(
            &mut ctx.tx,
            p.client_id,
            "credit",
            refund,
            None,
            &format!("Cancelamento do pacote {}", p.name),
            Some(("package", id)),
            by,
        )
        .await?;
    }
    repo::cancel(&mut ctx.tx, id, why, refund).await?;
    ctx.audit(
        "package.cancelled",
        "client_package",
        Some(id),
        Some(&serde_json::json!({"sessions": p.sessions, "used": p.used})),
        Some(&serde_json::json!({"reason": why, "refund_cents": refund})),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---- Ajustes do módulo ----

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PackageSettings {
    /// Dias antes do vencimento para avisar o cliente (0 desliga).
    pub warn_days: i32,
}

#[utoipa::path(get, path = "/api/packages/settings", tag = "packages",
    responses((status = 200, body = PackageSettings)))]
pub async fn settings(mut ctx: Ctx) -> ApiResult<Json<PackageSettings>> {
    ctx.require(Module::Packages, Action::Access)?;
    Ok(Json(PackageSettings {
        warn_days: repo::warn_days(&mut ctx.tx).await?,
    }))
}

#[utoipa::path(put, path = "/api/packages/settings", tag = "packages", request_body = PackageSettings,
    responses((status = 200, body = PackageSettings)))]
pub async fn set_settings(
    mut ctx: Ctx,
    Json(i): Json<PackageSettings>,
) -> ApiResult<Json<PackageSettings>> {
    ctx.require(Module::Packages, Action::Edit)?;
    if !(0..=60).contains(&i.warn_days) {
        return Err(ApiError::invalid("warn_days", "De 0 a 60 dias."));
    }
    let before = repo::warn_days(&mut ctx.tx).await?;
    repo::set_warn_days(&mut ctx.tx, i.warn_days).await?;
    ctx.audit(
        "package.settings",
        "tenant",
        None,
        Some(&serde_json::json!({"warn_days": before})),
        Some(&serde_json::json!({"warn_days": i.warn_days})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(i))
}

// ---- Aviso de vencimento (PC-03) ----

/// Enfileira o WhatsApp de "pacote vencendo" para cada salão. Roda de hora
/// em hora; cada pacote é avisado uma vez (estender a validade rearma).
pub async fn warn_expiring_all(
    pool: &mayas_db::PgPool,
    domain: &str,
) -> Result<u64, mayas_db::DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(pool, t.into()).await?;
        n += warn_expiring(&mut tx, domain, None).await?;
        tx.commit().await?;
    }
    Ok(n)
}

/// Avisa pacotes vencendo. `hour` força a hora local (testes); `None` usa o relógio.
pub async fn warn_expiring(
    tx: &mut TenantTx,
    domain: &str,
    hour: Option<i32>,
) -> Result<u64, mayas_db::DbError> {
    use mayas_domain::automation::{self as auto, Kind};
    // Texto, liga/desliga e hora vêm da automação "Pacote vencendo" (MK-05).
    let k = Kind::PackageExpiring;
    mayas_db::repo::automations::ensure(
        tx,
        &[mayas_db::repo::automations::Default {
            kind: k.as_str(),
            enabled: k.default_enabled(),
            template: k.default_template(),
            offset: k.default_offset(),
        }],
    )
    .await?;
    let Some(a) = mayas_db::repo::automations::get(tx, k.as_str()).await? else {
        return Ok(0);
    };
    let days = repo::warn_days(tx).await?;
    if days <= 0 || !a.enabled {
        return Ok(0);
    }
    let tz = agenda_repo::timezone(tx).await?;
    let (today, now_min) = agenda_repo::local_now(tx, &tz).await?;
    if !auto::in_window(k, a.send_hour, hour.unwrap_or(now_min / 60)) {
        return Ok(0);
    }
    let until = today
        .checked_add(time::Duration::days(i64::from(days)))
        .unwrap_or(today);
    let salon = agenda_repo::salon_name(tx).await?;
    let slug = mayas_db::repo::automations::slug(tx).await?;
    let mut n = 0;
    for p in repo::to_warn(tx, today, until).await? {
        let remaining = i32::try_from(p.remaining).unwrap_or(0);
        if !dom::should_warn(p.expires_on, today, days, remaining, false, false) {
            continue;
        }
        if let Some(phone) = p.phone.as_deref() {
            let s = if remaining == 1 {
                "sessão"
            } else {
                "sessões"
            };
            let sessions = format!("{remaining} {s}");
            let date = mayas_db::fmt::br_date(p.expires_on);
            let link = format!("https://{domain}/s/{slug}");
            let body = auto::render(
                &a.template,
                &[
                    ("nome", auto::first_name(&p.client_name)),
                    ("salao", &salon),
                    ("pacote", &p.name),
                    ("data", &date),
                    ("sessoes", &sessions),
                    ("link", &link),
                ],
            );
            agenda_repo::enqueue_message(
                tx,
                "whatsapp",
                phone,
                Some(p.client_id),
                "package_expiring",
                &body,
                Some(("client_package", p.id)),
            )
            .await?;
            n += 1;
        }
        repo::mark_warned(tx, p.id).await?;
    }
    Ok(n)
}
