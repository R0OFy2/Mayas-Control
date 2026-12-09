//! Profissionais (CO-01).

use mayas_domain::schedule::WeekSchedule;
use mayas_domain::{ProfessionalId, TenantId, UnitId, UserId, Version};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Professional {
    #[schema(value_type = Uuid)]
    pub id: ProfessionalId,
    #[schema(value_type = Uuid)]
    pub tenant_id: TenantId,
    #[schema(value_type = Uuid)]
    pub unit_id: UnitId,
    #[schema(value_type = Option<Uuid>)]
    pub user_id: Option<UserId>,
    pub display_name: String,
    pub takes_appointments: bool,
    pub bookable_online: bool,
    pub is_partner: bool,
    pub receives_commission: bool,
    pub is_stockist: bool,
    pub active: bool,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub document: Option<String>,
    pub color: String,
    pub bio: String,
    pub sort_order: i32,
    /// Categoria de agenda (Cabelo, Unhas...) para filtrar colunas.
    pub agenda_group: Option<String>,
    #[schema(value_type = Object)]
    pub schedule: WeekSchedule,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[schema(value_type = i64)]
    pub version: Version,
}

#[derive(Debug, Clone)]
pub struct NewProfessional {
    pub id: ProfessionalId,
    pub unit_id: UnitId,
    pub user_id: Option<UserId>,
    pub display_name: String,
    pub is_partner: bool,
}

/// Todos os campos editáveis do cadastro.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ProfessionalFields {
    pub display_name: String,
    #[schema(value_type = Option<Uuid>)]
    pub user_id: Option<UserId>,
    #[serde(default = "yes")]
    pub takes_appointments: bool,
    #[serde(default = "yes")]
    pub bookable_online: bool,
    #[serde(default)]
    pub is_partner: bool,
    #[serde(default = "yes")]
    pub receives_commission: bool,
    #[serde(default)]
    pub is_stockist: bool,
    #[serde(default = "yes")]
    pub active: bool,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub document: Option<String>,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub agenda_group: Option<String>,
    #[serde(default = "WeekSchedule::standard")]
    #[schema(value_type = Object)]
    pub schedule: WeekSchedule,
}

const fn yes() -> bool {
    true
}
fn default_color() -> String {
    "#8E3B8A".into()
}

struct Row {
    id: Uuid,
    tenant_id: Uuid,
    unit_id: Uuid,
    user_id: Option<Uuid>,
    display_name: String,
    takes_appointments: bool,
    bookable_online: bool,
    is_partner: bool,
    receives_commission: bool,
    is_stockist: bool,
    active: bool,
    phone: Option<String>,
    email: Option<String>,
    document: Option<String>,
    color: String,
    bio: String,
    sort_order: i32,
    agenda_group: Option<String>,
    schedule: Json<WeekSchedule>,
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for Professional {
    fn from(r: Row) -> Self {
        Self {
            id: r.id.into(),
            tenant_id: r.tenant_id.into(),
            unit_id: r.unit_id.into(),
            user_id: r.user_id.map(Into::into),
            display_name: r.display_name,
            takes_appointments: r.takes_appointments,
            bookable_online: r.bookable_online,
            is_partner: r.is_partner,
            receives_commission: r.receives_commission,
            is_stockist: r.is_stockist,
            active: r.active,
            phone: r.phone,
            email: r.email,
            document: r.document,
            color: r.color,
            bio: r.bio,
            sort_order: r.sort_order,
            agenda_group: r.agenda_group,
            schedule: r.schedule.0,
            created_at: r.created_at,
            version: Version::new(r.version),
        }
    }
}

async fn fetch(
    tx: &mut TenantTx,
    id: Option<Uuid>,
    user_id: Option<Uuid>,
) -> DbResult<Vec<Professional>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, unit_id, user_id, display_name, takes_appointments,
                  bookable_online, is_partner, receives_commission, is_stockist, active,
                  phone, email, document, color, bio, sort_order, agenda_group,
                  schedule AS "schedule: Json<WeekSchedule>", created_at, version
           FROM professionals
           WHERE deleted_at IS NULL
             AND ($1::uuid IS NULL OR id = $1)
             AND ($2::uuid IS NULL OR user_id = $2)
           ORDER BY sort_order, display_name, id"#,
        id,
        user_id
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn create(tx: &mut TenantTx, new: &NewProfessional) -> DbResult<Professional> {
    let tenant = tx.tenant().into_uuid();
    sqlx::query!(
        r#"INSERT INTO professionals (tenant_id, id, unit_id, user_id, display_name, is_partner)
           VALUES ($1, $2, $3, $4, $5, $6)"#,
        tenant,
        new.id.into_uuid(),
        new.unit_id.into_uuid(),
        new.user_id.map(UserId::into_uuid),
        new.display_name,
        new.is_partner,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    get(tx, new.id).await?.ok_or(DbError::NotFound)
}

pub async fn create_full(
    tx: &mut TenantTx,
    id: ProfessionalId,
    unit_id: UnitId,
    f: &ProfessionalFields,
) -> DbResult<Professional> {
    create(
        tx,
        &NewProfessional {
            id,
            unit_id,
            user_id: f.user_id,
            display_name: f.display_name.clone(),
            is_partner: f.is_partner,
        },
    )
    .await?;
    update(tx, id, f, Version::INITIAL).await
}

pub async fn update(
    tx: &mut TenantTx,
    id: ProfessionalId,
    f: &ProfessionalFields,
    expected: Version,
) -> DbResult<Professional> {
    let n = sqlx::query!(
        r#"UPDATE professionals SET display_name = $3, user_id = $4, takes_appointments = $5,
                  bookable_online = $6, is_partner = $7, receives_commission = $8,
                  is_stockist = $9, active = $10, phone = $11, email = $12, document = $13,
                  color = $14, bio = $15, sort_order = $16, schedule = $17, agenda_group = $18
           WHERE id = $1 AND version = $2 AND deleted_at IS NULL"#,
        id.into_uuid(),
        expected.get(),
        f.display_name.trim(),
        f.user_id.map(UserId::into_uuid),
        f.takes_appointments,
        f.bookable_online,
        f.is_partner,
        f.receives_commission,
        f.is_stockist,
        f.active,
        f.phone,
        f.email,
        f.document,
        f.color,
        f.bio,
        f.sort_order,
        Json(&f.schedule) as Json<&WeekSchedule>,
        f.agenda_group
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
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

pub async fn get(tx: &mut TenantTx, id: ProfessionalId) -> DbResult<Option<Professional>> {
    Ok(fetch(tx, Some(id.into_uuid()), None).await?.pop())
}

pub async fn for_user(tx: &mut TenantTx, user: UserId) -> DbResult<Option<Professional>> {
    Ok(fetch(tx, None, Some(user.into_uuid())).await?.pop())
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<Professional>> {
    fetch(tx, None, None).await
}

pub async fn soft_delete(tx: &mut TenantTx, id: ProfessionalId) -> DbResult<()> {
    let n = sqlx::query!(
        "UPDATE professionals SET deleted_at = now(), active = false WHERE id = $1 AND deleted_at IS NULL",
        id.into_uuid()
    )
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub async fn count_active(tx: &mut TenantTx) -> DbResult<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM professionals WHERE active AND deleted_at IS NULL"#
    )
    .fetch_one(tx.conn())
    .await?)
}
