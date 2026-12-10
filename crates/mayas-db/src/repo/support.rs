//! Suporte com IA (PL-06): conversas da pessoa com o assistente e com a
//! equipe Mayas. O lado do salão usa a transação do salão; a fila da equipe
//! lê entre salões via [`StaffRead`] e responde abrindo a transação do salão
//! da conversa.

use serde::Serialize;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbResult, StaffRead, TenantTx};

#[derive(Debug, Clone, Serialize)]
pub struct Conversation {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    pub status: String,
    pub page: String,
    pub context: Json<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub handed_off_at: Option<OffsetDateTime>,
    pub staff_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub last_message_at: OffsetDateTime,
    pub unread_user: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct Message {
    pub id: Uuid,
    pub author: String,
    pub staff_name: Option<String>,
    pub body: String,
    pub links: Json<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Conversa aberta mais recente da pessoa.
pub async fn current(tx: &mut TenantTx, user: Uuid) -> DbResult<Option<Conversation>> {
    Ok(sqlx::query_as!(
        Conversation,
        r#"SELECT id, tenant_id, user_id, status, page, context AS "context: Json<serde_json::Value>", handed_off_at, staff_id,
                  closed_at, last_message_at, unread_user, created_at
           FROM support_conversations WHERE user_id = $1 AND status <> 'closed'
           ORDER BY last_message_at DESC LIMIT 1"#,
        user
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn get(tx: &mut TenantTx, id: Uuid) -> DbResult<Option<Conversation>> {
    Ok(sqlx::query_as!(
        Conversation,
        r#"SELECT id, tenant_id, user_id, status, page, context AS "context: Json<serde_json::Value>", handed_off_at, staff_id,
                  closed_at, last_message_at, unread_user, created_at
           FROM support_conversations WHERE id = $1"#,
        id
    )
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn create(
    tx: &mut TenantTx,
    user: Uuid,
    page: &str,
    context: &serde_json::Value,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO support_conversations (tenant_id, id, user_id, page, context) VALUES ($1, $2, $3, $4, $5)",
        tenant,
        id,
        user,
        page,
        context
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

pub async fn messages(tx: &mut TenantTx, conversation: Uuid) -> DbResult<Vec<Message>> {
    Ok(sqlx::query_as!(
        Message,
        r#"SELECT id, author, staff_name, body, links AS "links: Json<serde_json::Value>", created_at
           FROM support_messages WHERE conversation_id = $1 ORDER BY created_at, id"#,
        conversation
    )
    .fetch_all(tx.conn())
    .await?)
}

pub struct NewMessage<'a> {
    pub author: &'a str,
    pub staff: Option<(Uuid, &'a str)>,
    pub body: &'a str,
    pub links: &'a serde_json::Value,
}

/// Grava a mensagem e atualiza a conversa (última mensagem; equipe marca
/// como não lida para a pessoa).
pub async fn add_message(
    tx: &mut TenantTx,
    conversation: Uuid,
    m: &NewMessage<'_>,
) -> DbResult<Uuid> {
    let tenant = tx.tenant().into_uuid();
    let id = Uuid::now_v7();
    let (staff_id, staff_name) = m.staff.map_or((None, None), |(i, n)| (Some(i), Some(n)));
    sqlx::query!(
        r#"INSERT INTO support_messages (tenant_id, id, conversation_id, author, staff_id, staff_name, body, links)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
        tenant,
        id,
        conversation,
        m.author,
        staff_id,
        staff_name,
        m.body,
        m.links
    )
    .execute(tx.conn())
    .await?;
    sqlx::query!(
        r#"UPDATE support_conversations SET last_message_at = now(),
                  unread_user = CASE WHEN $2 = 'staff' THEN true WHEN $2 = 'user' THEN false ELSE unread_user END
           WHERE id = $1"#,
        conversation,
        m.author
    )
    .execute(tx.conn())
    .await?;
    Ok(id)
}

/// Passa para uma pessoa: guarda a tela e o resumo da conta daquele momento.
pub async fn hand_off(
    tx: &mut TenantTx,
    id: Uuid,
    page: &str,
    context: &serde_json::Value,
) -> DbResult<()> {
    sqlx::query!(
        r#"UPDATE support_conversations SET status = 'waiting', handed_off_at = coalesce(handed_off_at, now()),
                  page = $2, context = $3
           WHERE id = $1 AND status = 'bot'"#,
        id,
        page,
        context
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn staff_took(tx: &mut TenantTx, id: Uuid, staff: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE support_conversations SET status = 'staff', staff_id = $2 WHERE id = $1 AND status IN ('waiting', 'staff')",
        id,
        staff
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn close(tx: &mut TenantTx, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query!(
        "UPDATE support_conversations SET status = 'closed', closed_at = now(), unread_user = false WHERE id = $1 AND status <> 'closed'",
        id
    )
    .execute(tx.conn())
    .await?
    .rows_affected()
        == 1)
}

pub async fn mark_read(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query!(
        "UPDATE support_conversations SET unread_user = false WHERE id = $1 AND unread_user",
        id
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub async fn unread_for(tx: &mut TenantTx, user: Uuid) -> DbResult<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM support_conversations WHERE user_id = $1 AND unread_user) AS "x!""#,
        user
    )
    .fetch_one(tx.conn())
    .await?)
}

// ---- Fila da equipe Mayas ----

#[derive(Debug, Clone, Serialize)]
pub struct QueueRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_name: String,
    pub user_name: String,
    pub user_email: String,
    pub status: String,
    pub page: String,
    pub staff_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub handed_off_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub last_message_at: OffsetDateTime,
    pub last_author: Option<String>,
    pub last_body: Option<String>,
}

/// Conversas passadas para a equipe. `status` vazio = em aberto (waiting e staff).
pub async fn queue(r: &mut StaffRead, status: Option<&str>) -> DbResult<Vec<QueueRow>> {
    Ok(sqlx::query_as!(
        QueueRow,
        r#"SELECT c.id, c.tenant_id, t.name AS tenant_name, u.full_name AS user_name, u.email AS user_email, c.status, c.page,
                  c.staff_id, c.handed_off_at, c.last_message_at, m.author AS "last_author?", m.body AS "last_body?"
           FROM support_conversations c
           JOIN tenants t ON t.id = c.tenant_id
           JOIN users u ON u.tenant_id = c.tenant_id AND u.id = c.user_id
           LEFT JOIN LATERAL (SELECT author, body FROM support_messages s
                              WHERE s.tenant_id = c.tenant_id AND s.conversation_id = c.id
                              ORDER BY created_at DESC, id DESC LIMIT 1) m ON true
           WHERE c.handed_off_at IS NOT NULL
             AND (($1::text IS NULL AND c.status IN ('waiting', 'staff')) OR c.status = $1)
           ORDER BY (c.status = 'waiting') DESC, c.last_message_at DESC
           LIMIT 200"#,
        status
    )
    .fetch_all(r.conn())
    .await?)
}

/// Conversa e mensagens, para a equipe (só as que foram passadas para ela).
pub async fn staff_view(
    r: &mut StaffRead,
    tenant: Uuid,
    id: Uuid,
) -> DbResult<Option<(Conversation, Vec<Message>)>> {
    let c = sqlx::query_as!(
        Conversation,
        r#"SELECT id, tenant_id, user_id, status, page, context AS "context: Json<serde_json::Value>", handed_off_at, staff_id,
                  closed_at, last_message_at, unread_user, created_at
           FROM support_conversations WHERE tenant_id = $1 AND id = $2 AND handed_off_at IS NOT NULL"#,
        tenant,
        id
    )
    .fetch_optional(r.conn())
    .await?;
    let Some(c) = c else { return Ok(None) };
    let m = sqlx::query_as!(
        Message,
        r#"SELECT id, author, staff_name, body, links AS "links: Json<serde_json::Value>", created_at
           FROM support_messages WHERE tenant_id = $1 AND conversation_id = $2 ORDER BY created_at, id"#,
        tenant,
        id
    )
    .fetch_all(r.conn())
    .await?;
    Ok(Some((c, m)))
}

pub async fn waiting_count(r: &mut StaffRead) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM support_conversations WHERE status = 'waiting'"#
    )
    .fetch_one(r.conn())
    .await?)
}

// ---- Resumo da conta para o assistente ----

pub struct Facts {
    pub salon: String,
    pub status: String,
    pub plan: Option<String>,
    pub trial_ends_at: Option<OffsetDateTime>,
    pub professionals: i64,
    pub services: i64,
    pub clients: i64,
    pub appointments_today: i64,
    pub open_invoices: i64,
    pub messages_failed_24h: i64,
    pub whatsapp_number: bool,
    pub online_booking: bool,
    pub onboarding: Json<serde_json::Value>,
}

/// Números da conta (sem nenhum dado pessoal de clientes).
pub async fn facts(tx: &mut TenantTx) -> DbResult<Facts> {
    let tenant = tx.tenant().into_uuid();
    Ok(sqlx::query_as!(
        Facts,
        r#"SELECT t.name AS salon, t.status, t.trial_ends_at,
                  (SELECT s.plan FROM subscriptions s WHERE s.tenant_id = t.id AND s.status <> 'cancelled' LIMIT 1) AS plan,
                  (SELECT count(*) FROM professionals p WHERE p.tenant_id = t.id AND p.active AND p.deleted_at IS NULL) AS "professionals!",
                  (SELECT count(*) FROM services s WHERE s.tenant_id = t.id AND s.active AND s.deleted_at IS NULL) AS "services!",
                  (SELECT count(*) FROM clients c WHERE c.tenant_id = t.id AND c.deleted_at IS NULL) AS "clients!",
                  (SELECT count(DISTINCT i.appointment_id) FROM appointment_items i JOIN appointments a ON a.id = i.appointment_id
                    WHERE i.tenant_id = t.id AND a.deleted_at IS NULL AND a.status NOT IN ('cancelled', 'no_show')
                      AND (i.starts_at AT TIME ZONE t.timezone)::date = (now() AT TIME ZONE t.timezone)::date) AS "appointments_today!",
                  (SELECT count(*) FROM subscription_invoices v WHERE v.tenant_id = t.id AND v.status = 'open') AS "open_invoices!",
                  (SELECT count(*) FROM outbound_messages m WHERE m.tenant_id = t.id AND m.status = 'failed'
                      AND m.created_at > now() - interval '24 hours') AS "messages_failed_24h!",
                  (t.whatsapp_phone_number_id IS NOT NULL) AS "whatsapp_number!",
                  coalesce((t.booking_settings->>'enabled')::boolean, false) AS "online_booking!",
                  t.onboarding AS "onboarding: Json<serde_json::Value>"
           FROM tenants t WHERE t.id = $1"#,
        tenant
    )
    .fetch_one(tx.conn())
    .await?)
}
