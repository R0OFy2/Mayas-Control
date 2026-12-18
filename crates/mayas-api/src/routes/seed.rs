//! Dados iniciais de um salão novo (cadastros básicos que todo salão usa).

use mayas_db::TenantTx;
use mayas_domain::UnitId;

use crate::ApiResult;

/// Roda dentro da transação do cadastro: contas, formas de pagamento e
/// categorias financeiras padrão.
pub async fn after_signup(tx: &mut TenantTx, _unit: UnitId) -> ApiResult<()> {
    mayas_db::repo::finance::seed(tx).await?;
    Ok(())
}
