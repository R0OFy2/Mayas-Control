use mayas_domain::account::{Slug, TenantStatus};
use mayas_domain::{TenantId, Version};
use time::OffsetDateTime;

use crate::{DbError, DbResult, TenantTx};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub id: TenantId,
    pub name: String,
    pub slug: Slug,
    pub timezone: String,
    pub status: TenantStatus,
    pub trial_ends_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub version: Version,
}

#[derive(Debug, Clone)]
pub struct NewTenant {
    pub name: String,
    pub slug: Slug,
    pub timezone: String,
    pub trial_ends_at: Option<OffsetDateTime>,
}

struct Row {
    id: uuid::Uuid,
    name: String,
    slug: String,
    timezone: String,
    status: String,
    trial_ends_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    version: i64,
}

impl TryFrom<Row> for Tenant {
    type Error = DbError;
    fn try_from(r: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            id: r.id.into(),
            name: r.name,
            slug: Slug::parse(&r.slug).map_err(|e| DbError::Corrupt(e.to_string()))?,
            timezone: r.timezone,
            status: TenantStatus::parse(&r.status)
                .ok_or_else(|| DbError::Corrupt(format!("status {}", r.status)))?,
            trial_ends_at: r.trial_ends_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
            version: Version::new(r.version),
        })
    }
}

/// Cria o salão da transação. O `id` é o tenant da própria [`TenantTx`],
/// gerado antes (UUID v7), então a política de RLS já vale na inserção.
pub async fn create(tx: &mut TenantTx, new: &NewTenant) -> DbResult<Tenant> {
    let id = tx.tenant().into_uuid();
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO tenants (id, name, slug, timezone, trial_ends_at)
           VALUES ($1, $2, $3, $4, $5)
           RETURNING id, name, slug, timezone, status, trial_ends_at,
                     created_at, updated_at, version"#,
        id,
        new.name,
        new.slug.as_str(),
        new.timezone,
        new.trial_ends_at,
    )
    .fetch_one(tx.conn())
    .await
    .map_err(DbError::from_write)?;
    row.try_into()
}

/// O salão da transação, se existir e não estiver excluído.
pub async fn current(tx: &mut TenantTx) -> DbResult<Option<Tenant>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id, name, slug, timezone, status, trial_ends_at,
                  created_at, updated_at, version
           FROM tenants
           WHERE deleted_at IS NULL"#,
    )
    .fetch_optional(tx.conn())
    .await?;
    row.map(Tenant::try_from).transpose()
}

/// Renomeia com bloqueio otimista: falha com [`DbError::Conflict`] se a
/// versão não for a esperada.
pub async fn rename(tx: &mut TenantTx, name: &str, expected: Version) -> DbResult<Tenant> {
    let row = sqlx::query_as!(
        Row,
        r#"UPDATE tenants SET name = $1
           WHERE version = $2 AND deleted_at IS NULL
           RETURNING id, name, slug, timezone, status, trial_ends_at,
                     created_at, updated_at, version"#,
        name,
        expected.get(),
    )
    .fetch_optional(tx.conn())
    .await?;
    row.ok_or(DbError::Conflict)?.try_into()
}

/// Dados da empresa (CF-01).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct CompanySettings {
    pub name: String,
    pub legal_name: Option<String>,
    pub document: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    #[schema(value_type = Object)]
    pub address: sqlx::types::Json<serde_json::Value>,
    pub business_type: String,
    pub currency: String,
    pub country: String,
    pub locale: String,
    pub timezone: String,
    pub default_theme: String,
    pub default_density: String,
    pub accent_color: String,
}

/// Dados da empresa com a versão, para bloqueio otimista.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct CompanyView {
    pub id: uuid::Uuid,
    pub slug: String,
    pub status: String,
    #[serde(flatten)]
    pub settings: CompanySettings,
    #[schema(value_type = Object)]
    pub onboarding: sqlx::types::Json<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub trial_ends_at: Option<OffsetDateTime>,
    pub version: i64,
}

pub async fn company(tx: &mut TenantTx) -> DbResult<CompanyView> {
    let r = sqlx::query!(
        r#"SELECT id, slug, status, name, legal_name, document, phone, email,
                  address AS "address: sqlx::types::Json<serde_json::Value>",
                  business_type, currency AS "currency!: String", country AS "country!: String",
                  locale, timezone, default_theme, default_density, accent_color,
                  onboarding AS "onboarding: sqlx::types::Json<serde_json::Value>",
                  trial_ends_at, version
           FROM tenants WHERE deleted_at IS NULL"#
    )
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)?;
    Ok(CompanyView {
        id: r.id,
        slug: r.slug,
        status: r.status,
        settings: CompanySettings {
            name: r.name,
            legal_name: r.legal_name,
            document: r.document,
            phone: r.phone,
            email: r.email,
            address: r.address,
            business_type: r.business_type,
            currency: r.currency.trim().to_owned(),
            country: r.country.trim().to_owned(),
            locale: r.locale,
            timezone: r.timezone,
            default_theme: r.default_theme,
            default_density: r.default_density,
            accent_color: r.accent_color,
        },
        onboarding: r.onboarding,
        trial_ends_at: r.trial_ends_at,
        version: r.version,
    })
}

pub async fn update_company(
    tx: &mut TenantTx,
    s: &CompanySettings,
    expected: i64,
) -> DbResult<CompanyView> {
    let n = sqlx::query!(
        r#"UPDATE tenants SET name = $2, legal_name = $3, document = $4, phone = $5, email = $6,
                  address = $7, business_type = $8, country = $9, locale = $10, timezone = $11,
                  default_theme = $12, default_density = $13, accent_color = $14
           WHERE version = $1 AND deleted_at IS NULL"#,
        expected,
        s.name.trim(),
        s.legal_name,
        s.document,
        s.phone,
        s.email,
        &s.address as &sqlx::types::Json<serde_json::Value>,
        s.business_type,
        s.country,
        s.locale,
        s.timezone,
        s.default_theme,
        s.default_density,
        s.accent_color,
    )
    .execute(tx.conn())
    .await
    .map_err(DbError::from_write)?
    .rows_affected();
    if n == 0 {
        return Err(DbError::Conflict);
    }
    company(tx).await
}

/// Marca um passo do onboarding (CF-06) como concluído.
pub async fn complete_onboarding_step(tx: &mut TenantTx, step: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET onboarding = onboarding || jsonb_build_object($1::text, now()) WHERE NOT onboarding ? $1",
        step
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Muda a situação comercial (assinatura, carência, modo leitura).
pub async fn set_status(tx: &mut TenantTx, status: TenantStatus) -> DbResult<()> {
    sqlx::query!(
        "UPDATE tenants SET status = $1 WHERE deleted_at IS NULL",
        status.as_str()
    )
    .execute(tx.conn())
    .await?;
    Ok(())
}
