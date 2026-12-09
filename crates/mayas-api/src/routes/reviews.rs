//! Avaliações pós-atendimento e NPS (MK-09). O cliente avalia pelo link do
//! recibo (ou do pedido de avaliação); nota baixa vira tarefa do gerente.

use std::collections::BTreeMap;

use axum::extract::State;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::reviews::{self as repo, NewReview, Review, ReviewFilter};
use mayas_db::repo::{notifications, orders};
use mayas_domain::access::{Action, Module, Scope};
use mayas_domain::review::{self as dom, Nps};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::Ctx;
use crate::extract::{Json, Path, Query};
use crate::{ApiError, ApiResult, AppState};

// ---- Público ----

/// Resolve o link do recibo ou do pedido de avaliação.
async fn resolve(state: &AppState, token: &str) -> ApiResult<(Uuid, Uuid)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    for kind in ["receipt", "review"] {
        if let Some(r) = agenda_repo::resolve_public_token(&state.pool, &hash, kind).await? {
            return Ok(r);
        }
    }
    Err(ApiError::NotFound)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicReviewForm {
    pub salon: String,
    pub order_number: i64,
    pub client_first_name: Option<String>,
    pub billed_at: Option<String>,
    pub professionals: Vec<String>,
    pub services: Vec<String>,
    /// Já avaliado: mostra o agradecimento.
    pub answered: bool,
}

#[utoipa::path(get, path = "/api/public/review/{token}", tag = "public",
    responses((status = 200, body = PublicReviewForm), (status = 404)))]
pub async fn public_form(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicReviewForm>> {
    let (tenant, order) = resolve(&state, &token).await?;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let o = orders::get(&mut tx, order)
        .await?
        .filter(|o| o.status == "billed")
        .ok_or(ApiError::NotFound)?;
    let items = orders::items(&mut tx, order).await?;
    let mut pros: Vec<String> = items
        .iter()
        .filter_map(|i| i.professional_name.clone())
        .collect();
    pros.dedup();
    Ok(Json(PublicReviewForm {
        salon: agenda_repo::salon_name(&mut tx).await?,
        order_number: o.number,
        client_first_name: o
            .client_name
            .as_deref()
            .and_then(|n| n.split_whitespace().next())
            .map(str::to_owned),
        billed_at: o.billed_at.and_then(|d| {
            d.format(&time::format_description::well_known::Rfc3339)
                .ok()
        }),
        professionals: pros,
        services: items
            .iter()
            .filter(|i| i.kind == "service")
            .map(|i| i.description.clone())
            .collect(),
        answered: repo::for_order(&mut tx, order).await?.is_some(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublicReviewInput {
    /// 0 a 10.
    pub score: i32,
    #[serde(default)]
    pub comment: String,
    /// Autoriza mostrar o comentário na página do salão.
    #[serde(default)]
    pub allow_public: bool,
}

#[utoipa::path(post, path = "/api/public/review/{token}", tag = "public", request_body = PublicReviewInput,
    responses((status = 200), (status = 409)))]
pub async fn public_submit(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(i): Json<PublicReviewInput>,
) -> ApiResult<Json<serde_json::Value>> {
    if !dom::valid(i.score) {
        return Err(ApiError::invalid("score", "Escolha uma nota de 0 a 10."));
    }
    let comment: String = i.comment.trim().chars().take(1000).collect();
    let (tenant, order) = resolve(&state, &token).await?;
    let mut tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    let o = orders::get(&mut tx, order)
        .await?
        .filter(|o| o.status == "billed")
        .ok_or(ApiError::NotFound)?;
    if repo::for_order(&mut tx, order).await?.is_some() {
        return Err(ApiError::rule(
            "Este atendimento já foi avaliado. Obrigado!",
        ));
    }
    let items = orders::items(&mut tx, order).await?;
    let pro = items
        .iter()
        .find(|i| i.kind == "service")
        .or_else(|| items.first())
        .and_then(|i| i.professional_id);
    let low = dom::needs_followup(i.score);
    let id = repo::insert(
        &mut tx,
        &NewReview {
            order_id: order,
            client_id: o.client_id,
            professional_id: pro,
            score: i.score,
            comment: &comment,
            allow_public: i.allow_public,
            followup: if low { "open" } else { "none" },
        },
    )
    .await?;
    if low {
        let who = o.client_name.as_deref().unwrap_or("Cliente");
        let body = if comment.is_empty() {
            format!("Comanda nº {}. Ligue para entender o que houve.", o.number)
        } else {
            format!(
                "Comanda nº {}: \"{}\"",
                o.number,
                comment.chars().take(140).collect::<String>()
            )
        };
        for u in repo::managers(&mut tx).await? {
            notifications::push(
                &mut tx,
                u,
                "review.low",
                &format!("{who} deu nota {} ao atendimento", i.score),
                &body,
                Some(&format!("/marketing?visao=avaliacoes&id={id}")),
            )
            .await?;
        }
    }
    mayas_db::repo::audit::log(
        &mut tx,
        None,
        "review.received",
        "review",
        Some(id),
        crate::auth::NONE,
        Some(&serde_json::json!({"order_id": order, "score": i.score})),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(serde_json::json!({"ok": true})))
}

// ---- Painel ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ProfessionalNps {
    pub professional_id: Uuid,
    pub professional_name: String,
    #[schema(value_type = Object)]
    pub nps: Nps,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewList {
    pub reviews: Vec<Review>,
    #[schema(value_type = Object)]
    pub nps: Nps,
    pub by_professional: Vec<ProfessionalNps>,
    pub open_followups: i64,
}

#[utoipa::path(get, path = "/api/reviews", tag = "marketing", params(ReviewFilter),
    responses((status = 200, body = ReviewList)))]
pub async fn list(mut ctx: Ctx, Query(f): Query<ReviewFilter>) -> ApiResult<Json<ReviewList>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let own = match ctx.scope(Module::Marketing) {
        Scope::All => None,
        Scope::Own => Some(
            ctx.professional_id
                .map_or_else(Uuid::nil, |p| p.into_uuid()),
        ),
    };
    let tz = agenda_repo::timezone(&mut ctx.tx).await?;
    let all = repo::list(
        &mut ctx.tx,
        &tz,
        &ReviewFilter {
            open: false,
            ..f.clone()
        },
        own,
    )
    .await?;
    let nps = dom::nps(&all.iter().map(|r| r.score).collect::<Vec<_>>());
    let mut by: BTreeMap<(String, Uuid), Vec<i32>> = BTreeMap::new();
    for r in &all {
        if let (Some(p), Some(n)) = (r.professional_id, &r.professional_name) {
            by.entry((n.clone(), p)).or_default().push(r.score);
        }
    }
    let open_followups = all.iter().filter(|r| r.followup == "open").count() as i64;
    let reviews = if f.open {
        all.into_iter().filter(|r| r.followup == "open").collect()
    } else {
        all
    };
    Ok(Json(ReviewList {
        reviews,
        nps,
        by_professional: by
            .into_iter()
            .map(|((name, id), s)| ProfessionalNps {
                professional_id: id,
                professional_name: name,
                nps: dom::nps(&s),
            })
            .collect(),
        open_followups,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FollowupInput {
    /// `open` ou `done`.
    pub status: String,
    #[serde(default)]
    pub notes: String,
}

#[utoipa::path(put, path = "/api/reviews/{id}/followup", tag = "marketing", request_body = FollowupInput,
    responses((status = 200, body = Review)))]
pub async fn followup(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<FollowupInput>,
) -> ApiResult<Json<Review>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    if !matches!(i.status.as_str(), "open" | "done") {
        return Err(ApiError::invalid("status", "Situação inválida."));
    }
    let before = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if i.status == "done" && i.notes.trim().is_empty() {
        return Err(ApiError::invalid(
            "notes",
            "Conte o que foi feito (ex.: liguei e ofereci retorno).",
        ));
    }
    repo::set_followup(
        &mut ctx.tx,
        id,
        &i.status,
        i.notes.trim(),
        ctx.user.id.into_uuid(),
    )
    .await?;
    ctx.audit(
        "review.followup",
        "review",
        Some(id),
        Some(&serde_json::json!({"followup": before.followup})),
        Some(&serde_json::json!({"followup": i.status, "notes": i.notes.trim()})),
    )
    .await?;
    let r = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct VisibilityInput {
    pub hidden: bool,
}

#[utoipa::path(put, path = "/api/reviews/{id}/visibility", tag = "marketing", request_body = VisibilityInput,
    responses((status = 200, body = Review)))]
pub async fn visibility(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<VisibilityInput>,
) -> ApiResult<Json<Review>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    repo::set_hidden(&mut ctx.tx, id, i.hidden).await?;
    ctx.audit(
        "review.visibility",
        "review",
        Some(id),
        crate::auth::NONE,
        Some(&serde_json::json!({"hidden": i.hidden})),
    )
    .await?;
    let r = repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(r))
}
