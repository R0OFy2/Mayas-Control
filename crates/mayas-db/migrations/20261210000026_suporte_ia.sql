-- Suporte com IA (PL-06): o assistente lê a tela e um resumo da conta e
-- passa para uma pessoa da equipe Mayas em um clique.
CREATE TABLE support_conversations (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    -- bot: só com o assistente; waiting: pediu uma pessoa; staff: equipe respondeu;
    -- closed: encerrada.
    status          text NOT NULL DEFAULT 'bot' CHECK (status IN ('bot', 'waiting', 'staff', 'closed')),
    page            text NOT NULL DEFAULT '' CHECK (length(page) <= 300),
    -- Resumo da conta visto pelo assistente (sem dados de clientes).
    context         jsonb NOT NULL DEFAULT '{}',
    handed_off_at   timestamptz,
    staff_id        uuid,
    closed_at       timestamptz,
    last_message_at timestamptz NOT NULL DEFAULT now(),
    -- A equipe respondeu e a pessoa ainda não viu.
    unread_user     boolean NOT NULL DEFAULT false,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id),
    CHECK ((status IN ('waiting', 'staff')) <= (handed_off_at IS NOT NULL))
);
CREATE INDEX support_conversations_user_idx ON support_conversations (tenant_id, user_id, last_message_at DESC);
CREATE INDEX support_conversations_queue_idx ON support_conversations (status, handed_off_at) WHERE status IN ('waiting', 'staff');
SELECT mayas_enable_tenant_rls('support_conversations');
REVOKE DELETE ON support_conversations FROM mayas_app;

CREATE TABLE support_messages (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    conversation_id uuid NOT NULL,
    author          text NOT NULL CHECK (author IN ('user', 'assistant', 'staff', 'system')),
    staff_id        uuid,
    staff_name      text,
    body            text NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    -- Links sugeridos pelo assistente: [{"label": "...", "href": "/..."}].
    links           jsonb NOT NULL DEFAULT '[]',
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, conversation_id) REFERENCES support_conversations (tenant_id, id),
    CHECK ((author = 'staff') = (staff_id IS NOT NULL))
);
CREATE INDEX support_messages_idx ON support_messages (tenant_id, conversation_id, created_at);
SELECT mayas_enable_tenant_rls('support_messages');
REVOKE UPDATE, DELETE ON support_messages FROM mayas_app;
