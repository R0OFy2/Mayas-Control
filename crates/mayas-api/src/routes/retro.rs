//! Retrospectiva anual do salão (RL-08): cartões com os números do ano e
//! link para compartilhar (com ou sem valores em reais).

use axum::extract::State;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::retro as repo;
use mayas_domain::access::{Action, Module};
use mayas_domain::retro::{self as dom, Card};
use serde::{Deserialize, Serialize};
use time::Duration;
use utoipa::ToSchema;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

pub const TOKEN_KIND: &str = "retrospective";

#[derive(Debug, Serialize, ToSchema)]
pub struct RetroCard {
    pub key: String,
    pub title: String,
    pub value: String,
    pub caption: String,
    pub items: Vec<String>,
}

impl From<Card> for RetroCard {
    fn from(c: Card) -> Self {
        Self {
            key: c.key.into(),
            title: c.title,
            value: c.value,
            caption: c.caption,
            items: c.items,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RetroView {
    pub year: i32,
    /// Anos com comandas, do mais recente ao mais antigo.
    pub years: Vec<i32>,
    /// Ano em andamento (números até hoje).
    pub partial: bool,
    pub salon: String,
    pub accent_color: String,
    pub cards: Vec<RetroCard>,
    /// Faturamento por mês (para o gráfico); vazio no link sem valores.
    pub by_month: Vec<i64>,
    pub can_share: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RetroQuery {
    pub year: Option<i32>,
}

async fn build(tx: &mut TenantTx, year: Option<i32>, money: bool) -> ApiResult<RetroView> {
    let tz = agenda_repo::timezone(tx).await?;
    let (today, _) = agenda_repo::local_now(tx, &tz).await?;
    let mut years = repo::years(tx, &tz).await?;
    if !years.contains(&today.year()) {
        years.insert(0, today.year());
    }
    let year = year.unwrap_or_else(|| {
        // Em janeiro, o padrão é o ano que acabou.
        if u8::from(today.month()) == 1 && years.contains(&(today.year() - 1)) {
            today.year() - 1
        } else {
            today.year()
        }
    });
    let (from, to, partial) = dom::range(year, today)
        .ok_or_else(|| ApiError::invalid("year", "Ano ainda não começou."))?;
    let mut y = repo::year(tx, &tz, year, from, to).await?;
    if partial {
        y.until = Some(to);
    }
    // Comparação com o mesmo período do ano anterior.
    let prev = match dom::range(year - 1, today) {
        Some((pf, pt, _)) => {
            let pt = if partial {
                (to - Duration::days(365)).max(pf)
            } else {
                pt
            };
            Some(repo::year(tx, &tz, year - 1, pf, pt).await?)
        }
        None => None,
    };
    let company = mayas_db::repo::tenants::company(tx).await?;
    let cards = dom::cards(&y, prev.as_ref(), &company.settings.name, money);
    Ok(RetroView {
        year,
        years,
        partial,
        salon: company.settings.name,
        accent_color: company.settings.accent_color,
        cards: cards.into_iter().map(Into::into).collect(),
        by_month: if money { y.by_month } else { Vec::new() },
        can_share: false,
    })
}

#[utoipa::path(get, path = "/api/reports/retrospective", tag = "reports", params(("year" = Option<i32>, Query)),
    responses((status = 200, body = RetroView), (status = 403)))]
pub async fn get(mut ctx: Ctx, Query(q): Query<RetroQuery>) -> ApiResult<Json<RetroView>> {
    ctx.require(Module::Reports, Action::Access)?;
    // Números do salão todo: quem vê só os seus não abre.
    if ctx.own_professional_filter(Module::Reports).is_some() {
        return Err(ApiError::Forbidden);
    }
    let mut v = build(&mut ctx.tx, q.year, true).await?;
    v.can_share = ctx.can(Module::Reports, Action::Special);
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ShareInput {
    pub year: i32,
    /// Mostrar valores em reais no link.
    #[serde(default)]
    pub show_money: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShareResult {
    /// Caminho público: /retrospectiva/{token} (vale 60 dias).
    pub path: String,
}

#[utoipa::path(post, path = "/api/reports/retrospective/share", tag = "reports", request_body = ShareInput,
    responses((status = 200, body = ShareResult), (status = 403)))]
pub async fn share(mut ctx: Ctx, Json(i): Json<ShareInput>) -> ApiResult<Json<ShareResult>> {
    ctx.require(Module::Reports, Action::Special)?;
    if ctx.own_professional_filter(Module::Reports).is_some() {
        return Err(ApiError::Forbidden);
    }
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let (today, _) = agenda_repo::local_now(&mut ctx.tx, &tz).await?;
    dom::range(i.year, today).ok_or_else(|| ApiError::invalid("year", "Ano ainda não começou."))?;
    let token = crate::auth::new_token()?;
    // O ano e a escolha de valores vão no id de referência: 2025 / 2025 + 1 bit.
    let reference =
        uuid::Uuid::from_u128((u128::from(i.year.unsigned_abs()) << 1) | u128::from(i.show_money));
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        TOKEN_KIND,
        reference,
        time::OffsetDateTime::now_utc() + Duration::days(60),
    )
    .await?;
    ctx.audit(
        "report.retrospective_shared",
        "tenant",
        None,
        NONE,
        Some(&serde_json::json!({"year": i.year, "show_money": i.show_money})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(ShareResult {
        path: format!("/retrospectiva/{token}"),
    }))
}

#[utoipa::path(get, path = "/api/public/retrospective/{token}", tag = "reports",
    responses((status = 200, body = RetroView), (status = 404)))]
pub async fn public(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<RetroView>> {
    if token.len() > 128 {
        return Err(ApiError::NotFound);
    }
    let hash = hex::encode(crate::auth::token_hash(&token));
    let (tenant, reference) = agenda_repo::resolve_public_token(&state.pool, &hash, TOKEN_KIND)
        .await?
        .ok_or(ApiError::NotFound)?;
    let r = reference.as_u128();
    let year = i32::try_from(r >> 1).map_err(|_| ApiError::NotFound)?;
    let money = r & 1 == 1;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let v = build(&mut tx, Some(year), money).await?;
    tx.commit().await?;
    Ok(Json(v))
}
