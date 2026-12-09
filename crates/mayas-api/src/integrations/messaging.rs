//! Envio de mensagens (WhatsApp Cloud API, e-mail, SMS).
//!
//! As rotas só enfileiram em `outbound_messages`; o entregador roda em
//! segundo plano, salão por salão, e chama o provedor configurado.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mayas_db::{PgPool, TenantTx};
use uuid::Uuid;

/// Resultado do envio no provedor.
#[derive(Debug, Clone)]
pub enum SendOutcome {
    /// Aceito pelo provedor, com o id dele.
    Sent(String),
    /// Nenhum provedor real configurado: registrado como simulado.
    Simulated,
    /// Falhou; `retry` indica se vale tentar de novo.
    Failed { error: String, retry: bool },
}

pub type SendFuture<'a> = Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>>;

/// Provedor de mensagens.
pub trait Messenger: Send + Sync {
    fn send<'a>(&'a self, channel: &'a str, recipient: &'a str, body: &'a str) -> SendFuture<'a>;
}

/// Não envia nada: marca como simulado. Padrão até haver credenciais.
#[derive(Debug, Default, Clone, Copy)]
pub struct SimulatedMessenger;

impl Messenger for SimulatedMessenger {
    fn send<'a>(
        &'a self,
        _channel: &'a str,
        _recipient: &'a str,
        _body: &'a str,
    ) -> SendFuture<'a> {
        Box::pin(async { SendOutcome::Simulated })
    }
}

/// Entrega as mensagens na fila de todos os salões. Devolve quantas tratou.
pub async fn deliver_pending(
    pool: &PgPool,
    messenger: &Arc<dyn Messenger>,
) -> Result<usize, mayas_db::DbError> {
    // tenant_directory é global (sem RLS) e lista os salões ativos.
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT tenant_id FROM tenant_directory")
        .fetch_all(pool)
        .await?;
    let mut done = 0;
    for tenant in tenants {
        let mut tx = TenantTx::begin(pool, tenant.into()).await?;
        let rows: Vec<(Uuid, String, String, String, i32)> = sqlx::query_as(
            "SELECT id, channel, recipient, body, attempts FROM outbound_messages
             WHERE status = 'queued' AND send_after <= now()
             ORDER BY send_after LIMIT 50 FOR UPDATE SKIP LOCKED",
        )
        .fetch_all(tx.conn())
        .await?;
        for (id, channel, recipient, body, attempts) in rows {
            let outcome = messenger.send(&channel, &recipient, &body).await;
            let (status, provider_id, error, retry_in): (
                &str,
                Option<String>,
                Option<String>,
                Option<i32>,
            ) = match outcome {
                SendOutcome::Sent(pid) => ("sent", Some(pid), None, None),
                SendOutcome::Simulated => ("simulated", None, None, None),
                SendOutcome::Failed { error, retry } if retry && attempts < 4 => (
                    "queued",
                    None,
                    Some(error),
                    Some(60 * 2_i32.pow(attempts.unsigned_abs())),
                ),
                SendOutcome::Failed { error, .. } => ("failed", None, Some(error), None),
            };
            sqlx::query(
                "UPDATE outbound_messages SET status = $2, provider_id = $3, error = $4, attempts = attempts + 1,
                        sent_at = CASE WHEN $2 IN ('sent', 'simulated') THEN now() END,
                        send_after = CASE WHEN $5::int IS NULL THEN send_after ELSE now() + make_interval(secs => $5) END
                 WHERE id = $1",
            )
            .bind(id)
            .bind(status)
            .bind(provider_id)
            .bind(error)
            .bind(retry_in)
            .execute(tx.conn())
            .await?;
            done += 1;
        }
        tx.commit().await?;
    }
    Ok(done)
}
