-- Operação SaaS (seção 4.5, PL-05): equipe Mayas, leitura entre salões
-- para o backoffice, feature flags, acesso de suporte autorizado pelo dono
-- e página pública de status.

-- Equipe interna da Mayas (fora dos salões).
CREATE TABLE staff_users (
    id            uuid PRIMARY KEY,
    email         text NOT NULL UNIQUE CHECK (email = lower(email) AND email LIKE '%@%'),
    full_name     text NOT NULL CHECK (full_name <> ''),
    password_hash text NOT NULL,
    role          text NOT NULL CHECK (role IN ('admin', 'support')),
    active        boolean NOT NULL DEFAULT true,
    last_login_at timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE staff_sessions (
    id           uuid PRIMARY KEY,
    staff_id     uuid NOT NULL REFERENCES staff_users (id),
    token_hash   bytea NOT NULL UNIQUE,
    ip           text,
    user_agent   text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    revoked_at   timestamptz
);

-- Log do que a equipe faz no backoffice (nunca alterado).
CREATE TABLE staff_audit (
    id          uuid PRIMARY KEY,
    staff_id    uuid REFERENCES staff_users (id),
    action      text NOT NULL,
    tenant_id   uuid,
    detail      jsonb,
    occurred_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX staff_audit_idx ON staff_audit (occurred_at DESC);
REVOKE UPDATE, DELETE ON staff_audit FROM mayas_app;

-- Leitura entre salões, só para o backoffice: a transação liga
-- `app.staff_read` e fica somente leitura. Política extra de SELECT; a de
-- isolamento continua valendo para escrita.
CREATE FUNCTION mayas_staff_read() RETURNS boolean
    LANGUAGE sql STABLE PARALLEL SAFE
AS $$
    SELECT current_setting('app.staff_read', true) = 'on'
$$;

DO $$
DECLARE t record;
BEGIN
    FOR t IN SELECT schemaname, tablename FROM pg_policies WHERE policyname = 'tenant_isolation' LOOP
        EXECUTE format('CREATE POLICY staff_read ON %I.%I FOR SELECT USING (mayas_staff_read())',
                       t.schemaname, t.tablename);
    END LOOP;
END
$$;

CREATE OR REPLACE FUNCTION mayas_enable_tenant_rls(tbl regclass) RETURNS void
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
    EXECUTE format('CREATE POLICY staff_read ON %s FOR SELECT USING (mayas_staff_read())', tbl);
    EXECUTE format(
        'CREATE TRIGGER touch_row BEFORE UPDATE ON %s
             FOR EACH ROW EXECUTE FUNCTION mayas_touch_row()',
        tbl);
END
$$;

-- Feature flags: padrão global, por plano, por porcentagem de salões e
-- ajuste por salão (o ajuste vence).
CREATE TABLE feature_flags (
    key          text PRIMARY KEY CHECK (key ~ '^[a-z0-9_.]{2,60}$'),
    description  text NOT NULL DEFAULT '',
    enabled      boolean NOT NULL DEFAULT false,
    plans        text[] NOT NULL DEFAULT '{}',
    rollout_pct  int NOT NULL DEFAULT 0 CHECK (rollout_pct BETWEEN 0 AND 100),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE tenant_feature_flags (
    tenant_id  uuid NOT NULL REFERENCES tenants (id),
    key        text NOT NULL REFERENCES feature_flags (key) ON DELETE CASCADE,
    enabled    boolean NOT NULL,
    set_by     uuid REFERENCES staff_users (id),
    set_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, key)
);

-- Acesso de suporte: só com autorização do dono, com prazo, e registrado.
CREATE TABLE support_grants (
    tenant_id  uuid NOT NULL REFERENCES tenants (id),
    id         uuid PRIMARY KEY,
    granted_by uuid NOT NULL,
    note       text NOT NULL DEFAULT '',
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, granted_by) REFERENCES users (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('support_grants');
REVOKE DELETE ON support_grants FROM mayas_app;

ALTER TABLE sessions ADD COLUMN staff_id uuid REFERENCES staff_users (id);
ALTER TABLE audit_events
    ADD COLUMN staff_id uuid DEFAULT nullif(current_setting('app.staff_id', true), '')::uuid;

-- Página pública de status (PL-05).
CREATE TABLE status_incidents (
    id          uuid PRIMARY KEY,
    title       text NOT NULL CHECK (title <> ''),
    impact      text NOT NULL CHECK (impact IN ('minor', 'major', 'maintenance')),
    status      text NOT NULL CHECK (status IN ('investigating', 'identified', 'monitoring', 'resolved', 'scheduled')),
    components  text[] NOT NULL CHECK (cardinality(components) > 0),
    started_at  timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz,
    created_by  uuid REFERENCES staff_users (id),
    CHECK ((status = 'resolved') = (resolved_at IS NOT NULL))
);
CREATE INDEX status_incidents_idx ON status_incidents (started_at DESC);

CREATE TABLE status_updates (
    id          uuid PRIMARY KEY,
    incident_id uuid NOT NULL REFERENCES status_incidents (id) ON DELETE CASCADE,
    status      text NOT NULL,
    message     text NOT NULL CHECK (message <> ''),
    created_by  uuid REFERENCES staff_users (id),
    created_at  timestamptz NOT NULL DEFAULT now()
);
