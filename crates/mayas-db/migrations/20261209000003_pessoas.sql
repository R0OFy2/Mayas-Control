-- Domínio Pessoas e acesso (seção 7.2): Usuário e Profissional.
-- Perfis de acesso, permissões, passkeys e sessões entram com o módulo de
-- autenticação.

CREATE TABLE users (
    tenant_id      uuid NOT NULL REFERENCES tenants (id),
    id             uuid PRIMARY KEY,
    -- Normalizado em minúsculas pela crate de domínio (`Email`).
    email          text NOT NULL CHECK (email = lower(email) AND email ~ '^[^@\s]+@[^@\s]+\.[^@\s]+$'),
    full_name      text NOT NULL CHECK (length(trim(full_name)) BETWEEN 1 AND 120),
    role           text NOT NULL
                   CHECK (role IN ('owner', 'manager', 'reception', 'professional', 'stock', 'accountant')),
    -- Argon2id (PHC string). NULL quando o acesso é só por passkey/Google.
    password_hash  text,
    last_login_at  timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    deleted_at     timestamptz,
    version        bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX users_tenant_email_key ON users (tenant_id, email) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('users');

CREATE TABLE professionals (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    unit_id       uuid NOT NULL,
    user_id       uuid,
    display_name  text NOT NULL CHECK (length(trim(display_name)) BETWEEN 1 AND 80),
    -- Flags do profissional (seção 7.2): quem atende pela agenda, quem
    -- aparece na página pública, quem trabalha como parceiro (Lei 13.352/2016).
    takes_appointments boolean NOT NULL DEFAULT true,
    bookable_online    boolean NOT NULL DEFAULT true,
    is_partner         boolean NOT NULL DEFAULT false,
    active        boolean NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    deleted_at    timestamptz,
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    -- FKs compostas: unidade e usuário precisam ser do mesmo salão.
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX professionals_unit_idx ON professionals (tenant_id, unit_id) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX professionals_user_key ON professionals (tenant_id, user_id)
    WHERE user_id IS NOT NULL AND deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('professionals');
