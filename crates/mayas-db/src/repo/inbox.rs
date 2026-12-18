//! Caixa de entrada do WhatsApp (MK-07): conversas, mensagens recebidas e
//! respostas rápidas. As respostas são `outbound_messages` com kind
//! `inbox_reply`; a conversa junta as duas pontas pelo telefone.

use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, PgPool, TenantTx};

pub const REPLY_KIND: &str = "inbox_reply";

// ---- Número do salão ----

/// Salão dono do número (a mensagem recebida chega sem sessão).
pub async fn tenant_by_number(pool: &PgPool, phone_number_id: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT tenant_id FROM whatsapp_directory WHERE phone_number_id = $1",
        phone_number_id
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn number(tx: &mut TenantTx) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT whatsapp_phone_number_id FROM tenants WHERE id = current_setting('app.tenant_id', true)::uuid"
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Grava o número do salão. Devolve `false` se outro salão já usa o número.
pub async fn set_number(tx: &mut TenantTx, phone_number_id: Option<&str>) -> DbResult<bool> {
    let tenant = tx.tenant().into_uuid();
    if let Some(n) = phone_number_id {
        let owner = sqlx::query_scalar!(
            "SELECT tenant_id FROM whatsapp_directory WHERE phone_number_id = $1",
            n
        )
        .fetch_optional(tx.conn())
        .await?;
        if owner.is_some_and(|o| o != tenant) {
            return Ok(false);
        }
    }
    sqlx::query!(
        "DELETE FROM whatsapp_directory WHERE tenant_id = $1",
        tenant
    )
    .execute(tx.conn())
    .await?;
    if let Some(n) = phone_number_id {
        sqlx::query!(
            "INSERT INTO whatsapp_directory (phone_number_id, tenant_id) VALUES ($1, $2)",
            n,
            tenant
        )
        .execute(tx.conn())
        .await?;
    }
    sqlx::query!(
        "UPDATE tenants SET whatsapp_phone_number_id = $1 WHERE id = $2",
        phone_number_id,
        tenant
    )
    .execute(tx.conn())
    .await?;
    Ok(true)
}

// ---- Conversas ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Conversation {
    pub id: Uuid,
    pub phone: String,
    pub contact_name: String,
    pub client_id: Option<Uuid>,
    pub client_name: Option<String>,
    pub status: String,
    pub assigned_to: Option<Uuid>,
    pub assigned_name: Option<String>,
    pub unread: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_inbound_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub last_message_at: OffsetDateTime,
    pub last_preview: String,
    pub version: i64,
}

/// Filtro da lista: `status` open/closed; `only` = mine/unassigned/unread.
pub struct ListFilter<'a> {
    pub status: &'a str,
    pub only: Option<&'a str>,
    pub search: Option<&'a str>,
    /// Sem "ver todos": só as atribuídas a esta pessoa e as sem dono.
    pub restrict_to: Option<Uuid>,
    pub me: Uuid,
}

pub async fn list(tx: &mut TenantTx, f: &ListFilter<'_>) -> DbResult<Vec<Conversation>> {
    let search = f
        .search
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.replace(['%', '_'], "")));
    let digits: Option<String> = f
        .search
        .map(|s| s.chars().filter(char::is_ascii_digit).collect());
    let digits = digits.filter(|d| d.len() >= 3).map(|d| format!("%{d}%"));
    Ok(sqlx::query_as!(
        Conversation,
        r#"SELECT c.id, c.phone, c.contact_name, c.client_id, cl.full_name AS "client_name?",
                  c.status, c.assigned_to, u.full_name AS "assigned_name?", c.unread,
                  c.last_inbound_at, c.last_message_at, c.last_preview, c.version
           FROM conversations c
           LEFT JOIN clients cl ON cl.id = c.client_id
           LEFT JOIN users u ON u.id = c.assigned_to
           WHERE c.status = $1
             AND ($2::uuid IS NULL OR c.assigned_to IS NULL OR c.assigned_to = $2)
             AND ($3::text IS NULL
                  OR ($3 = 'mine' AND c.assigned_to = $4)
                  OR ($3 = 'unassigned' AND c.assigned_to IS NULL)
                  OR ($3 = 'unread' AND c.unread > 0))
             AND ($5::text IS NULL OR c.contact_name ILIKE $5 OR cl.full_name ILIKE $5
                  OR c.last_preview ILIKE $5 OR ($6::text IS NOT NULL AND c.phone LIKE $6))
           ORDER BY c.last_message_at DESC
           LIMIT 200"#,
        f.status,
        f.restrict_to,
        f.only,
        f.me,
        search,
        digits
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Conversation>> {
    Ok(sqlx::query_as!(
        Conversation,
        r#"SELECT c.id, c.phone, c.contact_name, c.client_id, cl.full_name AS "client_name?",
                  c.status, c.assigned_to, u.full_name AS "assigned_name?", c.unread,
                  c.last_inbound_at, c.last_message_at, c.last_preview, c.version
           FROM conversations c
           LEFT JOIN clients cl ON cl.id = c.client_id
           LEFT JOIN users u ON u.id = c.assigned_to
           WHERE c.id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn lock(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM conversations WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(tx.conn())
            .await?
            .is_some(),
    )
}

/// Conversas com mensagem não lida (badge do menu).
pub async fn unread_total(tx: &mut TenantTx, restrict_to: Option<Uuid>) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM conversations
           WHERE status = 'open' AND unread > 0
             AND ($1::uuid IS NULL OR assigned_to IS NULL OR assigned_to = $1)"#,
        restrict_to
    )
    .fetch_one(tx.conn())
    .await?)
}

/// Cliente com este celular (o cadastro mais recente, se houver mais de um).
pub async fn client_by_phone(tx: &mut TenantTx, phone: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id FROM clients
           WHERE (phone = $1 OR phone2 = $1) AND deleted_at IS NULL AND anonymized_at IS NULL
             AND merged_into_id IS NULL
           ORDER BY updated_at DESC LIMIT 1"#,
        phone
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Uma mensagem que chegou.
pub struct Inbound<'a> {
    pub phone: &'a str,
    pub contact_name: &'a str,
    pub provider_id: &'a str,
    pub kind: &'a str,
    pub body: &'a str,
    pub preview: &'a str,
    pub received_at: OffsetDateTime,
}

/// Grava a mensagem recebida, abrindo (ou reabrindo) a conversa. Devolve
/// `None` se o provedor já tinha entregue esta mensagem.
pub async fn receive(tx: &mut TenantTx, m: &Inbound<'_>) -> DbResult<Option<(Uuid, Uuid)>> {
    let tenant = tx.tenant().into_uuid();
    let dup = sqlx::query_scalar!(
        "SELECT id FROM inbound_messages WHERE provider_id = $1",
        m.provider_id
    )
    .fetch_optional(tx.conn())
    .await?;
    if dup.is_some() {
        return Ok(None);
    }
    let client = client_by_phone(tx, m.phone).await?;
    let conv = sqlx::query_scalar!(
        r#"INSERT INTO conversations (tenant_id, id, phone, contact_name, client_id, unread,
                                      last_inbound_at, last_message_at, last_preview)
           VALUES ($1, $2, $3, $4, $5, 1, $6, $6, $7)
           ON CONFLICT (tenant_id, phone) DO UPDATE SET
               contact_name = CASE WHEN EXCLUDED.contact_name <> '' THEN EXCLUDED.contact_name
                                   ELSE conversations.contact_name END,
               client_id = coalesce(conversations.client_id, EXCLUDED.client_id),
               unread = conversations.unread + 1,
               status = 'open', closed_at = NULL,
               last_inbound_at = greatest(conversations.last_inbound_at, EXCLUDED.last_inbound_at),
               last_message_at = greatest(conversations.last_message_at, EXCLUDED.last_message_at),
               last_preview = EXCLUDED.last_preview
           RETURNING id"#,
        tenant,
        Uuid::now_v7(),
        m.phone,
        m.contact_name,
        client,
        m.received_at,
        m.preview
    )
    .fetch_one(tx.conn())
    .await?;
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO inbound_messages (tenant_id, id, conversation_id, provider_id, kind, body, received_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        tenant,
        id,
        conv,
        m.provider_id,
        m.kind,
        m.body,
        m.received_at
    )
    .execute(tx.conn())
    .await?;
    Ok(Some((conv, id)))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ThreadMessage {
    pub id: Uuid,
    /// `in` (da cliente) ou `out` (do salão).
    pub direction: String,
    pub kind: String,
    pub body: String,
    /// Status de entrega das enviadas (queued, sent, delivered, read, failed, simulated).
    pub status: Option<String>,
    pub author_name: Option<String>,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// Mensagens da conversa: recebidas + tudo que saiu por WhatsApp para o
/// número (respostas, lembretes, automações), em ordem.
pub async fn thread(tx: &mut TenantTx, conv: Uuid, phone: &str) -> DbResult<Vec<ThreadMessage>> {
    Ok(sqlx::query_as!(
        ThreadMessage,
        r#"SELECT id AS "id!", direction AS "direction!", kind AS "kind!", body AS "body!",
                  status, author_name, error, at AS "at!"
           FROM (
               SELECT i.id, 'in' AS direction, i.kind, i.body, NULL::text AS status,
                      NULL::text AS author_name, NULL::text AS error, i.received_at AS at
               FROM inbound_messages i WHERE i.conversation_id = $1
               UNION ALL
               SELECT o.id, 'out', o.kind, o.body, o.status, u.full_name, o.error, o.created_at
               FROM outbound_messages o LEFT JOIN users u ON u.id = o.created_by
               WHERE o.channel = 'whatsapp' AND o.recipient = $2
           ) t
           ORDER BY at, id
           LIMIT 500"#,
        conv,
        phone
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn mark_read(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE conversations SET unread = 0 WHERE id = $1 AND unread > 0",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn assign(tx: &mut TenantTx, id: Uuid, user: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE conversations SET assigned_to = $2 WHERE id = $1",
        id,
        user
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn set_status(tx: &mut TenantTx, id: Uuid, status: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE conversations SET status = $2, unread = CASE WHEN $2 = 'closed' THEN 0 ELSE unread END,
                closed_at = CASE WHEN $2 = 'closed' THEN now() END
         WHERE id = $1",
        id,
        status
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn link_client(tx: &mut TenantTx, id: Uuid, client: Option<Uuid>) -> DbResult<()> {
    sqlx::query!(
        "UPDATE conversations SET client_id = $2 WHERE id = $1",
        id,
        client
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Resposta enviada: entra na fila e vira a última mensagem da conversa.
pub async fn reply(
    tx: &mut TenantTx,
    conv: &Conversation,
    body: &str,
    preview: &str,
    by: Uuid,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        r#"INSERT INTO outbound_messages (tenant_id, id, channel, recipient, client_id, kind, body,
                                          ref_type, ref_id, created_by)
           VALUES ($1, $2, 'whatsapp', $3, $4, $5, $6, 'conversation', $7, $8)"#,
        tenant,
        id,
        conv.phone,
        conv.client_id,
        REPLY_KIND,
        body,
        conv.id,
        by
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        "UPDATE conversations SET last_message_at = now(), last_preview = $2, unread = 0,
                assigned_to = coalesce(assigned_to, $3)
         WHERE id = $1",
        conv.id,
        preview,
        by
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

// ---- Respostas rápidas ----

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QuickReply {
    pub id: Uuid,
    pub shortcut: String,
    pub title: String,
    pub body: String,
    pub active: bool,
    pub version: i64,
}

pub async fn quick_replies(tx: &mut TenantTx) -> DbResult<Vec<QuickReply>> {
    Ok(sqlx::query_as!(
        QuickReply,
        "SELECT id, shortcut, title, body, active, version FROM quick_replies
         ORDER BY active DESC, shortcut"
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn quick_reply(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<QuickReply>> {
    Ok(sqlx::query_as!(
        QuickReply,
        "SELECT id, shortcut, title, body, active, version FROM quick_replies WHERE id = $1",
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

/// Já existe outra resposta ativa com o atalho?
pub async fn shortcut_taken(
    tx: &mut TenantTx,
    shortcut: &str,
    except: Option<Uuid>,
) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM quick_replies WHERE active AND shortcut = $1 AND ($2::uuid IS NULL OR id <> $2)",
        shortcut,
        except
    )
    .fetch_optional(tx.conn())
    .await?
    .is_some())
}

pub async fn insert_quick(
    tx: &mut TenantTx,
    shortcut: &str,
    title: &str,
    body: &str,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO quick_replies (tenant_id, id, shortcut, title, body) VALUES ($1, $2, $3, $4, $5)",
        tenant,
        id,
        shortcut,
        title,
        body
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn update_quick(
    tx: &mut TenantTx,
    id: Uuid,
    shortcut: &str,
    title: &str,
    body: &str,
    active: bool,
) -> DbResult<()> {
    sqlx::query!(
        "UPDATE quick_replies SET shortcut = $2, title = $3, body = $4, active = $5 WHERE id = $1",
        id,
        shortcut,
        title,
        body,
        active
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Primeira leitura: marca o salão para criar as respostas prontas uma vez só.
pub async fn claim_seed(tx: &mut TenantTx) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE tenants SET quick_replies_seeded = true
         WHERE id = current_setting('app.tenant_id', true)::uuid AND NOT quick_replies_seeded"
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}
