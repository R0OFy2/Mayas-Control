-- Configurações da empresa (CF-01), perfis de acesso (CF-02), notificações
-- (CF-03), sessões e expediente da equipe (CO-01).

-- CF-01: dados da empresa, moeda, país, idioma, tema e densidade padrão.
ALTER TABLE tenants
    ADD COLUMN legal_name      text,
    ADD COLUMN document        text,
    ADD COLUMN phone           text,
    ADD COLUMN email           text,
    ADD COLUMN address         jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN business_type   text NOT NULL DEFAULT 'salon'
               CHECK (business_type IN ('salon', 'barbershop', 'aesthetics', 'nails', 'spa', 'other')),
    ADD COLUMN currency        char(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    ADD COLUMN country         char(2) NOT NULL DEFAULT 'BR',
    ADD COLUMN locale          text NOT NULL DEFAULT 'pt-BR',
    ADD COLUMN default_theme   text NOT NULL DEFAULT 'auto' CHECK (default_theme IN ('auto', 'light', 'dark')),
    ADD COLUMN default_density text NOT NULL DEFAULT 'comfortable'
               CHECK (default_density IN ('comfortable', 'compact')),
    ADD COLUMN accent_color    text NOT NULL DEFAULT '#8E3B8A' CHECK (accent_color ~ '^#[0-9A-Fa-f]{6}$'),
    -- Onboarding guiado (CF-06): passos concluídos.
    ADD COLUMN onboarding      jsonb NOT NULL DEFAULT '{}';

-- CF-02: perfis de acesso com matriz por módulo e ação.
CREATE TABLE access_profiles (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 60),
    base_role   text NOT NULL
                CHECK (base_role IN ('manager', 'reception', 'professional', 'stock', 'accountant')),
    matrix      jsonb NOT NULL DEFAULT '{}',
    is_system   boolean NOT NULL DEFAULT false,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX access_profiles_name_key ON access_profiles (tenant_id, lower(name)) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('access_profiles');

ALTER TABLE users
    ADD COLUMN access_profile_id    uuid,
    -- Matriz própria; quando presente substitui a do perfil.
    ADD COLUMN permissions_override jsonb,
    ADD COLUMN preferences          jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN notification_prefs   jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN phone                text,
    ADD COLUMN active               boolean NOT NULL DEFAULT true,
    ADD CONSTRAINT users_profile_fk FOREIGN KEY (tenant_id, access_profile_id)
        REFERENCES access_profiles (tenant_id, id);

-- Índice global de login: e-mail -> (salão, usuário). Sem RLS de propósito:
-- no login ainda não sabemos o salão. A aplicação só lê; quem escreve é o
-- gatilho abaixo, que roda como dono da tabela.
CREATE TABLE login_index (
    email      text NOT NULL,
    tenant_id  uuid NOT NULL,
    user_id    uuid NOT NULL PRIMARY KEY
);
CREATE INDEX login_index_email_idx ON login_index (email);
REVOKE INSERT, UPDATE, DELETE ON login_index FROM mayas_app;

CREATE FUNCTION mayas_sync_login_index() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = public
AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        DELETE FROM login_index WHERE user_id = OLD.id;
        RETURN OLD;
    END IF;
    IF NEW.deleted_at IS NOT NULL OR NOT NEW.active THEN
        DELETE FROM login_index WHERE user_id = NEW.id;
    ELSE
        INSERT INTO login_index (email, tenant_id, user_id)
        VALUES (NEW.email, NEW.tenant_id, NEW.id)
        ON CONFLICT (user_id) DO UPDATE SET email = EXCLUDED.email;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER users_login_index AFTER INSERT OR UPDATE OR DELETE ON users
    FOR EACH ROW EXECUTE FUNCTION mayas_sync_login_index();
INSERT INTO login_index (email, tenant_id, user_id)
    SELECT email, tenant_id, id FROM users WHERE deleted_at IS NULL;

-- Índice global de endereços públicos: slug -> salão (página pública,
-- MK-01). Mesmo esquema do login_index.
CREATE TABLE tenant_directory (
    tenant_id  uuid PRIMARY KEY,
    slug       text NOT NULL UNIQUE,
    name       text NOT NULL,
    status     text NOT NULL
);
REVOKE INSERT, UPDATE, DELETE ON tenant_directory FROM mayas_app;

CREATE FUNCTION mayas_sync_tenant_directory() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = public
AS $$
BEGIN
    IF NEW.deleted_at IS NOT NULL THEN
        DELETE FROM tenant_directory WHERE tenant_id = NEW.id;
    ELSE
        INSERT INTO tenant_directory (tenant_id, slug, name, status)
        VALUES (NEW.id, NEW.slug, NEW.name, NEW.status)
        ON CONFLICT (tenant_id) DO UPDATE
            SET slug = EXCLUDED.slug, name = EXCLUDED.name, status = EXCLUDED.status;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER tenants_directory AFTER INSERT OR UPDATE ON tenants
    FOR EACH ROW EXECUTE FUNCTION mayas_sync_tenant_directory();
INSERT INTO tenant_directory (tenant_id, slug, name, status)
    SELECT id, slug, name, status FROM tenants WHERE deleted_at IS NULL;

-- Sessões (cookie HttpOnly). O token nunca é guardado: só o SHA-256.
-- Também sem RLS: a sessão é o que descobre o salão da requisição.
CREATE TABLE sessions (
    id            uuid PRIMARY KEY,
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    user_id       uuid NOT NULL,
    token_hash    bytea NOT NULL UNIQUE,
    user_agent    text,
    ip            text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    revoked_at    timestamptz,
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX sessions_user_idx ON sessions (tenant_id, user_id);

-- CF-03: central de notificações da equipe (canal web).
CREATE TABLE notifications (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    user_id     uuid NOT NULL,
    event       text NOT NULL,
    title       text NOT NULL,
    body        text NOT NULL DEFAULT '',
    link        text,
    read_at     timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX notifications_user_idx ON notifications (tenant_id, user_id, created_at DESC);
SELECT mayas_enable_tenant_rls('notifications');

-- CO-01: profissional com expediente por dia e flags.
ALTER TABLE professionals
    ADD COLUMN schedule            jsonb NOT NULL
               DEFAULT '{"days":[[],[],[],[],[],[],[]]}',
    ADD COLUMN receives_commission boolean NOT NULL DEFAULT true,
    ADD COLUMN is_stockist         boolean NOT NULL DEFAULT false,
    ADD COLUMN phone               text,
    ADD COLUMN email               text,
    ADD COLUMN document            text,
    ADD COLUMN color               text NOT NULL DEFAULT '#8E3B8A' CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    ADD COLUMN bio                 text NOT NULL DEFAULT '',
    ADD COLUMN sort_order          integer NOT NULL DEFAULT 0;

-- Pesquisa do log de auditoria (PL-01).
CREATE INDEX audit_events_tenant_time_idx ON audit_events (tenant_id, occurred_at DESC);
CREATE INDEX audit_events_actor_idx ON audit_events (tenant_id, actor_id);
