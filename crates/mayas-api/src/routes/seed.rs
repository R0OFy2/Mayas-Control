//! Dados iniciais de um salão novo (cadastros básicos que todo salão usa).

use mayas_db::TenantTx;
use mayas_domain::UnitId;

use crate::ApiResult;

/// Roda dentro da transação do cadastro.
pub async fn after_signup(_tx: &mut TenantTx, _unit: UnitId) -> ApiResult<()> {
    Ok(())
}
