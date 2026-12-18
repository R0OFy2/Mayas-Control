//! Fidelidade por pontos e níveis e indicação premiada (MK-11).
//!
//! Pontos entram ao fechar a comanda (sobre o que foi pago sem cashback) e
//! saem por estorno ao reabrir. A indicação vem do link da cliente (reserva
//! online com `?indicacao=`) ou do campo "indicada por" do cadastro; as duas
//! ganham quando a indicada fecha a primeira comanda.

use axum::extract::State;
use axum::http::StatusCode;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::clients as clients_repo;
use mayas_db::repo::loyalty::{self as repo, NewPoints, Overview, PointRow, Referral, Reward};
use mayas_domain::access::{Action, Module};
use mayas_domain::loyalty::{self as dom, Entry, Settings};
use serde::{Deserialize, Serialize};
use time::{Date, Duration};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::routes::clients::load_visible;
use crate::{ApiError, ApiResult, AppState};

fn first(name: &str) -> String {
    name.split_whitespace().next().unwrap_or("").to_owned()
}

fn plural(n: i64) -> &'static str {
    if n == 1 { "ponto" } else { "pontos" }
}

// ---- Programa (Marketing > Fidelidade) ----

#[derive(Debug, Serialize, ToSchema)]
pub struct ProgramView {
    #[schema(value_type = Object)]
    pub settings: Settings,
    pub overview: Overview,
    pub rewards: Vec<Reward>,
    pub referrals: Vec<Referral>,
    pub can_edit: bool,
}

#[utoipa::path(get, path = "/api/loyalty", tag = "marketing", responses((status = 200, body = ProgramView)))]
pub async fn get(mut ctx: Ctx) -> ApiResult<Json<ProgramView>> {
    ctx.require(Module::Marketing, Action::Access)?;
    let v = ProgramView {
        settings: repo::settings(&mut ctx.tx).await?,
        overview: repo::overview(&mut ctx.tx).await?,
        rewards: repo::rewards(&mut ctx.tx).await?,
        referrals: repo::referrals(&mut ctx.tx, None, 50).await?,
        can_edit: ctx.can(Module::Marketing, Action::Edit),
    };
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(put, path = "/api/loyalty/settings", tag = "marketing", request_body = Object,
    responses((status = 200, body = Object), (status = 400)))]
pub async fn put_settings(mut ctx: Ctx, Json(mut s): Json<Settings>) -> ApiResult<Json<Settings>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    for t in &mut s.tiers {
        t.name = t.name.trim().to_owned();
    }
    s.validate().map_err(|(f, m)| ApiError::invalid(f, m))?;
    let before = repo::settings(&mut ctx.tx).await?;
    repo::set_settings(&mut ctx.tx, &s).await?;
    ctx.audit("loyalty.settings", "tenant", None, Some(&before), Some(&s))
        .await?;
    ctx.commit().await?;
    Ok(Json(s))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RewardInput {
    pub name: String,
    pub points: i32,
    #[serde(default)]
    pub credit_cents: i64,
    #[serde(default = "yes")]
    pub active: bool,
    pub version: Option<i64>,
}

const fn yes() -> bool {
    true
}

fn check_reward(i: &RewardInput) -> ApiResult<String> {
    let name = i.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::invalid(
            "name",
            "Dê um nome de até 80 letras ao prêmio.",
        ));
    }
    if !(1..=1_000_000).contains(&i.points) {
        return Err(ApiError::invalid("points", "De 1 a 1.000.000 pontos."));
    }
    if !(0..=10_000_000).contains(&i.credit_cents) {
        return Err(ApiError::invalid(
            "credit_cents",
            "Crédito de até R$ 100.000,00.",
        ));
    }
    Ok(name)
}

#[utoipa::path(post, path = "/api/loyalty/rewards", tag = "marketing", request_body = RewardInput,
    responses((status = 201, body = Reward), (status = 400)))]
pub async fn create_reward(
    mut ctx: Ctx,
    Json(i): Json<RewardInput>,
) -> ApiResult<(StatusCode, Json<Reward>)> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let name = check_reward(&i)?;
    let id = Uuid::now_v7();
    repo::insert_reward(&mut ctx.tx, id, &name, i.points, i.credit_cents).await?;
    let r = repo::reward(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "loyalty.reward_created",
        "loyalty_reward",
        Some(id),
        NONE,
        Some(&r),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(r)))
}

#[utoipa::path(put, path = "/api/loyalty/rewards/{id}", tag = "marketing", request_body = RewardInput,
    responses((status = 200, body = Reward), (status = 409)))]
pub async fn update_reward(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<RewardInput>,
) -> ApiResult<Json<Reward>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    let name = check_reward(&i)?;
    let before = repo::reward(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let version = i.version.unwrap_or(before.version);
    if !repo::update_reward(
        &mut ctx.tx,
        id,
        version,
        &name,
        i.points,
        i.credit_cents,
        i.active,
    )
    .await?
    {
        return Err(ApiError::Conflict);
    }
    let r = repo::reward(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "loyalty.reward_updated",
        "loyalty_reward",
        Some(id),
        Some(&before),
        Some(&r),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(r))
}

// ---- Cartão da cliente ----

#[derive(Debug, Serialize, ToSchema)]
pub struct TierView {
    pub name: String,
    pub bonus_bp: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClientLoyalty {
    pub enabled: bool,
    pub balance: i64,
    pub expiring: i64,
    #[serde(with = "mayas_db::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub expiring_on: Option<Date>,
    pub earned_12m: i64,
    pub tier: TierView,
    pub next_tier: Option<TierView>,
    pub next_missing: Option<i64>,
    pub history: Vec<PointRow>,
    pub rewards: Vec<Reward>,
    pub referral_enabled: bool,
    pub referral_code: Option<String>,
    /// Caminho do link de indicação (/s/{slug}?indicacao=...).
    pub referral_path: Option<String>,
    pub referral_url: Option<String>,
    pub referrals: Vec<Referral>,
    pub referrer_points: u32,
    pub referred_points: u32,
    pub can_redeem: bool,
    pub can_adjust: bool,
}

async fn today_tz(tx: &mut TenantTx) -> ApiResult<(String, Date)> {
    let tz = agenda_repo::timezone(tx).await?;
    let (today, _) = agenda_repo::local_now(tx, &tz).await?;
    Ok((tz, today))
}

async fn balance(
    tx: &mut TenantTx,
    tz: &str,
    today: Date,
    client: Uuid,
) -> ApiResult<dom::Balance> {
    let es: Vec<Entry> = repo::entries(tx, tz, client)
        .await?
        .into_iter()
        .map(|(on, points, expires_on)| Entry {
            on,
            points,
            expires_on,
        })
        .collect();
    Ok(dom::balance(&es, today))
}

/// Código de indicação da cliente (cria na primeira vez).
async fn ensure_code(tx: &mut TenantTx, client: Uuid) -> ApiResult<String> {
    if let Some(c) = repo::code(tx, client).await? {
        return Ok(c);
    }
    for _ in 0..8 {
        let code = dom::referral_code(Uuid::new_v4().as_u128());
        if repo::set_code(tx, client, &code).await? {
            return Ok(code);
        }
        if let Some(c) = repo::code(tx, client).await? {
            return Ok(c);
        }
    }
    Err(ApiError::Conflict)
}

async fn client_view(ctx: &mut Ctx, id: Uuid) -> ApiResult<ClientLoyalty> {
    let c = load_visible(ctx, id).await?;
    let cfg = repo::settings(&mut ctx.tx).await?;
    let (tz, today) = today_tz(&mut ctx.tx).await?;
    let b = balance(&mut ctx.tx, &tz, today, id).await?;
    let earned = repo::earned_since(&mut ctx.tx, &tz, id, today - Duration::days(365)).await?;
    let (ti, missing) = cfg.tier(earned);
    let t = &cfg.tiers[ti];
    let next = cfg.tiers.get(ti + 1).map(|n| TierView {
        name: n.name.clone(),
        bonus_bp: n.bonus_bp,
    });
    let can_redeem = ctx.can(Module::Clients, Action::Edit);
    let (code, path, url) =
        if cfg.enabled && cfg.referral_enabled && c.anonymized_at.is_none() && !c.blocked {
            let code = ensure_code(&mut ctx.tx, id).await?;
            let slug = mayas_db::repo::automations::slug(&mut ctx.tx).await?;
            let path = format!("/s/{slug}?indicacao={code}");
            let url = format!("https://{}{path}", ctx.state.config.public_domain);
            (Some(code), Some(path), Some(url))
        } else {
            (None, None, None)
        };
    Ok(ClientLoyalty {
        enabled: cfg.enabled,
        balance: b.available,
        expiring: b.expiring,
        expiring_on: b.expiring_on,
        earned_12m: earned,
        tier: TierView {
            name: t.name.clone(),
            bonus_bp: t.bonus_bp,
        },
        next_tier: next,
        next_missing: missing,
        history: repo::history(&mut ctx.tx, id).await?,
        rewards: repo::rewards(&mut ctx.tx)
            .await?
            .into_iter()
            .filter(|r| r.active)
            .collect(),
        referral_enabled: cfg.referral_enabled,
        referral_code: code,
        referral_path: path,
        referral_url: url,
        referrals: repo::referrals(&mut ctx.tx, Some(id), 100).await?,
        referrer_points: cfg.referrer_points,
        referred_points: cfg.referred_points,
        can_redeem,
        can_adjust: ctx.can(Module::Marketing, Action::Edit),
    })
}

#[utoipa::path(get, path = "/api/clients/{id}/loyalty", tag = "clients", responses((status = 200, body = ClientLoyalty)))]
pub async fn client(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ClientLoyalty>> {
    ctx.require(Module::Clients, Action::Access)?;
    let v = client_view(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RedeemInput {
    pub reward_id: Uuid,
}

#[utoipa::path(post, path = "/api/clients/{id}/loyalty/redeem", tag = "clients", request_body = RedeemInput,
    responses((status = 200, body = ClientLoyalty), (status = 409)))]
pub async fn redeem(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<RedeemInput>,
) -> ApiResult<Json<ClientLoyalty>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let c = load_visible(&mut ctx, id).await?;
    let cfg = repo::settings(&mut ctx.tx).await?;
    if !cfg.enabled {
        return Err(ApiError::rule("O programa de fidelidade está desligado."));
    }
    if c.anonymized_at.is_some() {
        return Err(ApiError::NotFound);
    }
    // Uma troca por vez por cliente.
    sqlx::query("SELECT 1 FROM clients WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(ctx.tx.conn())
        .await
        .map_err(mayas_db::DbError::from)?;
    let r = repo::reward(&mut ctx.tx, i.reward_id)
        .await?
        .filter(|r| r.active)
        .ok_or_else(|| ApiError::invalid("reward_id", "Prêmio não encontrado ou desativado."))?;
    let (tz, today) = today_tz(&mut ctx.tx).await?;
    let b = balance(&mut ctx.tx, &tz, today, id).await?;
    let cost = i64::from(r.points);
    if b.available < cost {
        return Err(ApiError::rule(format!(
            "{} tem {} {}; o prêmio pede {}.",
            first(&c.full_name),
            b.available,
            plural(b.available),
            cost
        )));
    }
    let by = Some(ctx.user.id.into_uuid());
    repo::add(
        &mut ctx.tx,
        &NewPoints {
            client_id: id,
            kind: "redeem",
            points: -cost,
            expires_on: None,
            order_id: None,
            reward_id: Some(r.id),
            referral_id: None,
            reason: &format!("Troca: {}", r.name),
            by,
        },
    )
    .await?;
    if r.credit_cents > 0 {
        clients_repo::ledger_add(
            &mut ctx.tx,
            id,
            "credit",
            r.credit_cents,
            None,
            &format!("Troca de pontos: {}", r.name),
            Some(("loyalty_reward", r.id)),
            by,
        )
        .await?;
    }
    ctx.audit(
        "loyalty.redeemed",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"reward": r.name, "points": cost, "credit_cents": r.credit_cents, "balance_after": b.available - cost})),
    )
    .await?;
    let v = client_view(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdjustInput {
    pub points: i64,
    pub reason: String,
}

#[utoipa::path(post, path = "/api/clients/{id}/loyalty/adjust", tag = "clients", request_body = AdjustInput,
    responses((status = 200, body = ClientLoyalty), (status = 400)))]
pub async fn adjust(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<AdjustInput>,
) -> ApiResult<Json<ClientLoyalty>> {
    ctx.require(Module::Marketing, Action::Edit)?;
    load_visible(&mut ctx, id).await?;
    let reason = i.reason.trim();
    if reason.is_empty() || reason.chars().count() > 200 {
        return Err(ApiError::invalid(
            "reason",
            "Diga o motivo do ajuste (até 200 letras).",
        ));
    }
    if i.points == 0 || i.points.abs() > 100_000 {
        return Err(ApiError::invalid(
            "points",
            "Ajuste de 1 a 100.000 pontos, para mais ou para menos.",
        ));
    }
    let cfg = repo::settings(&mut ctx.tx).await?;
    let (tz, today) = today_tz(&mut ctx.tx).await?;
    if i.points < 0 && balance(&mut ctx.tx, &tz, today, id).await?.available < -i.points {
        return Err(ApiError::rule(
            "A cliente não tem tantos pontos para tirar.",
        ));
    }
    repo::add(
        &mut ctx.tx,
        &NewPoints {
            client_id: id,
            kind: "adjust",
            points: i.points,
            expires_on: (i.points > 0).then(|| cfg.expiry(today)),
            order_id: None,
            reward_id: None,
            referral_id: None,
            reason,
            by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await?;
    ctx.audit(
        "loyalty.adjusted",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"points": i.points, "reason": reason})),
    )
    .await?;
    let v = client_view(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

// ---- Link público ----

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicReferral {
    pub referrer_first_name: String,
    pub referred_points: u32,
}

#[utoipa::path(get, path = "/api/public/salon/{slug}/referral/{code}", tag = "public",
    responses((status = 200, body = PublicReferral), (status = 404)))]
pub async fn public_referral(
    State(state): State<AppState>,
    Path((slug, code)): Path<(String, String)>,
) -> ApiResult<Json<PublicReferral>> {
    let code = code.trim().to_uppercase();
    if code.len() > 12 {
        return Err(ApiError::NotFound);
    }
    let mut tx = super::booking::open(&state, &slug).await?;
    let cfg = repo::settings(&mut tx).await?;
    if !cfg.enabled || !cfg.referral_enabled {
        return Err(ApiError::NotFound);
    }
    let (_, name, blocked) = repo::by_code(&mut tx, &code)
        .await?
        .ok_or(ApiError::NotFound)?;
    if blocked {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    Ok(Json(PublicReferral {
        referrer_first_name: first(&name),
        referred_points: cfg.referred_points,
    }))
}

/// Liga a cliente da reserva online a quem indicou (se ela ainda não fechou
/// comanda e não foi indicada antes). Código inválido é ignorado.
pub(crate) async fn attach_from_link(tx: &mut TenantTx, code: &str, client: Uuid) -> ApiResult<()> {
    let cfg = repo::settings(tx).await?;
    if !cfg.enabled || !cfg.referral_enabled {
        return Ok(());
    }
    let Some((referrer, _, blocked)) = repo::by_code(tx, &code.trim().to_uppercase()).await? else {
        return Ok(());
    };
    if blocked || referrer == client {
        return Ok(());
    }
    if repo::referral_of(tx, client).await?.is_some()
        || repo::billed_orders(tx, client, None).await? > 0
    {
        return Ok(());
    }
    repo::insert_referral(tx, referrer, client, "link", None).await?;
    Ok(())
}

// ---- Ganchos da comanda ----

/// Ao fechar a comanda: pontos da cliente e, se for a primeira comanda dela,
/// a recompensa da indicação. Devolve os pontos dados à cliente.
pub(crate) async fn on_billed(
    tx: &mut TenantTx,
    order: Uuid,
    number: i64,
    client: Uuid,
    paid_cents: i64,
    by: Option<Uuid>,
) -> ApiResult<i64> {
    let cfg = repo::settings(tx).await?;
    if !cfg.enabled {
        return Ok(0);
    }
    let (tz, today) = today_tz(tx).await?;
    let earned = repo::earned_since(tx, &tz, client, today - Duration::days(365)).await?;
    let (ti, _) = cfg.tier(earned);
    let pts = cfg.earn(paid_cents, cfg.tiers[ti].bonus_bp);
    let expires = Some(cfg.expiry(today));
    let mut given = 0;
    if pts > 0 {
        repo::add(
            tx,
            &NewPoints {
                client_id: client,
                kind: "earn",
                points: pts,
                expires_on: expires,
                order_id: Some(order),
                reward_id: None,
                referral_id: None,
                reason: &format!("Comanda nº {number}"),
                by,
            },
        )
        .await?;
        given += pts;
    }
    if !cfg.referral_enabled || repo::billed_orders(tx, client, Some(order)).await? > 0 {
        return Ok(given);
    }
    let mut referral = repo::referral_of(tx, client).await?;
    if referral.is_none()
        && let Some(r) = repo::referred_by(tx, client).await?
        && r != client
    {
        let id = repo::insert_referral(tx, r, client, "manual", by).await?;
        referral = Some((id, r, "pending".into()));
    }
    let Some((rid, referrer, status)) = referral else {
        return Ok(given);
    };
    if status != "pending" {
        return Ok(given);
    }
    let (rp, dp) = (
        i64::from(cfg.referrer_points),
        i64::from(cfg.referred_points),
    );
    let referred_name = repo::contact(tx, client)
        .await?
        .map(|c| c.0)
        .unwrap_or_default();
    let referrer_contact = repo::contact(tx, referrer).await?;
    for (who, p, why) in [
        (client, dp, "Bônus de boas-vindas da indicação".to_owned()),
        (
            referrer,
            rp,
            format!("Indicação de {}", first(&referred_name)),
        ),
    ] {
        if p > 0 {
            repo::add(
                tx,
                &NewPoints {
                    client_id: who,
                    kind: "referral",
                    points: p,
                    expires_on: expires,
                    order_id: Some(order),
                    reward_id: None,
                    referral_id: Some(rid),
                    reason: &why,
                    by,
                },
            )
            .await?;
        }
    }
    given += dp;
    repo::set_referral(tx, rid, "rewarded", Some(order), rp, dp).await?;
    if rp > 0
        && let Some((name, Some(phone), true)) = referrer_contact
    {
        let body = format!(
            "Oi, {}! Sua indicação deu certo: {} fez a primeira visita e você ganhou {rp} {} de fidelidade. Obrigada por indicar!",
            first(&name),
            first(&referred_name),
            plural(rp)
        );
        agenda_repo::enqueue_message(
            tx,
            "whatsapp",
            &phone,
            Some(referrer),
            "referral_reward",
            &body,
            Some(("referral", rid)),
        )
        .await?;
    }
    Ok(given)
}

/// Ao reabrir a comanda: estorna os pontos que ela deu e volta a indicação
/// para pendente.
pub(crate) async fn on_reopened(
    tx: &mut TenantTx,
    order: Uuid,
    number: i64,
    by: Option<Uuid>,
) -> ApiResult<()> {
    let rows = repo::order_points(tx, order).await?;
    let mut refs = Vec::new();
    for (client, pts, referral) in rows {
        repo::add(
            tx,
            &NewPoints {
                client_id: client,
                kind: "reversal",
                points: -pts,
                expires_on: None,
                order_id: Some(order),
                reward_id: None,
                referral_id: referral,
                reason: &format!("Estorno da comanda nº {number}"),
                by,
            },
        )
        .await?;
        if let Some(r) = referral
            && !refs.contains(&r)
        {
            refs.push(r);
        }
    }
    for r in refs {
        repo::set_referral(tx, r, "pending", None, 0, 0).await?;
    }
    Ok(())
}
