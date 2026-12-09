-- Base da plataforma: papel da aplicação, contexto de tenant e gatilhos comuns.
--
-- Isolamento entre salões (seção 4.1 e 8.2): toda tabela de negócio tem
-- `tenant_id` e Row-Level Security. A aplicação abre cada requisição numa
-- transação que executa
--     SET LOCAL ROLE mayas_app;
--     SELECT set_config('app.tenant_id', '<uuid>', true);  -- = SET LOCAL
-- e as políticas comparam `tenant_id` com `mayas_current_tenant()`.
-- Sem contexto, a função devolve NULL e nenhuma linha é visível.

-- Papéis são globais no cluster; o bloco tolera execuções concorrentes
-- (testes criam vários bancos em paralelo). Se o usuário das migrações não
-- puder criar o papel ou entrar nele, a migração para com instruções: em
-- produção o papel é criado antes por `deploy/windows/setup-database.sql`.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'mayas_app') THEN
        CREATE ROLE mayas_app NOLOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE;
    END IF;
EXCEPTION
    WHEN duplicate_object OR unique_violation THEN NULL;
    WHEN insufficient_privilege THEN
        RAISE EXCEPTION 'o papel mayas_app não existe e % não pode criá-lo', current_user
            USING HINT = 'Rode deploy/windows/setup-database.sql como superusuário (postgres).';
END
$$;

-- Quem roda as migrações (o dono das tabelas) precisa poder assumir o papel.
DO $$
BEGIN
    IF NOT pg_has_role(current_user, 'mayas_app', 'MEMBER') THEN
        EXECUTE format('GRANT mayas_app TO %I', current_user);
    END IF;
EXCEPTION
    WHEN duplicate_object OR invalid_grant_operation OR unique_violation THEN NULL;
    WHEN insufficient_privilege THEN
        RAISE EXCEPTION '% precisa ser membro de mayas_app', current_user
            USING HINT = 'Rode deploy/windows/setup-database.sql como superusuário (postgres).';
END
$$;

GRANT USAGE ON SCHEMA public TO mayas_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO mayas_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO mayas_app;

-- Tenant da transação atual, ou NULL se não houver (falha fechada).
CREATE FUNCTION mayas_current_tenant() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
AS $$
    SELECT NULLIF(current_setting('app.tenant_id', true), '')::uuid
$$;

-- Convenção 7.1: `version` para bloqueio otimista e sincronização offline,
-- `updated_at` sempre em UTC. Mover uma linha para outro salão já é barrado
-- pelo WITH CHECK da política; aqui garantimos também que `id` é imutável.
CREATE FUNCTION mayas_touch_row() RETURNS trigger
    LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.id IS DISTINCT FROM OLD.id THEN
        RAISE EXCEPTION 'id não pode ser alterado' USING ERRCODE = 'check_violation';
    END IF;
    NEW.version := OLD.version + 1;
    NEW.updated_at := now();
    RETURN NEW;
END
$$;

-- Aplica RLS padrão de tenant a uma tabela que tem a coluna `tenant_id`.
-- FORCE faz a política valer também para o dono da tabela.
CREATE FUNCTION mayas_enable_tenant_rls(tbl regclass) RETURNS void
    LANGUAGE plpgsql
AS $$
BEGIN
    EXECUTE format('ALTER TABLE %s ENABLE ROW LEVEL SECURITY', tbl);
    EXECUTE format('ALTER TABLE %s FORCE ROW LEVEL SECURITY', tbl);
    EXECUTE format(
        'CREATE POLICY tenant_isolation ON %s
             USING (tenant_id = mayas_current_tenant())
             WITH CHECK (tenant_id = mayas_current_tenant())',
        tbl);
    EXECUTE format(
        'CREATE TRIGGER touch_row BEFORE UPDATE ON %s
             FOR EACH ROW EXECUTE FUNCTION mayas_touch_row()',
        tbl);
END
$$;

-- Auditoria (convenção 7.1): ator, ação, entidade, antes e depois.
-- Só aceita inserção pela aplicação; nunca é alterada nem apagada.
CREATE TABLE audit_events (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL,
    actor_id     uuid,
    action       text NOT NULL CHECK (action <> ''),
    entity_type  text NOT NULL CHECK (entity_type <> ''),
    entity_id    uuid,
    before       jsonb,
    after        jsonb,
    occurred_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_events_tenant_entity_idx ON audit_events (tenant_id, entity_type, entity_id);

ALTER TABLE audit_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON audit_events
    USING (tenant_id = mayas_current_tenant())
    WITH CHECK (tenant_id = mayas_current_tenant());
REVOKE UPDATE, DELETE ON audit_events FROM mayas_app;
