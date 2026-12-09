-- Domínio Clientes (CL-01 a CL-07): cadastro, dependentes, etiquetas,
-- anotações, arquivos, consentimentos LGPD, ficha técnica e carteiras
-- (crédito, cashback, débito) derivadas de movimentos.

CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE clients (
    tenant_id            uuid NOT NULL REFERENCES tenants (id),
    id                   uuid PRIMARY KEY,
    full_name            text NOT NULL CHECK (length(trim(full_name)) BETWEEN 1 AND 160),
    nickname             text,
    phone                text,      -- E.164
    phone2               text,
    email                text,
    birthday             date,
    gender               text CHECK (gender IN ('female', 'male', 'other', 'unspecified')),
    document             text,      -- CPF
    rg                   text,
    address              jsonb NOT NULL DEFAULT '{}',
    instagram            text,
    facebook             text,
    profession           text,
    referred_by_id       uuid,
    guardian_id          uuid,      -- dependente (filho, por exemplo) de outro cliente
    tags                 text[] NOT NULL DEFAULT '{}',
    default_discount_bp  integer NOT NULL DEFAULT 0 CHECK (default_discount_bp BETWEEN 0 AND 10000),
    notes                text NOT NULL DEFAULT '',
    origin               text NOT NULL DEFAULT 'reception'
                         CHECK (origin IN ('reception', 'online', 'import', 'whatsapp', 'referral')),
    blocked              boolean NOT NULL DEFAULT false,
    search_text          text NOT NULL DEFAULT '',
    merged_into_id       uuid,
    anonymized_at        timestamptz,
    created_by           uuid,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    deleted_at           timestamptz,
    version              bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, referred_by_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, guardian_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, merged_into_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX clients_search_trgm ON clients USING gin (search_text gin_trgm_ops);
CREATE INDEX clients_phone_idx ON clients (tenant_id, phone) WHERE deleted_at IS NULL;
CREATE INDEX clients_birthday_idx ON clients (tenant_id, (extract(month FROM birthday)), (extract(day FROM birthday)))
    WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('clients');

CREATE TABLE client_notes (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    client_id   uuid NOT NULL,
    author_id   uuid,
    body        text NOT NULL CHECK (length(body) BETWEEN 1 AND 5000),
    pinned      boolean NOT NULL DEFAULT false,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX client_notes_client_idx ON client_notes (tenant_id, client_id, created_at DESC);
SELECT mayas_enable_tenant_rls('client_notes');

-- Arquivos (fotos, documentos). O conteúdo fica no armazenamento de
-- arquivos (disco local ou S3); aqui só a referência.
CREATE TABLE files (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    owner_type    text NOT NULL,       -- 'client', 'product', ...
    owner_id      uuid NOT NULL,
    kind          text NOT NULL DEFAULT 'document' CHECK (kind IN ('document', 'photo', 'before', 'after', 'signature')),
    name          text NOT NULL,
    content_type  text NOT NULL,
    size_bytes    bigint NOT NULL CHECK (size_bytes >= 0),
    storage_key   text NOT NULL,
    uploaded_by   uuid,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    deleted_at    timestamptz,
    version       bigint NOT NULL DEFAULT 1
);
CREATE INDEX files_owner_idx ON files (tenant_id, owner_type, owner_id) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('files');

-- CL-07: consentimentos com base legal e histórico (concedido/revogado).
CREATE TABLE client_consents (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    client_id    uuid NOT NULL,
    purpose      text NOT NULL CHECK (purpose IN ('marketing', 'image', 'health_data', 'whatsapp')),
    granted      boolean NOT NULL,
    legal_basis  text NOT NULL DEFAULT 'consent',
    channel      text NOT NULL DEFAULT 'reception',
    recorded_by  uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX client_consents_idx ON client_consents (tenant_id, client_id, purpose, created_at DESC);
SELECT mayas_enable_tenant_rls('client_consents');

-- CL-05: ficha técnica de química (fórmula, produtos, tempos).
CREATE TABLE technical_sheets (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    client_id        uuid NOT NULL,
    professional_id  uuid,
    title            text NOT NULL CHECK (length(trim(title)) BETWEEN 1 AND 120),
    formula          text NOT NULL DEFAULT '',
    products         jsonb NOT NULL DEFAULT '[]',
    processing_minutes integer CHECK (processing_minutes BETWEEN 0 AND 600),
    notes            text NOT NULL DEFAULT '',
    applied_on       date NOT NULL DEFAULT CURRENT_DATE,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    deleted_at       timestamptz,
    version          bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX technical_sheets_client_idx ON technical_sheets (tenant_id, client_id, applied_on DESC);
SELECT mayas_enable_tenant_rls('technical_sheets');

-- Carteiras do cliente: crédito, cashback e débito. Só inserção; estorno é
-- um movimento de sinal contrário (registros financeiros nunca são apagados).
CREATE TABLE client_ledger (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    client_id    uuid NOT NULL,
    wallet       text NOT NULL CHECK (wallet IN ('credit', 'cashback', 'debt')),
    amount_cents bigint NOT NULL CHECK (amount_cents <> 0),
    expires_on   date,
    reason       text NOT NULL,
    source_type  text,
    source_id    uuid,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX client_ledger_idx ON client_ledger (tenant_id, client_id, wallet, created_at);
SELECT mayas_enable_tenant_rls('client_ledger');
REVOKE UPDATE, DELETE ON client_ledger FROM mayas_app;

-- Fatos do painel do cliente (CL-02). Começam vazias; Agenda e Comandas
-- substituem as definições com os dados reais. `security_invoker` faz a
-- RLS das tabelas de origem valer para quem consulta.
CREATE VIEW client_visits WITH (security_invoker = true) AS
    SELECT NULL::uuid AS tenant_id, NULL::uuid AS client_id, NULL::uuid AS professional_id,
           NULL::uuid AS order_id, NULL::timestamptz AS visited_at, NULL::bigint AS amount_cents
    WHERE false;
CREATE VIEW client_appointment_stats WITH (security_invoker = true) AS
    SELECT NULL::uuid AS tenant_id, NULL::uuid AS client_id, NULL::text AS status
    WHERE false;
