//! Isolamento entre salões (seção 8.2): testes que tentam ler, alterar e
//! referenciar dados de outro tenant e precisam falhar.
//!
//! Cada teste roda num banco novo criado pelo `#[sqlx::test]` a partir de
//! `DATABASE_URL`, com todas as migrações aplicadas.

use mayas_db::repo::professionals::{self, NewProfessional};
use mayas_db::repo::tenants::{self, NewTenant};
use mayas_db::repo::users::{self, NewUser};
use mayas_db::repo::{audit, units};
use mayas_db::{DbError, PgPool, TenantTx};
use mayas_domain::account::Slug;
use mayas_domain::people::{Email, Role};
use mayas_domain::{ProfessionalId, TenantId, UnitId, UserId, Version};

struct Seed {
    tenant: TenantId,
    unit: UnitId,
    user: UserId,
}

async fn seed(pool: &PgPool, slug: &str, email: &str) -> Seed {
    let tenant = TenantId::new();
    let mut tx = TenantTx::begin(pool, tenant).await.unwrap();
    tenants::create(
        &mut tx,
        &NewTenant {
            name: format!("Salão {slug}"),
            slug: Slug::parse(slug).unwrap(),
            timezone: "America/Sao_Paulo".into(),
            trial_ends_at: None,
        },
    )
    .await
    .unwrap();
    let unit = units::create(&mut tx, UnitId::new(), "Matriz")
        .await
        .unwrap()
        .id;
    let user = users::create(
        &mut tx,
        &NewUser {
            id: UserId::new(),
            email: Email::parse(email).unwrap(),
            full_name: "Dona".into(),
            role: Role::Owner,
            password_hash: None,
        },
    )
    .await
    .unwrap()
    .id;
    professionals::create(
        &mut tx,
        &NewProfessional {
            id: ProfessionalId::new(),
            unit_id: unit,
            user_id: Some(user),
            display_name: "Dona".into(),
            is_partner: false,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    Seed { tenant, unit, user }
}

async fn two_tenants(pool: &PgPool) -> (Seed, Seed) {
    let a = seed(pool, "salao-a", "dona@a.com.br").await;
    let b = seed(pool, "salao-b", "dona@b.com.br").await;
    (a, b)
}

fn is_rls_violation(err: &DbError) -> bool {
    matches!(err, DbError::Sqlx(sqlx::Error::Database(db))
        if db.code().as_deref() == Some("42501"))
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn cada_salao_so_ve_os_proprios_dados(pool: PgPool) {
    let (a, b) = two_tenants(&pool).await;

    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();
    let tenant = tenants::current(&mut tx).await.unwrap().unwrap();
    assert_eq!(tenant.id, a.tenant);

    let us = units::list(&mut tx).await.unwrap();
    assert_eq!(us.len(), 1);
    assert_eq!(us[0].id, a.unit);

    let people = users::list(&mut tx).await.unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].tenant_id, a.tenant);

    let pros = professionals::list(&mut tx).await.unwrap();
    assert!(pros.iter().all(|p| p.tenant_id == a.tenant));
    assert_eq!(pros.len(), 1);

    // Buscar o registro do outro salão pelo id exato não acha nada.
    assert!(units::get(&mut tx, b.unit).await.unwrap().is_none());
    assert!(users::get(&mut tx, b.user).await.unwrap().is_none());
    assert!(
        users::find_by_email(&mut tx, &Email::parse("dona@b.com.br").unwrap())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn sql_cru_sem_filtro_tambem_fica_isolado(pool: PgPool) {
    let (a, _b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();

    // Mesmo um SELECT sem WHERE, como um bug na aplicação faria, só vê o
    // próprio salão em todas as tabelas de negócio.
    for table in [
        "tenants",
        "units",
        "subscriptions",
        "users",
        "professionals",
        "audit_events",
    ] {
        let sql = format!("SELECT count(*) FROM {table} WHERE tenant_id <> $1");
        let leaked: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(a.tenant.into_uuid())
            .fetch_one(tx.conn())
            .await
            .unwrap();
        assert_eq!(leaked, 0, "vazamento em {table}");
    }
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn sem_contexto_de_tenant_nada_e_visivel(pool: PgPool) {
    two_tenants(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let mut tx = sqlx::Connection::begin(&mut *conn).await.unwrap();
    sqlx::query("SET LOCAL ROLE mayas_app")
        .execute(&mut *tx)
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 0, "sem app.tenant_id a política deve falhar fechada");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn nao_grava_linha_em_nome_de_outro_salao(pool: PgPool) {
    let (a, b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();

    let err = sqlx::query("INSERT INTO units (tenant_id, id, name) VALUES ($1, $2, 'Intrusa')")
        .bind(b.tenant.into_uuid())
        .bind(UnitId::new().into_uuid())
        .execute(tx.conn())
        .await
        .map_err(DbError::Sqlx)
        .unwrap_err();
    assert!(
        is_rls_violation(&err),
        "esperava violação de RLS, veio {err:?}"
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn nao_altera_nem_apaga_dados_de_outro_salao(pool: PgPool) {
    let (a, b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();

    let updated = sqlx::query("UPDATE users SET full_name = 'Hacker' WHERE id = $1")
        .bind(b.user.into_uuid())
        .execute(tx.conn())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(updated, 0);

    let deleted = sqlx::query("DELETE FROM units WHERE id = $1")
        .bind(b.unit.into_uuid())
        .execute(tx.conn())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(deleted, 0);
    tx.rollback().await.unwrap();

    // Confere do lado do salão B que nada mudou.
    let mut tx = TenantTx::begin(&pool, b.tenant).await.unwrap();
    let user = users::get(&mut tx, b.user).await.unwrap().unwrap();
    assert_eq!(user.full_name, "Dona");
    assert!(units::get(&mut tx, b.unit).await.unwrap().is_some());
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn nao_move_linha_para_outro_salao(pool: PgPool) {
    let (a, b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();
    let err = sqlx::query("UPDATE units SET tenant_id = $1 WHERE id = $2")
        .bind(b.tenant.into_uuid())
        .bind(a.unit.into_uuid())
        .execute(tx.conn())
        .await
        .map_err(DbError::Sqlx)
        .unwrap_err();
    assert!(
        is_rls_violation(&err),
        "esperava violação de RLS, veio {err:?}"
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn nao_referencia_unidade_de_outro_salao(pool: PgPool) {
    let (a, b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();
    let err = professionals::create(
        &mut tx,
        &NewProfessional {
            id: ProfessionalId::new(),
            unit_id: b.unit,
            user_id: None,
            display_name: "Infiltrada".into(),
            is_partner: false,
        },
    )
    .await
    .unwrap_err();
    // FK composta (tenant_id, unit_id) -> units: viola a chave estrangeira.
    assert!(
        matches!(&err, DbError::Sqlx(sqlx::Error::Database(db)) if db.is_foreign_key_violation()),
        "esperava violação de FK, veio {err:?}"
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn auditoria_nao_pode_ser_alterada(pool: PgPool) {
    let (a, _b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();
    audit::record(
        &mut tx,
        &audit::AuditEvent {
            actor: Some(a.user),
            action: "unit.created",
            entity_type: "unit",
            entity_id: Some(a.unit.into_uuid()),
            before: None,
            after: Some(sqlx::types::JsonValue::from("Matriz")),
        },
    )
    .await
    .unwrap();
    let err = sqlx::query("DELETE FROM audit_events")
        .execute(tx.conn())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, sqlx::Error::Database(db) if db.code().as_deref() == Some("42501")),
        "esperava permissão negada, veio {err:?}"
    );
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn contexto_nao_vaza_entre_transacoes_do_pool(pool: PgPool) {
    let (a, _b) = two_tenants(&pool).await;
    let pool1 = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();

    let tx = TenantTx::begin(&pool1, a.tenant).await.unwrap();
    tx.commit().await.unwrap();

    // A mesma (única) conexão volta ao pool limpa: sem tenant e no papel original.
    let (tenant, role): (Option<String>, String) = sqlx::query_as(
        "SELECT NULLIF(current_setting('app.tenant_id', true), ''), current_user::text",
    )
    .fetch_one(&pool1)
    .await
    .unwrap();
    assert_eq!(tenant, None);
    assert_ne!(role, "mayas_app");
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn versao_otimista_e_unicidade(pool: PgPool) {
    let (a, _b) = two_tenants(&pool).await;
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();

    let t = tenants::current(&mut tx).await.unwrap().unwrap();
    assert_eq!(t.version, Version::INITIAL);
    let renamed = tenants::rename(&mut tx, "Salão A Novo", t.version)
        .await
        .unwrap();
    assert_eq!(renamed.version, Version::INITIAL.next());
    assert!(renamed.updated_at >= t.updated_at);

    // Gravar com a versão antiga é conflito.
    let stale = tenants::rename(&mut tx, "Outro nome", t.version).await;
    assert!(matches!(stale, Err(DbError::Conflict)));

    // E-mail repetido no mesmo salão é conflito.
    let dup = users::create(
        &mut tx,
        &NewUser {
            id: UserId::new(),
            email: Email::parse("DONA@a.com.br").unwrap(),
            full_name: "Outra".into(),
            role: Role::Reception,
            password_hash: None,
        },
    )
    .await;
    assert!(matches!(dup, Err(DbError::Conflict)));
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn mesmo_email_pode_existir_em_saloes_diferentes(pool: PgPool) {
    let a = seed(&pool, "salao-a", "ana@gmail.com").await;
    let b = seed(&pool, "salao-b", "ana@gmail.com").await;
    assert_ne!(a.tenant, b.tenant);
}

/// Tabelas sem RLS de propósito: índices globais que descobrem o salão
/// (login, sessão, página pública). Qualquer outra tabela com `tenant_id`
/// precisa de RLS forçada e política de isolamento.
const GLOBAL_TABLES: &[&str] = &[
    "login_index",
    "tenant_directory",
    "sessions",
    "public_tokens",
    // Webhook Pix chega sem sessão: txid → salão.
    "pix_directory",
    // Aviso de status do WhatsApp/SMS chega sem sessão: id do provedor → salão.
    "message_directory",
    // Retorno do gateway de cobrança da assinatura: referência → salão.
    "billing_directory",
    // Chave de API chega sem sessão: hash da chave → salão.
    "api_key_directory",
    // Backoffice da equipe Mayas: ajuste de flag por salão e log da equipe.
    "tenant_feature_flags",
    "staff_audit",
    // Mensagem recebida no WhatsApp chega sem sessão: id do número → salão.
    "whatsapp_directory",
];

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn toda_tabela_com_tenant_tem_rls_forcada(pool: PgPool) {
    let rows: Vec<(String, bool, bool, i64)> = sqlx::query_as(
        r#"SELECT c.relname::text, c.relrowsecurity, c.relforcerowsecurity,
                  (SELECT count(*) FROM pg_policy p WHERE p.polrelid = c.oid)
           FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = 'public'
           WHERE c.relkind = 'r'
             AND EXISTS (SELECT 1 FROM pg_attribute a
                         WHERE a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped)"#,
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(rows.len() >= 8);
    for (table, rls, force, policies) in rows {
        if GLOBAL_TABLES.contains(&table.as_str()) {
            continue;
        }
        assert!(rls && force, "{table} sem RLS forçada");
        assert!(policies >= 1, "{table} sem política");
    }
}

#[sqlx::test(migrator = "mayas_db::MIGRATOR")]
async fn todas_as_tabelas_isoladas_mesmo_com_sql_cru(pool: PgPool) {
    let (a, _b) = two_tenants(&pool).await;
    let tables: Vec<String> = sqlx::query_scalar(
        r#"SELECT c.relname::text FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = 'public'
           WHERE c.relkind = 'r' AND c.relrowsecurity
             AND EXISTS (SELECT 1 FROM pg_attribute x WHERE x.attrelid = c.oid AND x.attname = 'tenant_id')"#,
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut tx = TenantTx::begin(&pool, a.tenant).await.unwrap();
    for table in tables {
        let sql = format!("SELECT count(*) FROM {table} WHERE tenant_id <> $1");
        let leaked: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(a.tenant.into_uuid())
            .fetch_one(tx.conn())
            .await
            .unwrap();
        assert_eq!(leaked, 0, "vazamento em {table}");
    }
}
