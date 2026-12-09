-- Domínio Conta (seção 7.2): Tenant, Unidade e Assinatura.
-- Convenções 7.1: UUID v7 gerado no cliente (sem DEFAULT), timestamptz em
-- UTC, `deleted_at` para exclusão lógica, `version` para concorrência e
-- dinheiro em centavos (`bigint`) com código de moeda.

CREATE TABLE tenants (
    id             uuid PRIMARY KEY,
    -- Redundante com `id`, mas mantém a mesma regra de RLS de todas as tabelas.
    tenant_id      uuid GENERATED ALWAYS AS (id) STORED,
    name           text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    slug           text NOT NULL CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{1,38})[a-z0-9]$'),
    timezone       text NOT NULL DEFAULT 'America/Sao_Paulo',
    status         text NOT NULL DEFAULT 'trial'
                   CHECK (status IN ('trial', 'active', 'past_due', 'read_only', 'cancelled')),
    trial_ends_at  timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    deleted_at     timestamptz,
    version        bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX tenants_slug_key ON tenants (slug) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('tenants');

CREATE TABLE units (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    -- NULL = usa o fuso do salão.
    timezone    text,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    -- Alvo de FKs compostas: impede que outra tabela aponte para a unidade
    -- de outro salão.
    UNIQUE (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('units');

CREATE TABLE subscriptions (
    tenant_id             uuid NOT NULL REFERENCES tenants (id),
    id                    uuid PRIMARY KEY,
    plan                  text NOT NULL CHECK (plan IN ('solo', 'equipe', 'salao', 'rede')),
    status                text NOT NULL
                          CHECK (status IN ('trialing', 'active', 'past_due', 'read_only', 'cancelled')),
    price_cents           bigint NOT NULL CHECK (price_cents >= 0),
    currency              char(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    current_period_start  timestamptz NOT NULL,
    current_period_end    timestamptz NOT NULL,
    grace_until           timestamptz,
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    version               bigint NOT NULL DEFAULT 1,
    CHECK (current_period_end > current_period_start),
    UNIQUE (tenant_id, id)
);
-- Uma assinatura vigente por salão.
CREATE UNIQUE INDEX subscriptions_one_open_per_tenant
    ON subscriptions (tenant_id) WHERE status <> 'cancelled';
SELECT mayas_enable_tenant_rls('subscriptions');
