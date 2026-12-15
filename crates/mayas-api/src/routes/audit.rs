//! Log de auditoria pesquisável (PL-01).

use mayas_db::repo::audit;
use mayas_domain::access::{Action, Module};

use crate::ApiResult;
use crate::auth::Ctx;
use crate::extract::{Json, Query};

/// Pesquisa no log com filtros por entidade, autor, texto e período.
#[utoipa::path(get, path = "/api/audit", tag = "audit", params(audit::AuditFilter),
    responses((status = 200, body = [audit::AuditEntry]), (status = 403)))]
pub async fn search(
    mut ctx: Ctx,
    Query(filter): Query<audit::AuditFilter>,
) -> ApiResult<Json<Vec<audit::AuditEntry>>> {
    ctx.require(Module::Audit, Action::Access)?;
    Ok(Json(audit::search(&mut ctx.tx, &filter).await?))
}
