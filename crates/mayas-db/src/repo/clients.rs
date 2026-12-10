//! Clientes (CL-01 a CL-07).

use mayas_domain::clients::{self as dom, LedgerEntry};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Client {
    pub id: Uuid,
    pub full_name: String,
    pub nickname: Option<String>,
    pub phone: Option<String>,
    pub phone2: Option<String>,
    pub email: Option<String>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub birthday: Option<Date>,
    pub gender: Option<String>,
    pub document: Option<String>,
    pub rg: Option<String>,
    #[schema(value_type = Object)]
    pub address: Json<serde_json::Value>,
    pub instagram: Option<String>,
    pub facebook: Option<String>,
    pub profession: Option<String>,
    pub referred_by_id: Option<Uuid>,
    pub guardian_id: Option<Uuid>,
    pub tags: Vec<String>,
    pub default_discount_bp: i32,
    pub notes: String,
    pub origin: String,
    pub blocked: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub anonymized_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub version: i64,
}

/// Campos do cadastro (CL-01). Já validados e normalizados pela API.
#[derive(Debug, Clone, Default, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ClientFields {
    pub full_name: String,
    pub nickname: Option<String>,
    pub phone: Option<String>,
    pub phone2: Option<String>,
    pub email: Option<String>,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub birthday: Option<Date>,
    pub gender: Option<String>,
    pub document: Option<String>,
    pub rg: Option<String>,
    #[schema(value_type = Object)]
    pub address: serde_json::Value,
    pub instagram: Option<String>,
    pub facebook: Option<String>,
    pub profession: Option<String>,
    pub referred_by_id: Option<Uuid>,
    pub guardian_id: Option<Uuid>,
    pub tags: Vec<String>,
    pub default_discount_bp: i32,
    pub notes: String,
    pub origin: Option<String>,
    pub blocked: bool,
}

impl ClientFields {
    fn search_text(&self) -> String {
        let phones: Vec<&str> = [self.phone.as_deref(), self.phone2.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        dom::search_text(
            &self.full_name,
            self.nickname.as_deref(),
            self.email.as_deref(),
            self.document.as_deref(),
            &phones,
        )
    }
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ClientFilter {
    /// Nome, apelido, e-mail, CPF ou final do telefone.
    pub q: Option<String>,
    pub tag: Option<String>,
    /// Aniversariantes do mês (1 a 12).
    pub birthday_month: Option<i32>,
    /// Sem atendimento faturado há pelo menos N dias.
    pub inactive_days: Option<i32>,
    /// Só clientes com débito em aberto.
    pub with_debt: Option<bool>,
    pub guardian_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// `name` (padrão) ou `recent`.
    pub sort: Option<String>,
    /// Segmento RFM (`champions`, `loyal`, `promising`, `attention`, `at_risk`, `hibernating`).
    pub segment: Option<String>,
}

pub async fn list(
    tx: &mut TenantTx,
    f: &ClientFilter,
    own_user: Option<Uuid>,
    own_professional: Option<Uuid>,
) -> DbResult<Vec<Client>> {
    let q = f.q.as_deref().map(dom::normalize).filter(|s| !s.is_empty());
    let digits =
        f.q.as_deref()
            .map(mayas_domain::br::only_digits)
            .filter(|d| d.len() >= 3);
    let like = q.as_ref().map(|s| format!("%{s}%"));
    let digits_like = digits.as_ref().map(|s| format!("%{s}%"));
    Ok(sqlx::query_as!(
        Client,
        r#"SELECT c.id, c.full_name, c.nickname, c.phone, c.phone2, c.email, c.birthday, c.gender,
                  c.document, c.rg, c.address AS "address: Json<serde_json::Value>", c.instagram,
                  c.facebook, c.profession, c.referred_by_id, c.guardian_id, c.tags,
                  c.default_discount_bp, c.notes, c.origin, c.blocked, c.anonymized_at,
                  c.created_at, c.version
           FROM clients c
           WHERE c.deleted_at IS NULL
             AND ($1::text IS NULL OR c.search_text LIKE $1 OR ($2::text IS NOT NULL AND c.search_text LIKE $2))
             AND ($3::text IS NULL OR $3 = ANY(c.tags))
             AND ($4::int IS NULL OR extract(month FROM c.birthday) = $4)
             AND ($5::int IS NULL OR NOT EXISTS (
                    SELECT 1 FROM client_visits v WHERE v.client_id = c.id
                      AND v.visited_at > now() - make_interval(days => $5)))
             AND ($6::bool IS NOT TRUE OR EXISTS (
                    SELECT 1 FROM client_ledger l WHERE l.client_id = c.id AND l.wallet = 'debt'
                    GROUP BY l.client_id HAVING sum(l.amount_cents) > 0))
             AND ($7::uuid IS NULL OR c.guardian_id = $7)
             AND ($8::uuid IS NULL OR c.created_by = $8 OR EXISTS (
                    SELECT 1 FROM client_visits v WHERE v.client_id = c.id AND v.professional_id = $9))
             AND ($13::text IS NULL OR EXISTS (
                    SELECT 1 FROM client_rfm s WHERE s.client_id = c.id AND s.segment = $13))
           ORDER BY CASE WHEN $10 = 'recent' THEN c.id END DESC, lower(c.full_name), c.id
           LIMIT $11 OFFSET $12"#,
        like,
        digits_like,
        f.tag,
        f.birthday_month,
        f.inactive_days,
        f.with_debt,
        f.guardian_id,
        own_user,
        own_professional,
        f.sort.as_deref().unwrap_or("name"),
        f.limit.unwrap_or(50).clamp(1, 500),
        f.offset.unwrap_or(0).max(0),
        f.segment,
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Client>> {
    Ok(sqlx::query_as!(
        Client,
        r#"SELECT id, full_name, nickname, phone, phone2, email, birthday, gender, document, rg,
                  address AS "address: Json<serde_json::Value>", instagram, facebook, profession,
                  referred_by_id, guardian_id, tags, default_discount_bp, notes, origin, blocked,
                  anonymized_at, created_at, version
           FROM clients WHERE id = $1 AND deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn create(
    tx: &mut TenantTx,
    id: Uuid,
    f: &ClientFields,
    created_by: Option<Uuid>,
) -> DbResult<Client> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO clients (tenant_id, id, full_name, origin, created_by, search_text)
           VALUES ($1, $2, $3, $4, $5, '')"#,
        tenant,
        id,
        f.full_name.trim(),
        f.origin.as_deref().unwrap_or("reception"),
        created_by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    update(tx, id, f, 1).await
}

pub async fn update(
    tx: &mut TenantTx,
    id: Uuid,
    f: &ClientFields,
    expected: i64,
) -> DbResult<Client> {
    let n = sqlx::query!(
        r#"UPDATE clients SET full_name = $3, nickname = $4, phone = $5, phone2 = $6, email = $7,
                  birthday = $8, gender = $9, document = $10, rg = $11, address = $12, instagram = $13,
                  facebook = $14, profession = $15, referred_by_id = $16, guardian_id = $17, tags = $18,
                  default_discount_bp = $19, notes = $20, blocked = $21, search_text = $22
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id,
        expected,
        f.full_name.trim(),
        f.nickname,
        f.phone,
        f.phone2,
        f.email,
        f.birthday,
        f.gender,
        f.document,
        f.rg,
        Json(&f.address) as Json<&serde_json::Value>,
        f.instagram,
        f.facebook,
        f.profession,
        f.referred_by_id,
        f.guardian_id,
        &f.tags,
        f.default_discount_bp,
        f.notes,
        f.blocked,
        f.search_text(),
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    get(tx, id).await?.ok_or(DbError::NotFound)
}

pub async fn soft_delete(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE clients SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Etiquetas em uso, com contagem.
pub async fn tags(tx: &mut TenantTx) -> DbResult<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT t AS "tag!", count(*) AS "n!" FROM clients, unnest(tags) t
           WHERE deleted_at IS NULL GROUP BY t ORDER BY 2 DESC, 1"#
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(|r| (r.tag, r.n)).collect())
}

/// Aplica/remove uma etiqueta em vários clientes (ação em massa).
pub async fn bulk_tag(tx: &mut TenantTx, ids: &[Uuid], tag: &str, add: bool) -> DbResult<u64> {
    let n = if add {
        sqlx::query!(
            r#"UPDATE clients SET tags = array_append(tags, $2)
               WHERE id = ANY($1) AND deleted_at IS NULL AND NOT ($2 = ANY(tags))"#,
            ids,
            tag
        )
        .execute(tx.conn())
        .await?
    } else {
        sqlx::query!(
            "UPDATE clients SET tags = array_remove(tags, $2) WHERE id = ANY($1) AND deleted_at IS NULL",
            ids,
            tag
        )
        .execute(tx.conn())
        .await?
    };
    Ok(n.rows_affected())
}

// ---- Duplicados e mesclagem (CL-06) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DuplicatePair {
    pub a: Client,
    pub b: Client,
    pub reasons: Vec<String>,
}

/// Pares de cadastros que parecem a mesma pessoa. A busca no banco é
/// ampla (telefone, CPF, e-mail ou nome muito parecido); a decisão final é
/// da regra do domínio.
pub async fn duplicates(tx: &mut TenantTx, limit: i64) -> DbResult<Vec<DuplicatePair>> {
    let pairs = sqlx::query!(
        r#"SELECT a.id AS a_id, b.id AS b_id FROM clients a
           JOIN clients b ON b.id > a.id AND b.deleted_at IS NULL AND b.anonymized_at IS NULL
           WHERE a.deleted_at IS NULL AND a.anonymized_at IS NULL
             AND ((a.phone IS NOT NULL AND a.phone = b.phone)
               OR (a.document IS NOT NULL AND a.document = b.document)
               OR (a.email IS NOT NULL AND lower(a.email) = lower(b.email))
               OR similarity(split_part(a.search_text, ' ', 1) || split_part(a.search_text, ' ', 2),
                             split_part(b.search_text, ' ', 1) || split_part(b.search_text, ' ', 2)) > 0.8)
           LIMIT $1"#,
        limit * 4
    )
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::new();
    for p in pairs {
        let (Some(a), Some(b)) = (get(tx, p.a_id).await?, get(tx, p.b_id).await?) else {
            continue;
        };
        fn key(c: &Client) -> dom::DupKey<'_> {
            dom::DupKey {
                name: &c.full_name,
                phone: c.phone.as_deref(),
                email: c.email.as_deref(),
                document: c.document.as_deref(),
            }
        }
        let reasons = dom::duplicate_reasons(&key(&a), &key(&b));
        if !reasons.is_empty() {
            let reasons = reasons
                .iter()
                .map(|r| {
                    serde_json::to_value(r)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default()
                })
                .collect();
            out.push(DuplicatePair { a, b, reasons });
            if out.len() as i64 >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// Tabelas e colunas que apontam para um cliente e mudam de dono na
/// mesclagem. Cada módulo novo acrescenta as suas aqui.
pub const CLIENT_REFERENCES: &[(&str, &str)] = &[
    ("client_notes", "client_id"),
    ("files", "owner_id"),
    ("client_consents", "client_id"),
    ("technical_sheets", "client_id"),
    ("clients", "referred_by_id"),
    ("clients", "guardian_id"),
];

/// Mescla `source` em `target`: move registros relacionados, transfere
/// saldos de carteira com movimentos (nunca apaga) e marca o cadastro de
/// origem como mesclado.
pub async fn merge(
    tx: &mut TenantTx,
    source: Uuid,
    target: Uuid,
    actor: Option<Uuid>,
) -> DbResult<()> {
    for (table, column) in CLIENT_REFERENCES {
        let extra = if *table == "files" {
            " AND owner_type = 'client'"
        } else {
            ""
        };
        let sql = format!("UPDATE {table} SET {column} = $2 WHERE {column} = $1{extra}");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(source)
            .bind(target)
            .execute(tx.conn())
            .await?;
    }
    // Saldos: zera na origem e lança no destino (cashback mantém a validade).
    let rows = sqlx::query!(
        r#"SELECT wallet, expires_on, sum(amount_cents)::bigint AS "total!"
           FROM client_ledger WHERE client_id = $1 GROUP BY wallet, expires_on
           HAVING sum(amount_cents) <> 0"#,
        source
    )
    .fetch_all(tx.conn())
    .await?;
    for r in rows {
        ledger_add(
            tx,
            source,
            &r.wallet,
            -r.total,
            r.expires_on,
            "Mesclagem de cadastro",
            Some(("client", target)),
            actor,
        )
        .await?;
        ledger_add(
            tx,
            target,
            &r.wallet,
            r.total,
            r.expires_on,
            "Mesclagem de cadastro",
            Some(("client", source)),
            actor,
        )
        .await?;
    }
    sqlx::query!(
        "UPDATE clients SET merged_into_id = $2, deleted_at = now() WHERE id = $1",
        source,
        target
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

// ---- LGPD (CL-07) ----

/// Anonimiza a pedido do titular: apaga dados pessoais e mantém só o que a
/// lei exige guardar (valores financeiros, sem identificação).
pub async fn anonymize(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        r#"UPDATE clients SET full_name = 'Cliente anonimizado', nickname = NULL, phone = NULL,
                  phone2 = NULL, email = NULL, birthday = NULL, gender = NULL, document = NULL,
                  rg = NULL, address = '{}', instagram = NULL, facebook = NULL, profession = NULL,
                  tags = '{}', notes = '', search_text = '', anonymized_at = now()
           WHERE id = $1 AND deleted_at IS NULL AND anonymized_at IS NULL"#,
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    sqlx::query!(
        "UPDATE client_notes SET deleted_at = now(), body = '-' WHERE client_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE technical_sheets SET deleted_at = now(), formula = '', notes = '', products = '[]' WHERE client_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE files SET deleted_at = now() WHERE owner_type = 'client' AND owner_id = $1",
        id
    )
    .execute(tx.conn())
    .await?;
    crate::repo::forms::erase_client(tx, id).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Consent {
    pub id: Uuid,
    pub purpose: String,
    pub granted: bool,
    pub legal_basis: String,
    pub channel: String,
    pub recorded_by: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn consents(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<Consent>> {
    Ok(sqlx::query_as!(
        Consent,
        r#"SELECT id, purpose, granted, legal_basis, channel, recorded_by, created_at
           FROM client_consents WHERE client_id = $1 ORDER BY created_at DESC, id DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn record_consent(
    tx: &mut TenantTx,
    client: Uuid,
    purpose: &str,
    granted: bool,
    channel: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO client_consents (tenant_id, id, client_id, purpose, granted, channel, recorded_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        tenant,
        Uuid::now_v7(),
        client,
        purpose,
        granted,
        channel,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

/// Situação atual de um consentimento (último registro vale).
pub async fn has_consent(tx: &mut TenantTx, client: Uuid, purpose: &str) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT granted FROM client_consents WHERE client_id = $1 AND purpose = $2
           ORDER BY created_at DESC, id DESC LIMIT 1"#,
        client,
        purpose
    )
    .fetch_optional(tx.conn())
    .await?
    .unwrap_or(false))
}

// ---- Anotações ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Note {
    pub id: Uuid,
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub body: String,
    pub pinned: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

pub async fn notes(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<Note>> {
    Ok(sqlx::query_as!(
        Note,
        r#"SELECT n.id, n.author_id, u.full_name AS "author_name?", n.body, n.pinned, n.created_at
           FROM client_notes n LEFT JOIN users u ON u.id = n.author_id
           WHERE n.client_id = $1 AND n.deleted_at IS NULL
           ORDER BY n.pinned DESC, n.created_at DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn add_note(
    tx: &mut TenantTx,
    client: Uuid,
    body: &str,
    pinned: bool,
    author: Option<Uuid>,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO client_notes (tenant_id, id, client_id, author_id, body, pinned)
           VALUES ($1, $2, $3, $4, $5, $6)"#,
        tenant,
        id,
        client,
        author,
        body,
        pinned
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

pub async fn delete_note(tx: &mut TenantTx, client: Uuid, note: Uuid) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE client_notes SET deleted_at = now() WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL",
        note,
        client
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

// ---- Ficha técnica (CL-05) ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TechnicalSheet {
    pub id: Uuid,
    pub professional_id: Option<Uuid>,
    pub professional_name: Option<String>,
    pub title: String,
    pub formula: String,
    #[schema(value_type = Object)]
    pub products: Json<serde_json::Value>,
    pub processing_minutes: Option<i32>,
    pub notes: String,
    #[serde(with = "crate::fmt::date")]
    #[schema(value_type = String, format = Date)]
    pub applied_on: Date,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct SheetFields {
    pub professional_id: Option<Uuid>,
    pub title: String,
    #[serde(default)]
    pub formula: String,
    #[serde(default = "empty_arr")]
    #[schema(value_type = Object)]
    pub products: serde_json::Value,
    pub processing_minutes: Option<i32>,
    #[serde(default)]
    pub notes: String,
    #[serde(default, with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub applied_on: Option<Date>,
}

fn empty_arr() -> serde_json::Value {
    serde_json::Value::Array(vec![])
}

pub async fn sheets(tx: &mut TenantTx, client: Uuid) -> DbResult<Vec<TechnicalSheet>> {
    Ok(sqlx::query_as!(
        TechnicalSheet,
        r#"SELECT s.id, s.professional_id, p.display_name AS "professional_name?", s.title, s.formula,
                  s.products AS "products: Json<serde_json::Value>", s.processing_minutes, s.notes,
                  s.applied_on, s.version
           FROM technical_sheets s LEFT JOIN professionals p ON p.id = s.professional_id
           WHERE s.client_id = $1 AND s.deleted_at IS NULL
           ORDER BY s.applied_on DESC, s.id DESC"#,
        client
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn save_sheet(
    tx: &mut TenantTx,
    client: Uuid,
    id: Option<Uuid>,
    f: &SheetFields,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let today = OffsetDateTime::now_utc().date();
    match id {
        None => {
            let id = Uuid::now_v7();
            sqlx::query!(
                r#"INSERT INTO technical_sheets (tenant_id, id, client_id, professional_id, title, formula,
                       products, processing_minutes, notes, applied_on)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
                tenant,
                id,
                client,
                f.professional_id,
                f.title.trim(),
                f.formula,
                Json(&f.products) as Json<&serde_json::Value>,
                f.processing_minutes,
                f.notes,
                f.applied_on.unwrap_or(today)
            )
            .execute(tx.conn())
            .await
            .map_err(DbError::from_write)?;
            Ok(id)
        }
        Some(id) => {
            let n = sqlx::query!(
                r#"UPDATE technical_sheets SET professional_id = $3, title = $4, formula = $5, products = $6,
                       processing_minutes = $7, notes = $8, applied_on = $9
                   WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL"#,
                id,
                client,
                f.professional_id,
                f.title.trim(),
                f.formula,
                Json(&f.products) as Json<&serde_json::Value>,
                f.processing_minutes,
                f.notes,
                f.applied_on.unwrap_or(today)
            )
            .execute(tx.conn())
            .await
            .map_err(DbError::from_write)?
            .rows_affected();
            if n == 0 {
                return Err(DbError::NotFound);
            }
            Ok(id)
        }
    }
}

// ---- Carteiras ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LedgerRow {
    pub id: Uuid,
    pub wallet: String,
    pub amount_cents: i64,
    #[serde(with = "crate::fmt::date_opt")]
    #[schema(value_type = Option<String>, format = Date)]
    pub expires_on: Option<Date>,
    pub reason: String,
    pub source_type: Option<String>,
    pub source_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[allow(clippy::too_many_arguments)]
pub async fn ledger_add(
    tx: &mut TenantTx,
    client: Uuid,
    wallet: &str,
    amount_cents: i64,
    expires_on: Option<Date>,
    reason: &str,
    source: Option<(&str, Uuid)>,
    by: Option<Uuid>,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO client_ledger (tenant_id, id, client_id, wallet, amount_cents, expires_on,
               reason, source_type, source_id, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        tenant,
        id,
        client,
        wallet,
        amount_cents,
        expires_on,
        reason,
        source.map(|s| s.0),
        source.map(|s| s.1),
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(id)
}

pub async fn ledger(
    tx: &mut TenantTx,
    client: Uuid,
    wallet: Option<&str>,
) -> DbResult<Vec<LedgerRow>> {
    Ok(sqlx::query_as!(
        LedgerRow,
        r#"SELECT id, wallet, amount_cents, expires_on, reason, source_type, source_id, created_at
           FROM client_ledger WHERE client_id = $1 AND ($2::text IS NULL OR wallet = $2)
           ORDER BY created_at DESC, id DESC"#,
        client,
        wallet
    )
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Copy, Default, Serialize, utoipa::ToSchema)]
pub struct Balances {
    pub credit_cents: i64,
    pub cashback_cents: i64,
    pub debt_cents: i64,
}

fn epoch_day(d: Date) -> i64 {
    i64::from(d.to_julian_day()) - 2_440_588
}

/// Saldos derivados dos movimentos, com a regra de validade do domínio.
/// `FOR UPDATE` trava as linhas do cliente para usos concorrentes.
pub async fn balances(tx: &mut TenantTx, client: Uuid) -> DbResult<Balances> {
    let rows = sqlx::query!(
        r#"SELECT wallet, amount_cents, expires_on, created_at FROM client_ledger
           WHERE client_id = $1 ORDER BY created_at, id"#,
        client
    )
    .fetch_all(tx.conn())
    .await?;
    let today = epoch_day(OffsetDateTime::now_utc().date());
    let mut out = Balances::default();
    for w in ["credit", "cashback", "debt"] {
        let entries: Vec<LedgerEntry> = rows
            .iter()
            .filter(|r| r.wallet == w)
            .map(|r| LedgerEntry {
                amount_cents: r.amount_cents,
                expires_on_day: r.expires_on.map(epoch_day),
                day: epoch_day(r.created_at.date()),
            })
            .collect();
        match w {
            "credit" => out.credit_cents = dom::wallet_balance(&entries, today),
            "cashback" => out.cashback_cents = dom::wallet_balance(&entries, today),
            // Débito pode ficar negativo (pagou adiantado vira 0 de débito).
            _ => out.debt_cents = entries.iter().map(|e| e.amount_cents).sum::<i64>().max(0),
        }
    }
    Ok(out)
}

/// Trava a carteira do cliente durante a transação (uso de crédito na comanda).
pub async fn lock_wallet(tx: &mut TenantTx, client: Uuid) -> DbResult<()> {
    sqlx::query!("SELECT id FROM clients WHERE id = $1 FOR UPDATE", client)
        .fetch_optional(tx.conn())
        .await?;
    Ok(())
}

// ---- Arquivos ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FileRow {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub content_type: String,
    pub size_bytes: i64,
    #[serde(skip)]
    pub storage_key: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[allow(clippy::too_many_arguments)]
pub async fn add_file(
    tx: &mut TenantTx,
    id: Uuid,
    owner_type: &str,
    owner_id: Uuid,
    kind: &str,
    name: &str,
    content_type: &str,
    size: i64,
    key: &str,
    by: Option<Uuid>,
) -> DbResult<()> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO files (tenant_id, id, owner_type, owner_id, kind, name, content_type, size_bytes, storage_key, uploaded_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        tenant,
        id,
        owner_type,
        owner_id,
        kind,
        name,
        content_type,
        size,
        key,
        by
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(())
}

pub async fn files(tx: &mut TenantTx, owner_type: &str, owner_id: Uuid) -> DbResult<Vec<FileRow>> {
    Ok(sqlx::query_as!(
        FileRow,
        r#"SELECT id, kind, name, content_type, size_bytes, storage_key, created_at FROM files
           WHERE owner_type = $1 AND owner_id = $2 AND deleted_at IS NULL ORDER BY created_at DESC"#,
        owner_type,
        owner_id
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn file(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<(FileRow, String, Uuid)>> {
    let r = sqlx::query!(
        r#"SELECT id, kind, name, content_type, size_bytes, storage_key, created_at, owner_type, owner_id
           FROM files WHERE id = $1 AND deleted_at IS NULL"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?;
    Ok(r.map(|r| {
        (
            FileRow {
                id: r.id,
                kind: r.kind,
                name: r.name,
                content_type: r.content_type,
                size_bytes: r.size_bytes,
                storage_key: r.storage_key,
                created_at: r.created_at,
            },
            r.owner_type,
            r.owner_id,
        )
    }))
}

pub async fn delete_file(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!("UPDATE files SET deleted_at = now() WHERE id = $1", id)
        .execute(tx.conn())
        .await?;
    Ok(())
}

/// Visitas (atendimentos faturados) por cliente, alimentadas pelas comandas.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct VisitFacts {
    pub visit_days: Vec<i64>,
    pub revenue_cents: i64,
    pub orders: i64,
    pub appointments: i64,
    pub cancelled: i64,
}

pub async fn visit_facts(tx: &mut TenantTx, client: Uuid) -> DbResult<VisitFacts> {
    let days = sqlx::query_scalar!(
        r#"SELECT DISTINCT (visited_at AT TIME ZONE 'UTC')::date AS "d!" FROM client_visits WHERE client_id = $1"#,
        client
    )
    .fetch_all(tx.conn())
    .await?;
    let money = sqlx::query!(
        r#"SELECT coalesce(sum(amount_cents), 0)::bigint AS "rev!",
                  count(DISTINCT order_id) FILTER (WHERE amount_cents > 0) AS "n!"
           FROM client_visits WHERE client_id = $1"#,
        client
    )
    .fetch_one(tx.conn())
    .await?;
    let appts = sqlx::query!(
        r#"SELECT count(*) AS "total!", count(*) FILTER (WHERE status IN ('cancelled', 'no_show')) AS "canc!"
           FROM client_appointment_stats WHERE client_id = $1"#,
        client
    )
    .fetch_one(tx.conn())
    .await?;
    Ok(VisitFacts {
        visit_days: days.into_iter().map(epoch_day).collect(),
        revenue_cents: money.rev,
        orders: money.n,
        appointments: appts.total,
        cancelled: appts.canc,
    })
}

#[must_use]
pub fn today_epoch_day() -> i64 {
    epoch_day(OffsetDateTime::now_utc().date())
}
