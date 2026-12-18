//! Caixa por operador (FN-04, FN-05): abertura, suprimento, sangria e
//! fechamento com conferência por forma de pagamento.

use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

/// Linha gravada no fechamento. `key` é `cash` para dinheiro ou o id da forma.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CloseRow {
    pub key: String,
    pub label: String,
    pub expected_cents: i64,
    pub counted_cents: i64,
    pub diff_cents: i64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Session {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub operator_id: Uuid,
    pub operator_name: String,
    /// `open` ou `closed`.
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub opened_at: OffsetDateTime,
    pub opening_cents: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    pub closed_by_name: Option<String>,
    #[schema(value_type = Vec<CloseRow>)]
    pub lines: Json<Vec<CloseRow>>,
    pub diff_cents: i64,
    pub notes: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    pub checked_by_name: Option<String>,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SessionFilter {
    pub status: Option<String>,
    pub operator_id: Option<Uuid>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub from: Option<Date>,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[param(value_type = Option<String>)]
    pub to: Option<Date>,
    /// Só caixas com diferença (relatório de quebras).
    #[serde(default)]
    pub with_diff: bool,
    /// Só desta unidade (ausente = a escolhida no topo ou todas).
    pub unit_id: Option<Uuid>,
}

pub async fn list(
    tx: &mut TenantTx,
    tz: &str,
    f: &SessionFilter,
    id: Option<Uuid>,
) -> DbResult<Vec<Session>> {
    Ok(sqlx::query_as!(
        Session,
        r#"SELECT s.id, s.unit_id, s.account_id, a.name AS account_name, s.operator_id, u.full_name AS operator_name,
                  s.status, s.opened_at, s.opening_cents, s.closed_at, cb.full_name AS "closed_by_name?",
                  s.lines AS "lines: Json<Vec<CloseRow>>", s.diff_cents, s.notes, s.checked_at,
                  kb.full_name AS "checked_by_name?", s.version
           FROM cash_sessions s
           JOIN finance_accounts a ON a.id = s.account_id
           JOIN users u ON u.id = s.operator_id
           LEFT JOIN users cb ON cb.id = s.closed_by
           LEFT JOIN users kb ON kb.id = s.checked_by
           WHERE ($1::uuid IS NULL OR s.id = $1)
             AND ($2::text IS NULL OR s.status = $2)
             AND ($3::uuid IS NULL OR s.operator_id = $3)
             AND ($4::date IS NULL OR (s.opened_at AT TIME ZONE $6)::date >= $4)
             AND ($5::date IS NULL OR (s.opened_at AT TIME ZONE $6)::date <= $5)
             AND (NOT $7 OR s.diff_cents <> 0)
             AND ($8::uuid IS NULL OR s.unit_id = $8)
           ORDER BY s.opened_at DESC LIMIT 500"#,
        id,
        f.status,
        f.operator_id,
        f.from,
        f.to,
        tz,
        f.with_diff,
        f.unit_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, tz: &str, id: Uuid) -> DbResult<Option<Session>> {
    Ok(list(tx, tz, &SessionFilter::default(), Some(id))
        .await?
        .pop())
}

/// Caixa aberto do operador.
pub async fn open_of(tx: &mut TenantTx, operator: Uuid) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM cash_sessions WHERE operator_id = $1 AND status = 'open'",
        operator
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Outro caixa aberto na unidade (regra de caixa único).
pub async fn others_open(tx: &mut TenantTx, unit: Uuid, operator: Uuid) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM cash_sessions WHERE unit_id = $1 AND operator_id <> $2 AND status = 'open') AS "e!""#,
        unit,
        operator
    )
    .fetch_one(tx.conn())
    .await?)
}

pub async fn open(
    tx: &mut TenantTx,
    id: Uuid,
    unit: Uuid,
    account: Uuid,
    operator: Uuid,
    opening: i64,
) -> DbResult<()> {
    let t = tx.tenant().into_uuid();
    sqlx::query!(
        "INSERT INTO cash_sessions (tenant_id, id, unit_id, account_id, operator_id, opening_cents) VALUES ($1, $2, $3, $4, $5, $6)",
        t,
        id,
        unit,
        account,
        operator,
        opening
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Movimento agregado do caixa por forma: entradas e saídas brutas.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Flow {
    /// `cash` (dinheiro, suprimentos e sangrias) ou o id da forma de pagamento.
    pub key: String,
    pub label: String,
    pub in_cents: i64,
    pub out_cents: i64,
    pub supplies_cents: i64,
    pub bleeds_cents: i64,
    pub count: i64,
}

pub async fn flows(tx: &mut TenantTx, session: Uuid) -> DbResult<Vec<Flow>> {
    Ok(sqlx::query_as!(
        Flow,
        r#"SELECT CASE WHEN m.id IS NULL OR m.kind = 'cash' THEN 'cash' ELSE m.id::text END AS "key!",
                  CASE WHEN m.id IS NULL OR m.kind = 'cash' THEN 'Dinheiro' ELSE min(m.name) END AS "label!",
                  coalesce(sum(t.gross_cents) FILTER (WHERE t.direction = 'in' AND t.kind NOT IN ('supply', 'transfer', 'adjust')), 0)::bigint AS "in_cents!",
                  coalesce(sum(t.gross_cents) FILTER (WHERE t.direction = 'out' AND t.kind NOT IN ('bleed', 'transfer', 'adjust')), 0)::bigint AS "out_cents!",
                  coalesce(sum(t.gross_cents) FILTER (WHERE t.kind = 'supply'), 0)::bigint AS "supplies_cents!",
                  coalesce(sum(t.gross_cents) FILTER (WHERE t.kind = 'bleed'), 0)::bigint AS "bleeds_cents!",
                  count(*) AS "count!"
           FROM transactions t LEFT JOIN payment_methods m ON m.id = t.method_id
           WHERE t.cash_session_id = $1 AND t.status <> 'cancelled'
           GROUP BY m.id, m.kind"#,
        session
    )
    .fetch_all(tx.conn())
    .await?
    // Dinheiro pode vir de várias formas `cash` e dos movimentos sem forma: junta.
    .into_iter()
    .fold(Vec::<Flow>::new(), |mut acc, f| {
        if let Some(x) = acc.iter_mut().find(|x| x.key == f.key) {
            x.in_cents += f.in_cents;
            x.out_cents += f.out_cents;
            x.supplies_cents += f.supplies_cents;
            x.bleeds_cents += f.bleeds_cents;
            x.count += f.count;
        } else {
            acc.push(f);
        }
        acc
    })
    .into_iter()
    .fold(Vec::new(), |mut acc: Vec<Flow>, f| {
        // Dinheiro primeiro.
        if f.key == "cash" {
            acc.insert(0, f);
        } else {
            acc.push(f);
        }
        acc
    }))
}

pub async fn close(
    tx: &mut TenantTx,
    id: Uuid,
    by: Uuid,
    lines: &[CloseRow],
    diff: i64,
    notes: &str,
) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE cash_sessions SET status = 'closed', closed_at = now(), closed_by = $2, lines = $3, diff_cents = $4, notes = $5
           WHERE id = $1 AND status = 'open'"#,
        id,
        by,
        Json(lines) as _,
        diff,
        notes
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

pub async fn check(tx: &mut TenantTx, id: Uuid, by: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE cash_sessions SET checked_at = now(), checked_by = $2 WHERE id = $1 AND status = 'closed' AND checked_at IS NULL",
        id,
        by
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    // Lançamentos do caixa ficam conferidos junto.
    sqlx::query!(
        "UPDATE transactions SET checked_at = now(), checked_by = $2 WHERE cash_session_id = $1",
        id,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Reabre um caixa fechado (permissão especial): volta a aceitar movimentos.
pub async fn reopen(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE cash_sessions SET status = 'open', closed_at = NULL, closed_by = NULL, lines = '[]', diff_cents = 0,
               checked_at = NULL, checked_by = NULL
           WHERE id = $1 AND status = 'closed'"#,
        id
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    sqlx::query!(
        "UPDATE transactions SET checked_at = NULL, checked_by = NULL WHERE cash_session_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    // A quebra lançada no fechamento sai junto; o novo fechamento lança de novo.
    sqlx::query!(
        "UPDATE transactions SET status = 'cancelled', settled_on = NULL WHERE cash_session_id = $1 AND kind = 'adjust'",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
