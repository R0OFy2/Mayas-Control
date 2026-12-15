//! Repasse de comissões por Pix em lote (CO-07).
//!
//! O dono escolhe os fechamentos, confere chave e valor de cada profissional
//! e confirma com o total esperado (a tela velha não paga valor diferente).
//! Os repasses são gravados e confirmados no banco ANTES de qualquer envio;
//! depois cada Pix sai com o id do repasse como chave de idempotência e o
//! resultado é aplicado numa transação própria. Uma queda no meio deixa o
//! repasse pendente, e a rotina reenvia com o mesmo id (o banco não duplica).

use axum::extract::State;
use axum::http::StatusCode;
use mayas_db::DbError;
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::audit;
use mayas_db::repo::commissions as closings_repo;
use mayas_db::repo::finance;
use mayas_db::repo::notifications;
use mayas_db::repo::payouts::{self as repo, Batch, NewPayout, Payout};
use mayas_db::repo::professionals;
use mayas_db::repo::reviews;
use mayas_domain::access::{Action, Module};
use mayas_domain::payout::{self as dom, KeyType};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path, Query};
use crate::integrations::payout::{PayoutRequest, PayoutStatus};
use crate::{ApiError, ApiResult, AppState};
use mayas_domain::catalog::brl;

// ---- Chave Pix da profissional ----

#[derive(Debug, Serialize, ToSchema)]
pub struct KeyView {
    pub key_type: String,
    pub key_type_label: String,
    pub masked: String,
    /// Chave completa só para quem pode editar (dono, gerente ou a própria).
    pub key: Option<String>,
    pub holder_name: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

fn view(k: &repo::PixKey, full: bool) -> KeyView {
    let t = KeyType::parse(&k.key_type).unwrap_or(KeyType::Random);
    KeyView {
        key_type: k.key_type.clone(),
        key_type_label: t.label().to_owned(),
        masked: dom::mask(t, &k.key),
        key: full.then(|| k.key.clone()),
        holder_name: k.holder_name.clone(),
        updated_at: k.updated_at,
    }
}

fn is_self(ctx: &Ctx, pro: Uuid) -> bool {
    ctx.professional_id.map(|p| p.into_uuid()) == Some(pro)
}

fn can_edit_key(ctx: &Ctx, pro: Uuid) -> bool {
    ctx.can(Module::Team, Action::Edit) || is_self(ctx, pro)
}

#[utoipa::path(get, path = "/api/team/professionals/{id}/pix-key", tag = "team",
    params(("id" = Uuid, Path)), responses((status = 200, body = Option<KeyView>)))]
pub async fn get_key(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Option<KeyView>>> {
    let edit = can_edit_key(&ctx, id);
    if !edit && !ctx.can(Module::Commissions, Action::Special) {
        return Err(ApiError::Forbidden);
    }
    let k = repo::key(&mut ctx.tx, id).await?;
    Ok(Json(k.map(|k| view(&k, edit))))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct KeyInput {
    /// cpf, cnpj, email, phone ou random.
    pub key_type: String,
    pub key: String,
    #[serde(default)]
    pub holder_name: String,
}

#[utoipa::path(put, path = "/api/team/professionals/{id}/pix-key", tag = "team", request_body = KeyInput,
    params(("id" = Uuid, Path)), responses((status = 200, body = KeyView), (status = 400)))]
pub async fn put_key(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<KeyInput>,
) -> ApiResult<Json<KeyView>> {
    if !can_edit_key(&ctx, id) {
        return Err(ApiError::Forbidden);
    }
    let pro = professionals::get(&mut ctx.tx, id.into())
        .await?
        .ok_or(ApiError::NotFound)?;
    let t = KeyType::parse(&i.key_type)
        .ok_or_else(|| ApiError::invalid("key_type", "Escolha o tipo da chave."))?;
    let key = dom::normalize(t, &i.key).map_err(|e| ApiError::invalid("key", e))?;
    let holder = i.holder_name.trim();
    if holder.chars().count() > 120 {
        return Err(ApiError::invalid(
            "holder_name",
            "Nome do titular muito longo.",
        ));
    }
    let before = repo::key(&mut ctx.tx, id).await?;
    if before
        .as_ref()
        .is_some_and(|b| b.key_type == t.as_str() && b.key == key && b.holder_name == holder)
    {
        return Ok(Json(view(before.as_ref().expect("checado acima"), true)));
    }
    let by = Some(ctx.user.id.into_uuid());
    repo::set_key(&mut ctx.tx, id, t.as_str(), &key, holder, by).await?;
    let masked = dom::mask(t, &key);
    ctx.audit(
        "professional.pix_key_changed",
        "professional",
        Some(id),
        before
            .as_ref()
            .map(|b| serde_json::json!({"key": view(b, false).masked, "type": b.key_type}))
            .as_ref(),
        Some(&serde_json::json!({"key": masked, "type": t.as_str(), "holder": holder})),
    )
    .await?;
    // Golpe comum: alguém troca a chave para receber no lugar. A profissional
    // é avisada pelo WhatsApp e, se a troca foi dela, o dono é avisado no app.
    if before.is_some()
        && let Some(phone) = pro.phone.as_deref().filter(|p| !p.is_empty())
    {
        agenda_repo::enqueue_message(
            &mut ctx.tx,
            "whatsapp",
            phone,
            None,
            "payout",
            &format!(
                "Sua chave Pix para receber as comissões foi alterada para {} ({masked}). Se não foi você, avise o salão agora.",
                t.label()
            ),
            Some(("professional", id)),
        )
        .await?;
    }
    if is_self(&ctx, id) {
        let me = ctx.user.id.into_uuid();
        for u in reviews::managers(&mut ctx.tx).await? {
            if u == me {
                continue;
            }
            notifications::push(
                &mut ctx.tx,
                u,
                "professional.pix_key_changed",
                &format!("{} trocou a chave Pix", pro.display_name),
                &format!(
                    "Nova chave: {} {masked}. Confira antes do próximo repasse.",
                    t.label()
                ),
                Some("/equipe"),
            )
            .await?;
        }
    }
    let k = repo::key(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(view(&k, true)))
}

#[utoipa::path(delete, path = "/api/team/professionals/{id}/pix-key", tag = "team",
    params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_key(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    if !can_edit_key(&ctx, id) {
        return Err(ApiError::Forbidden);
    }
    if repo::delete_key(&mut ctx.tx, id).await? {
        ctx.audit(
            "professional.pix_key_removed",
            "professional",
            Some(id),
            NONE,
            NONE,
        )
        .await?;
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Prévia e envio do lote ----

#[derive(Debug, Deserialize, IntoParams)]
pub struct PreviewQuery {
    /// Ids dos fechamentos separados por vírgula.
    pub ids: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PreviewItem {
    pub closing_id: Uuid,
    pub number: i32,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub amount_cents: i64,
    pub key: Option<KeyView>,
    /// Chave trocada há menos de 24 h: conferir com a profissional.
    pub key_recent: bool,
    /// Motivo de ficar fora do lote.
    pub blocked: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Preview {
    pub items: Vec<PreviewItem>,
    /// Soma do que vai sair (só os itens sem bloqueio).
    pub total_cents: i64,
    pub provider: String,
    pub simulated: bool,
}

fn parse_ids(s: &str) -> ApiResult<Vec<Uuid>> {
    let ids: Vec<Uuid> = s
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .map(|x| x.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| ApiError::invalid("ids", "Lista de fechamentos inválida."))?;
    if ids.is_empty() || ids.len() > 200 {
        return Err(ApiError::invalid("ids", "Escolha de 1 a 200 fechamentos."));
    }
    Ok(ids)
}

async fn preview_of(state: &AppState, tx: &mut TenantTx, ids: &[Uuid]) -> ApiResult<Preview> {
    let mut items = Vec::new();
    let live = repo::live_closings(tx, ids).await?;
    let mut rows = Vec::new();
    for id in ids {
        rows.push(
            closings_repo::closing(tx, *id)
                .await?
                .ok_or(ApiError::NotFound)?,
        );
    }
    let pros: Vec<Uuid> = rows.iter().map(|c| c.professional_id).collect();
    let keys = repo::keys(tx, &pros).await?;
    let now = OffsetDateTime::now_utc();
    let mut total = 0;
    for c in rows {
        let k = keys.iter().find(|k| k.professional_id == c.professional_id);
        let blocked = dom::check(&c.status, c.total_cents, k.is_some(), live.contains(&c.id))
            .err()
            .map(|b| b.message().to_owned());
        if blocked.is_none() {
            total += c.total_cents;
        }
        items.push(PreviewItem {
            closing_id: c.id,
            number: c.number,
            professional_id: c.professional_id,
            professional_name: c.professional_name.clone(),
            amount_cents: c.total_cents,
            key: k.map(|k| view(k, false)),
            key_recent: k
                .is_some_and(|k| dom::recently_changed((now - k.updated_at).whole_hours())),
            blocked,
        });
    }
    Ok(Preview {
        items,
        total_cents: total,
        provider: state.payout.name().to_owned(),
        simulated: state.payout.simulated(),
    })
}

#[utoipa::path(get, path = "/api/commissions/payouts/preview", tag = "commissions", params(PreviewQuery),
    responses((status = 200, body = Preview)))]
pub async fn preview(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Query(q): Query<PreviewQuery>,
) -> ApiResult<Json<Preview>> {
    ctx.require(Module::Commissions, Action::Special)?;
    let ids = parse_ids(&q.ids)?;
    Ok(Json(preview_of(&state, &mut ctx.tx, &ids).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendInput {
    pub ids: Vec<Uuid>,
    pub account_id: Uuid,
    /// Total que a pessoa viu na tela; se mudou, nada sai.
    pub expected_total_cents: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BatchResult {
    pub batch_id: Uuid,
    pub number: i32,
    pub items: Vec<Payout>,
}

#[utoipa::path(post, path = "/api/commissions/payouts", tag = "commissions", request_body = SendInput,
    responses((status = 200, body = BatchResult), (status = 409)))]
pub async fn send(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Json(i): Json<SendInput>,
) -> ApiResult<Json<BatchResult>> {
    ctx.require(Module::Commissions, Action::Special)?;
    if i.ids.is_empty() || i.ids.len() > 200 {
        return Err(ApiError::invalid("ids", "Escolha de 1 a 200 fechamentos."));
    }
    let account = finance::accounts(&mut ctx.tx)
        .await?
        .into_iter()
        .find(|a| a.id == i.account_id && a.active)
        .ok_or_else(|| ApiError::invalid("account_id", "Conta não encontrada."))?;
    if account.kind != "bank" {
        return Err(ApiError::invalid(
            "account_id",
            "O Pix sai de uma conta bancária. Escolha a conta do banco ligado ao Mayas.",
        ));
    }
    // Trava as linhas dos fechamentos para dois lotes simultâneos não passarem.
    sqlx::query("SELECT id FROM commission_closings WHERE id = ANY($1) FOR UPDATE")
        .bind(&i.ids)
        .execute(ctx.tx.conn())
        .await
        .map_err(DbError::from)?;
    let p = preview_of(&state, &mut ctx.tx, &i.ids).await?;
    if let Some(b) = p.items.iter().find(|x| x.blocked.is_some()) {
        return Err(ApiError::rule(format!(
            "Fechamento nº {} de {}: {}.",
            b.number,
            b.professional_name,
            b.blocked.as_deref().unwrap_or("")
        )));
    }
    if p.total_cents != i.expected_total_cents {
        return Err(ApiError::rule(format!(
            "Os valores mudaram desde a conferência: o total agora é {}. Confira de novo.",
            brl(p.total_cents)
        )));
    }
    let by = Some(ctx.user.id.into_uuid());
    let batch = Uuid::now_v7();
    let number = repo::insert_batch(
        &mut ctx.tx,
        batch,
        account.id,
        p.total_cents,
        i32::try_from(p.items.len()).unwrap_or(i32::MAX),
        state.payout.name(),
        by,
    )
    .await?;
    let keys = repo::keys(
        &mut ctx.tx,
        &p.items
            .iter()
            .map(|x| x.professional_id)
            .collect::<Vec<_>>(),
    )
    .await?;
    let mut ids = Vec::new();
    for it in &p.items {
        let k = keys
            .iter()
            .find(|k| k.professional_id == it.professional_id)
            .ok_or_else(|| ApiError::rule("Chave Pix removida durante a conferência."))?;
        let id = Uuid::now_v7();
        repo::insert(
            &mut ctx.tx,
            &NewPayout {
                id,
                batch_id: batch,
                closing_id: it.closing_id,
                professional_id: it.professional_id,
                key_type: &k.key_type,
                key: &k.key,
                amount_cents: it.amount_cents,
            },
        )
        .await
        .map_err(|e| match e {
            DbError::Conflict => ApiError::rule(format!(
                "O fechamento nº {} já tem um Pix em andamento.",
                it.number
            )),
            e => e.into(),
        })?;
        ids.push(id);
    }
    ctx.audit(
        "commissions.payout_batch",
        "payout_batch",
        Some(batch),
        NONE,
        Some(&serde_json::json!({
            "number": number, "account": account.name, "total_cents": p.total_cents,
            "items": p.items.iter().map(|x| serde_json::json!({
                "closing": x.number, "professional": x.professional_name, "amount_cents": x.amount_cents,
                "key": x.key.as_ref().map(|k| k.masked.clone())
            })).collect::<Vec<_>>()
        })),
    )
    .await?;
    let tenant = ctx.tenant();
    ctx.commit().await?;

    // Envio: fora da transação do lote, um Pix por vez.
    for id in &ids {
        if let Err(e) = process(&state, tenant, *id, by).await {
            tracing::warn!(error = ?e, payout = %id, "falha ao processar repasse");
        }
    }
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    let items = repo::list(&mut tx, Some(batch), None, false).await?;
    tx.commit().await?;
    Ok(Json(BatchResult {
        batch_id: batch,
        number,
        items,
    }))
}

/// Envia (ou consulta) um repasse pendente e aplica o resultado.
pub async fn process(
    state: &AppState,
    tenant: mayas_domain::TenantId,
    id: Uuid,
    by: Option<Uuid>,
) -> ApiResult<()> {
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    let Some(p) = repo::get(&mut tx, id).await? else {
        return Ok(());
    };
    tx.commit().await?;
    if p.status != "pending" {
        return Ok(());
    }
    let desc = format!("Comissões nº {}", p.closing_number);
    let res = match p.provider_id.as_deref() {
        Some(pid) => state.payout.status(pid).await,
        None => {
            let sid = p.id.to_string();
            state
                .payout
                .send(&PayoutRequest {
                    id: &sid,
                    key_type: &p.key_type,
                    key: &p.key,
                    amount_cents: p.amount_cents,
                    description: &desc,
                })
                .await
        }
    };
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    if repo::lock(&mut tx, id).await?.as_deref() != Some("pending") {
        return Ok(());
    }
    match res {
        Ok(PayoutStatus::Sent { end_to_end_id }) => sent(&mut tx, &p, &end_to_end_id, by).await?,
        Ok(PayoutStatus::Pending { provider_id }) => {
            repo::set_pending(&mut tx, id, &provider_id).await?;
        }
        Ok(PayoutStatus::Failed { reason }) => {
            repo::set_failed(&mut tx, id, &reason).await?;
            audit::log(&mut tx, by.map(Into::into), "commissions.payout_failed", "payout", Some(id), NONE,
                Some(&serde_json::json!({"closing": p.closing_number, "professional": p.professional_name, "reason": reason})))
            .await?;
            notify_team(
                &mut tx,
                &format!("Pix para {} não saiu", p.professional_name),
                &format!(
                    "{} · {reason}. O fechamento nº {} continua a pagar.",
                    brl(p.amount_cents),
                    p.closing_number
                ),
            )
            .await?;
        }
        Err(e) => repo::note_error(&mut tx, id, &format!("Banco sem resposta: {e}")).await?,
    }
    tx.commit().await?;
    Ok(())
}

async fn sent(tx: &mut TenantTx, p: &Payout, e2e: &str, by: Option<Uuid>) -> ApiResult<()> {
    let c = closings_repo::closing(tx, p.closing_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = super::commissions::today(tx).await?;
    let txn = if c.status == "closed" {
        super::commissions::settle(tx, &c, p.account_id, today, None, by, &format!("Pix {e2e}"))
            .await?
    } else {
        // Alguém registrou o pagamento por fora enquanto o Pix estava no banco.
        notify_team(
            tx,
            &format!("Confira o pagamento de {}", p.professional_name),
            &format!(
                "O Pix de {} saiu, mas o fechamento nº {} já estava {}. Pode ter sido pago duas vezes.",
                brl(p.amount_cents),
                c.number,
                if c.status == "paid" { "pago" } else { "cancelado" }
            ),
        )
        .await?;
        None
    };
    repo::set_sent(tx, p.id, e2e, txn).await?;
    audit::log(
        tx,
        by.map(Into::into),
        "commissions.paid_pix",
        "commission_closing",
        Some(c.id),
        NONE,
        Some(&serde_json::json!({
            "number": c.number, "professional": p.professional_name, "total_cents": p.amount_cents,
            "end_to_end_id": e2e, "batch": p.batch_number
        })),
    )
    .await?;
    if let Some(phone) = p.professional_phone.as_deref().filter(|x| !x.is_empty()) {
        let t = KeyType::parse(&p.key_type).unwrap_or(KeyType::Random);
        agenda_repo::enqueue_message(
            tx,
            "whatsapp",
            phone,
            None,
            "payout",
            &format!(
                "Seu repasse de {} (comissões nº {}) foi enviado por Pix para a chave {}. Código do Pix: {e2e}.",
                brl(p.amount_cents),
                c.number,
                dom::mask(t, &p.key)
            ),
            Some(("commission_closing", c.id)),
        )
        .await?;
    }
    Ok(())
}

async fn notify_team(tx: &mut TenantTx, title: &str, body: &str) -> Result<(), DbError> {
    for u in reviews::managers(tx).await? {
        notifications::push(
            tx,
            u,
            "commissions.payout",
            title,
            body,
            Some("/comissoes?visao=fechamentos"),
        )
        .await?;
    }
    Ok(())
}

// ---- Consultas ----

#[derive(Debug, Serialize, ToSchema)]
pub struct BatchList {
    pub items: Vec<Batch>,
    pub provider: String,
    pub simulated: bool,
}

#[utoipa::path(get, path = "/api/commissions/payouts", tag = "commissions",
    responses((status = 200, body = BatchList)))]
pub async fn batches(State(state): State<AppState>, mut ctx: Ctx) -> ApiResult<Json<BatchList>> {
    ctx.require(Module::Commissions, Action::Special)?;
    Ok(Json(BatchList {
        items: repo::batches(&mut ctx.tx, 50).await?,
        provider: state.payout.name().to_owned(),
        simulated: state.payout.simulated(),
    }))
}

#[utoipa::path(get, path = "/api/commissions/payouts/{id}", tag = "commissions",
    params(("id" = Uuid, Path)), responses((status = 200, body = [Payout])))]
pub async fn batch(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Payout>>> {
    ctx.require(Module::Commissions, Action::Special)?;
    Ok(Json(repo::list(&mut ctx.tx, Some(id), None, false).await?))
}

#[utoipa::path(get, path = "/api/commissions/closings/{id}/payouts", tag = "commissions",
    params(("id" = Uuid, Path)), responses((status = 200, body = [Payout])))]
pub async fn of_closing(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Payout>>> {
    let c = closings_repo::closing(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !ctx.can(Module::Commissions, Action::Special) && !is_self(&ctx, c.professional_id) {
        return Err(ApiError::Forbidden);
    }
    let mut out = repo::list(&mut ctx.tx, None, Some(id), false).await?;
    for p in &mut out {
        let t = KeyType::parse(&p.key_type).unwrap_or(KeyType::Random);
        p.key = dom::mask(t, &p.key);
        p.professional_phone = None;
    }
    Ok(Json(out))
}

#[utoipa::path(post, path = "/api/commissions/payouts/items/{id}/check", tag = "commissions",
    params(("id" = Uuid, Path)), responses((status = 200, body = Payout)))]
pub async fn check(
    State(state): State<AppState>,
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Payout>> {
    ctx.require(Module::Commissions, Action::Special)?;
    let tenant = ctx.tenant();
    let by = Some(ctx.user.id.into_uuid());
    repo::get(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    process(&state, tenant, id, by).await?;
    let mut tx = TenantTx::begin(&state.pool, tenant).await?;
    let p = repo::get(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(p))
}

/// Rotina: reenvia (mesmo id) ou consulta os repasses pendentes.
pub async fn run_all(state: &AppState) -> Result<u64, DbError> {
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT tenant_id FROM tenant_directory")
        .fetch_all(&state.pool)
        .await?;
    let mut n = 0;
    for t in tenants {
        let mut tx = TenantTx::begin(&state.pool, t.into()).await?;
        let pending = repo::list(&mut tx, None, None, true).await?;
        tx.commit().await?;
        for p in pending {
            match process(state, t.into(), p.id, None).await {
                Ok(()) => n += 1,
                Err(e) => tracing::warn!(error = ?e, "falha na rotina de repasses"),
            }
        }
    }
    Ok(n)
}
