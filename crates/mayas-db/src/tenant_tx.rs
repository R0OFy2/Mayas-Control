use mayas_domain::TenantId;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::DbResult;

/// Transação com contexto de tenant e RLS ativa.
///
/// ```no_run
/// # async fn f(pool: &sqlx::PgPool, tenant: mayas_domain::TenantId) -> mayas_db::DbResult<()> {
/// let mut tx = mayas_db::TenantTx::begin(pool, tenant).await?;
/// let units = mayas_db::repo::units::list(&mut tx).await?;
/// tx.commit().await?;
/// # Ok(()) }
/// ```
pub struct TenantTx {
    tx: Transaction<'static, Postgres>,
    tenant: TenantId,
}

impl TenantTx {
    pub async fn begin(pool: &PgPool, tenant: TenantId) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        // Mesmo que a conexão seja de superusuário (desenvolvimento), a
        // transação passa a rodar como `mayas_app`, que não ignora RLS.
        sqlx::query!("SET LOCAL ROLE mayas_app")
            .execute(&mut *tx)
            .await?;
        // `set_config(nome, valor, true)` = `SET LOCAL`, mas aceita parâmetro.
        sqlx::query_scalar!(
            "SELECT set_config('app.tenant_id', $1, true)",
            tenant.to_string()
        )
        .fetch_one(&mut *tx)
        .await?;
        Ok(Self { tx, tenant })
    }

    #[must_use]
    pub const fn tenant(&self) -> TenantId {
        self.tenant
    }

    /// Conexão subjacente, para os repositórios desta crate e para testes.
    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub async fn commit(self) -> DbResult<()> {
        self.tx.commit().await?;
        Ok(())
    }

    pub async fn rollback(self) -> DbResult<()> {
        self.tx.rollback().await?;
        Ok(())
    }
}

/// Transação somente leitura que enxerga todos os salões, para o backoffice
/// da equipe Mayas (seção 4.5). Continua como `mayas_app`; a política
/// `staff_read` libera só o SELECT, e a transação recusa qualquer escrita.
pub struct StaffRead {
    tx: Transaction<'static, Postgres>,
}

impl StaffRead {
    pub async fn begin(pool: &PgPool) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        sqlx::query!("SET TRANSACTION READ ONLY")
            .execute(&mut *tx)
            .await?;
        sqlx::query!("SET LOCAL ROLE mayas_app")
            .execute(&mut *tx)
            .await?;
        sqlx::query_scalar!("SELECT set_config('app.staff_read', 'on', true)")
            .fetch_one(&mut *tx)
            .await?;
        Ok(Self { tx })
    }

    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub async fn finish(self) -> DbResult<()> {
        self.tx.commit().await?;
        Ok(())
    }
}
