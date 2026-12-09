use mayas_domain::{ProfessionalId, TenantId, UnitId, UserId, Version};
use time::OffsetDateTime;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Professional {
    pub id: ProfessionalId,
    pub tenant_id: TenantId,
    pub unit_id: UnitId,
    pub user_id: Option<UserId>,
    pub display_name: String,
    pub takes_appointments: bool,
    pub bookable_online: bool,
    pub is_partner: bool,
    pub active: bool,
    pub created_at: OffsetDateTime,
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

struct Row {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    unit_id: uuid::Uuid,
    user_id: Option<uuid::Uuid>,
    display_name: String,
    takes_appointments: bool,
    bookable_online: bool,
    is_partner: bool,
    active: bool,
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
            active: r.active,
            created_at: r.created_at,
            version: Version::new(r.version),
        }
    }
}

pub async fn create(tx: &mut TenantTx, new: &NewProfessional) -> DbResult<Professional> {
    let tenant = tx.tenant().into_uuid();
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO professionals (tenant_id, id, unit_id, user_id, display_name, is_partner)
           VALUES ($1, $2, $3, $4, $5, $6)
           RETURNING id, tenant_id, unit_id, user_id, display_name, takes_appointments,
                     bookable_online, is_partner, active, created_at, version"#,
        tenant,
        new.id.into_uuid(),
        new.unit_id.into_uuid(),
        new.user_id.map(UserId::into_uuid),
        new.display_name,
        new.is_partner,
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    Ok(row.into())
}

pub async fn list(tx: &mut TenantTx) -> DbResult<Vec<Professional>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, tenant_id, unit_id, user_id, display_name, takes_appointments,
                  bookable_online, is_partner, active, created_at, version
           FROM professionals WHERE deleted_at IS NULL ORDER BY id"#,
    )
    .fetch_all(tx.conn())
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}
