//! Comissões (CO-02 a CO-06): regras, extrato, lançamentos avulsos,
//! fechamento com vales, pagamento e recibo assinado.

use mayas_domain::commission::{Overrides, Rules};
use serde::Serialize;
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---- Regras ----

pub async fn rules(tx: &mut TenantTx) -> DbResult<Rules> {
    let v = sqlx::query_scalar!(r#"SELECT commission_settings AS "s: Json<Rules>" FROM tenants"#)
        .fetch_one(tx.conn())
        .await?;
    Ok(v.0)
}

pub async fn set_rules(tx: &mut TenantTx, r: &Rules) -> DbResult<()> {
    sqlx::query!("UPDATE tenants SET commission_settings = $1", Json(r) as _)
        .execute(tx.conn())
        .await?;
    Ok(())
}

pub async fn overrides(tx: &mut TenantTx, pro: Uuid) -> DbResult<Option<Overrides>> {
    let v = sqlx::query_scalar!(
        r#"SELECT commission_settings AS "s: Json<Overrides>" FROM professionals WHERE id = $1"#,
        pro
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(v.map(|j| j.0))
}

pub async fn set_overrides(tx: &mut TenantTx, pro: Uuid, o: &Overrides) -> DbResult<()> {
    sqlx::query!(
        "UPDATE professionals SET commission_settings = $2 WHERE id = $1",
        pro,
        Json(o) as _
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Regras efetivas de uma profissional.
pub async fn effective(tx: &mut TenantTx, pro: Uuid) -> DbResult<Rules> {
    let base = rules(tx).await?;
    Ok(overrides(tx, pro).await?.map_or(base, |o| base.with(&o)))
}

// ---- Extrato ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Line {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub order_id: Option<Uuid>,
    pub order_number: Option<i64>,
    pub client_name: Option<String>,
    pub order_item_id: Option<Uuid>,
    /// `service`, `product`, `assistant`, `tip`, `bonus` ou `deduction`.
    pub kind: String,
    pub base_cents: i64,
    pub rate_bp: i32,
    pub amount_cents: i64,
    /// `pending`, `closed`, `paid` ou `reversed`.
    pub status: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub competence_on: Date,
    pub notes: String,
    pub closing_id: Option<Uuid>,
    #[schema(value_type = Object)]
    pub detail: Json<serde_json::Value>,
}

#[derive(Debug, Clone, Default)]
pub struct LineFilter {
    pub professional_id: Option<Uuid>,
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub status: Option<String>,
    pub closing_id: Option<Uuid>,
}

pub async fn lines(tx: &mut TenantTx, f: &LineFilter) -> DbResult<Vec<Line>> {
    Ok(sqlx::query_as!(
        Line,
        r#"SELECT e.id, e.professional_id, p.display_name AS professional_name, e.order_id,
                  o.number AS "order_number?", c.full_name AS "client_name?", e.order_item_id, e.kind,
                  e.base_cents, e.rate_bp, e.amount_cents, e.status, e.competence_on, e.notes, e.closing_id,
                  e.detail AS "detail: Json<serde_json::Value>"
           FROM commission_entries e
           JOIN professionals p ON p.id = e.professional_id
           LEFT JOIN orders o ON o.id = e.order_id
           LEFT JOIN clients c ON c.id = o.client_id
           WHERE ($1::uuid IS NULL OR e.professional_id = $1)
             AND ($2::date IS NULL OR e.competence_on >= $2)
             AND ($3::date IS NULL OR e.competence_on <= $3)
             AND (CASE WHEN $4::text IS NULL THEN e.status <> 'reversed' ELSE e.status = $4 END)
             AND ($5::uuid IS NULL OR e.closing_id = $5)
           ORDER BY e.competence_on, o.number NULLS LAST, e.created_at"#,
        f.professional_id,
        f.from,
        f.to,
        f.status,
        f.closing_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn line(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Line>> {
    let mut v = sqlx::query_scalar!(
        "SELECT professional_id FROM commission_entries WHERE id = $1",
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    let Some(pro) = v.take() else {
        return Ok(None);
    };
    let all = lines(
        tx,
        &LineFilter {
            professional_id: Some(pro),
            status: None,
            ..LineFilter::default()
        },
    )
    .await?;
    if let Some(l) = all.into_iter().find(|l| l.id == id) {
        return Ok(Some(l));
    }
    // Estornado: a lista padrão esconde.
    let rev = lines(
        tx,
        &LineFilter {
            professional_id: Some(pro),
            status: Some("reversed".into()),
            ..LineFilter::default()
        },
    )
    .await?;
    Ok(rev.into_iter().find(|l| l.id == id))
}

/// Bonificação ou desconto avulso.
#[allow(clippy::too_many_arguments)]
pub async fn add_manual(
    tx: &mut TenantTx,
    id: Uuid,
    pro: Uuid,
    kind: &str,
    amount_cents: i64,
    competence_on: Date,
    notes: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO commission_entries (tenant_id, id, professional_id, kind, base_cents, rate_bp, amount_cents,
               competence_on, notes, created_by, detail)
           VALUES ($1, $2, $3, $4, $5, 10000, $5, $6, $7, $8, '{}')"#,
        tenant,
        id,
        pro,
        kind,
        amount_cents,
        competence_on,
        notes,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Estorna um avulso ainda pendente. Devolve se mudou.
pub async fn reverse_manual(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    let r = sqlx::query!(
        "UPDATE commission_entries SET status = 'reversed'
         WHERE id = $1 AND status = 'pending' AND kind IN ('bonus', 'deduction')",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(r.rows_affected() > 0)
}

// ---- Vales ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AdvanceRow {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub description: String,
    pub amount_cents: i64,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub competence_on: Date,
    pub closing_id: Option<Uuid>,
}

/// Vales não descontados até `upto`, do mais antigo ao mais novo.
pub async fn open_advances(
    tx: &mut TenantTx,
    pro: Option<Uuid>,
    upto: Date,
) -> DbResult<Vec<AdvanceRow>> {
    Ok(sqlx::query_as!(
        AdvanceRow,
        r#"SELECT id, professional_id AS "professional_id!", description, gross_cents AS amount_cents, competence_on,
                  commission_closing_id AS closing_id
           FROM transactions
           WHERE kind = 'advance' AND direction = 'out' AND status <> 'cancelled' AND professional_id IS NOT NULL
             AND commission_closing_id IS NULL AND competence_on <= $2
             AND ($1::uuid IS NULL OR professional_id = $1)
           ORDER BY competence_on, created_at"#,
        pro,
        upto
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn closing_advances(tx: &mut TenantTx, closing: Uuid) -> DbResult<Vec<AdvanceRow>> {
    Ok(sqlx::query_as!(
        AdvanceRow,
        r#"SELECT id, professional_id AS "professional_id!", description, gross_cents AS amount_cents, competence_on,
                  commission_closing_id AS closing_id
           FROM transactions WHERE commission_closing_id = $1 AND kind = 'advance' ORDER BY competence_on, created_at"#,
        closing
    )
    .fetch_all(tx.conn())
    .await?)
}

/// Fechamento que descontou este vale ou que pagou com este lançamento.
pub async fn transaction_closing(tx: &mut TenantTx, txn: Uuid) -> DbResult<Option<i32>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT c.number FROM transactions t JOIN commission_closings c ON c.id = t.commission_closing_id
           WHERE t.id = $1 AND c.status <> 'cancelled'"#,
        txn
    )
    .fetch_optional(tx.conn())
    .await?)
}

// ---- Resumo por profissional ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PendingRow {
    pub professional_id: Uuid,
    pub professional_name: String,
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub lines: i64,
}

/// Pendentes no período, por profissional.
pub async fn pending(
    tx: &mut TenantTx,
    from: Date,
    to: Date,
    pro: Option<Uuid>,
) -> DbResult<Vec<PendingRow>> {
    Ok(sqlx::query_as!(
        PendingRow,
        r#"SELECT p.id AS professional_id, p.display_name AS professional_name,
                  COALESCE(sum(e.amount_cents) FILTER (WHERE e.kind NOT IN ('bonus', 'deduction')), 0)::bigint AS "commissions_cents!",
                  COALESCE(sum(e.amount_cents) FILTER (WHERE e.kind = 'bonus'), 0)::bigint AS "bonus_cents!",
                  COALESCE(sum(e.amount_cents) FILTER (WHERE e.kind = 'deduction'), 0)::bigint AS "deduction_cents!",
                  count(e.id) AS "lines!"
           FROM professionals p
           LEFT JOIN commission_entries e ON e.professional_id = p.id AND e.status = 'pending'
                AND e.competence_on BETWEEN $1 AND $2
           WHERE p.deleted_at IS NULL AND ($3::uuid IS NULL OR p.id = $3)
             AND (p.receives_commission OR e.id IS NOT NULL)
           GROUP BY p.id, p.display_name, p.sort_order
           ORDER BY p.sort_order, p.display_name"#,
        from,
        to,
        pro
    )
    .fetch_all(tx.conn())
    .await?)
}

// ---- Fechamentos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Closing {
    pub id: Uuid,
    pub number: i32,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_phone: Option<String>,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub period_from: Date,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String)]
    pub period_to: Date,
    /// `closed`, `paid` ou `cancelled`.
    pub status: String,
    pub commissions_cents: i64,
    pub bonus_cents: i64,
    pub deduction_cents: i64,
    pub advances_cents: i64,
    pub total_cents: i64,
    #[schema(value_type = Object)]
    pub rules: Json<serde_json::Value>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>)]
    pub paid_on: Option<Date>,
    pub account_id: Option<Uuid>,
    pub account_name: Option<String>,
    pub transaction_id: Option<Uuid>,
    pub cancel_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub signed_at: Option<OffsetDateTime>,
    pub signed_name: Option<String>,
    pub signed_ip: Option<String>,
    pub signature_svg: Option<String>,
    pub content_hash: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    #[schema(value_type = i64)]
    pub version: i64,
}

#[derive(Debug, Clone, Default)]
pub struct ClosingFilter {
    pub professional_id: Option<Uuid>,
    pub status: Option<String>,
    pub from: Option<Date>,
    pub to: Option<Date>,
}

pub async fn closings(tx: &mut TenantTx, f: &ClosingFilter) -> DbResult<Vec<Closing>> {
    Ok(sqlx::query_as!(
        Closing,
        r#"SELECT c.id, c.number, c.professional_id, p.display_name AS professional_name, p.phone AS professional_phone,
                  c.period_from, c.period_to, c.status, c.commissions_cents, c.bonus_cents, c.deduction_cents,
                  c.advances_cents, c.total_cents, c.rules AS "rules: Json<serde_json::Value>", c.paid_on, c.account_id,
                  a.name AS "account_name?", c.transaction_id, c.cancel_reason, c.signed_at, c.signed_name, c.signed_ip,
                  c.signature_svg, c.content_hash, c.created_at, c.version
           FROM commission_closings c
           JOIN professionals p ON p.id = c.professional_id
           LEFT JOIN finance_accounts a ON a.id = c.account_id
           WHERE ($1::uuid IS NULL OR c.professional_id = $1)
             AND (CASE WHEN $2::text IS NULL THEN c.status <> 'cancelled' ELSE c.status = $2 END)
             AND ($3::date IS NULL OR c.period_to >= $3)
             AND ($4::date IS NULL OR c.period_from <= $4)
           ORDER BY c.number DESC"#,
        f.professional_id,
        f.status,
        f.from,
        f.to
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn closing(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Closing>> {
    Ok(sqlx::query_as!(
        Closing,
        r#"SELECT c.id, c.number, c.professional_id, p.display_name AS professional_name, p.phone AS professional_phone,
                  c.period_from, c.period_to, c.status, c.commissions_cents, c.bonus_cents, c.deduction_cents,
                  c.advances_cents, c.total_cents, c.rules AS "rules: Json<serde_json::Value>", c.paid_on, c.account_id,
                  a.name AS "account_name?", c.transaction_id, c.cancel_reason, c.signed_at, c.signed_name, c.signed_ip,
                  c.signature_svg, c.content_hash, c.created_at, c.version
           FROM commission_closings c
           JOIN professionals p ON p.id = c.professional_id
           LEFT JOIN finance_accounts a ON a.id = c.account_id
           WHERE c.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Cria o fechamento vazio.
pub async fn insert_closing(
    tx: &mut TenantTx,
    id: Uuid,
    pro: Uuid,
    from: Date,
    to: Date,
    rules: &Rules,
    by: Option<Uuid>,
) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    let r = sqlx::query!(
        r#"INSERT INTO commission_closings (tenant_id, id, number, professional_id, period_from, period_to,
               commissions_cents, total_cents, rules, created_by)
           VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM commission_closings), $3, $4, $5, 0, 0, $6, $7)"#,
        tenant,
        id,
        pro,
        from,
        to,
        Json(rules) as _,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(r.rows_affected() > 0)
}

/// Prende os pendentes do período no fechamento. Só pega o que ainda está
/// pendente, então o mesmo lançamento nunca entra em dois fechamentos.
/// Devolve (comissões, bonificações, descontos).
pub async fn take_lines(
    tx: &mut TenantTx,
    closing: Uuid,
    pro: Uuid,
    from: Date,
    to: Date,
) -> DbResult<(i64, i64, i64)> {
    let rows = sqlx::query!(
        "UPDATE commission_entries SET status = 'closed', closing_id = $1
         WHERE professional_id = $2 AND status = 'pending' AND competence_on BETWEEN $3 AND $4
         RETURNING kind, amount_cents",
        closing,
        pro,
        from,
        to
    )
    .fetch_all(tx.conn())
    .await?;
    let mut t = (0, 0, 0);
    for r in rows {
        match r.kind.as_str() {
            "bonus" => t.1 += r.amount_cents,
            "deduction" => t.2 += r.amount_cents,
            _ => t.0 += r.amount_cents,
        }
    }
    Ok(t)
}

pub async fn take_advances(tx: &mut TenantTx, closing: Uuid, ids: &[Uuid]) -> DbResult<()> {
    sqlx::query!(
        "UPDATE transactions SET commission_closing_id = $1
         WHERE id = ANY($2) AND kind = 'advance' AND commission_closing_id IS NULL",
        closing,
        ids
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_totals(
    tx: &mut TenantTx,
    id: Uuid,
    t: &mayas_domain::commission::Closing<Uuid>,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE commission_closings SET commissions_cents = $2, bonus_cents = $3, deduction_cents = $4,
                advances_cents = $5, total_cents = $6 WHERE id = $1",
        id,
        t.commissions_cents,
        t.bonus_cents,
        t.deduction_cents,
        t.advances_cents,
        t.total_cents
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Marca como pago só se ainda estiver fechado (trava de duplicidade).
pub async fn mark_paid(
    tx: &mut TenantTx,
    id: Uuid,
    paid_on: Date,
    account: Option<Uuid>,
    txn: Option<Uuid>,
    by: Option<Uuid>,
) -> DbResult<bool> {
    let r = sqlx::query!(
        "UPDATE commission_closings SET status = 'paid', paid_on = $2, account_id = $3, transaction_id = $4, paid_by = $5
         WHERE id = $1 AND status = 'closed'",
        id,
        paid_on,
        account,
        txn,
        by
    )
    .execute(tx.conn())
    .await?;
    if r.rows_affected() > 0 {
        sqlx::query!(
            "UPDATE commission_entries SET status = 'paid' WHERE closing_id = $1 AND status = 'closed'",
            id
        )
        .execute(tx.conn())
        .await?;
        if let Some(t) = txn {
            sqlx::query!(
                "UPDATE transactions SET commission_closing_id = $1 WHERE id = $2",
                id,
                t
            )
            .execute(tx.conn())
            .await?;
        }
    }
    Ok(r.rows_affected() > 0)
}

/// Desfaz o pagamento: volta para fechado. Devolve a transação a cancelar.
pub async fn unpay(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Option<Uuid>>> {
    let r = sqlx::query_scalar!(
        "UPDATE commission_closings c SET status = 'closed', paid_on = NULL, paid_by = NULL, transaction_id = NULL
         FROM (SELECT id, transaction_id FROM commission_closings WHERE id = $1 FOR UPDATE) old
         WHERE c.id = old.id AND c.status = 'paid'
         RETURNING old.transaction_id",
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    if r.is_some() {
        sqlx::query!(
            "UPDATE commission_entries SET status = 'closed' WHERE closing_id = $1 AND status = 'paid'",
            id
        )
        .execute(tx.conn())
        .await?;
    }
    Ok(r)
}

/// Cancela um fechamento ainda não pago: lançamentos voltam a pendentes e os
/// vales ficam livres para o próximo.
pub async fn cancel(tx: &mut TenantTx, id: Uuid, reason: &str) -> DbResult<bool> {
    let r = sqlx::query!(
        "UPDATE commission_closings SET status = 'cancelled', cancel_reason = $2 WHERE id = $1 AND status = 'closed'",
        id,
        reason
    )
    .execute(tx.conn())
    .await?;
    if r.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query!(
        "UPDATE commission_entries SET status = 'pending', closing_id = NULL WHERE closing_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE transactions SET commission_closing_id = NULL WHERE commission_closing_id = $1 AND kind = 'advance'",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(true)
}

pub struct Signature<'a> {
    pub name: &'a str,
    pub ip: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub svg: &'a str,
    pub hash: &'a str,
}

/// Grava a assinatura uma vez só.
pub async fn sign(tx: &mut TenantTx, id: Uuid, s: &Signature<'_>) -> DbResult<bool> {
    let r = sqlx::query!(
        "UPDATE commission_closings SET signed_at = now(), signed_name = $2, signed_ip = $3, signed_agent = $4,
                signature_svg = $5, content_hash = $6
         WHERE id = $1 AND signed_at IS NULL AND status <> 'cancelled'",
        id,
        s.name,
        s.ip,
        s.agent,
        s.svg,
        s.hash
    )
    .execute(tx.conn())
    .await?;
    Ok(r.rows_affected() > 0)
}
