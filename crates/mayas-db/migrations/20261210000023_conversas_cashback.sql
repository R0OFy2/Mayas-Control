-- V1.5 Marketing: caixa de entrada do WhatsApp (MK-07) e cashback por item (MK-10).

-- ---- Caixa de entrada compartilhada ----

-- Número do WhatsApp Business do salão (id do número na Cloud API).
ALTER TABLE tenants ADD COLUMN whatsapp_phone_number_id text;

-- A mensagem recebida chega sem sessão: id do número → salão. Global, sem RLS.
CREATE TABLE whatsapp_directory (
    phone_number_id text PRIMARY KEY,
    tenant_id       uuid NOT NULL UNIQUE REFERENCES tenants (id),
    created_at      timestamptz NOT NULL DEFAULT now()
);

-- Uma conversa por número de telefone (E.164).
CREATE TABLE conversations (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    phone            text NOT NULL,
    contact_name     text NOT NULL DEFAULT '',
    client_id        uuid,
    status           text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    assigned_to      uuid,
    unread           integer NOT NULL DEFAULT 0 CHECK (unread >= 0),
    last_inbound_at  timestamptz,
    last_message_at  timestamptz NOT NULL DEFAULT now(),
    last_preview     text NOT NULL DEFAULT '',
    closed_at        timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, phone),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, assigned_to) REFERENCES users (tenant_id, id)
);
CREATE INDEX conversations_recent_idx ON conversations (tenant_id, status, last_message_at DESC);
SELECT mayas_enable_tenant_rls('conversations');
REVOKE DELETE ON conversations FROM mayas_app;

-- Mensagens recebidas. As respostas saem por outbound_messages
-- (kind 'inbox_reply') e aparecem na conversa pelo telefone.
CREATE TABLE inbound_messages (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    conversation_id  uuid NOT NULL,
    provider_id      text NOT NULL,
    kind             text NOT NULL DEFAULT 'text',
    body             text NOT NULL,
    received_at      timestamptz NOT NULL DEFAULT now(),
    created_at       timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, provider_id),
    FOREIGN KEY (tenant_id, conversation_id) REFERENCES conversations (tenant_id, id)
);
CREATE INDEX inbound_messages_conv_idx ON inbound_messages (tenant_id, conversation_id, received_at);
SELECT mayas_enable_tenant_rls('inbound_messages');
REVOKE UPDATE, DELETE ON inbound_messages FROM mayas_app;

-- Quem respondeu pela caixa de entrada.
ALTER TABLE outbound_messages ADD COLUMN created_by uuid;
CREATE INDEX outbound_messages_recipient_idx ON outbound_messages (tenant_id, recipient, created_at)
    WHERE channel = 'whatsapp';

-- Respostas rápidas (atalho "/" na conversa).
CREATE TABLE quick_replies (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    shortcut    text NOT NULL CHECK (shortcut ~ '^[a-z0-9-]{2,24}$'),
    title       text NOT NULL CHECK (length(title) BETWEEN 2 AND 60),
    body        text NOT NULL CHECK (length(body) BETWEEN 2 AND 1000),
    active      boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX quick_replies_shortcut_idx ON quick_replies (tenant_id, shortcut) WHERE active;
SELECT mayas_enable_tenant_rls('quick_replies');
REVOKE DELETE ON quick_replies FROM mayas_app;
ALTER TABLE tenants ADD COLUMN quick_replies_seeded boolean NOT NULL DEFAULT false;

-- ---- Cashback por item ----

-- Regras do programa: {enabled, default_bp, validity_days, max_use_bp, min_order_cents}.
ALTER TABLE tenants ADD COLUMN cashback_settings jsonb NOT NULL DEFAULT '{}';

-- Percentual próprio do item (pontos-base); NULL = usa o padrão do salão.
ALTER TABLE services ADD COLUMN cashback_bp integer CHECK (cashback_bp BETWEEN 0 AND 10000);
ALTER TABLE products ADD COLUMN cashback_bp integer CHECK (cashback_bp BETWEEN 0 AND 10000);

-- Quanto cada item e a comanda geraram (fotografia do faturamento).
ALTER TABLE order_items ADD COLUMN cashback_cents bigint NOT NULL DEFAULT 0;
ALTER TABLE orders ADD COLUMN cashback_earned_cents bigint NOT NULL DEFAULT 0;
