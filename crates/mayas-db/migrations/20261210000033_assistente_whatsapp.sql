-- Assistente de agendamento no WhatsApp (MK-12).

ALTER TABLE tenants ADD COLUMN assistant_settings jsonb NOT NULL DEFAULT '{}';

-- Passo da conversa com o assistente, um por conversa.
CREATE TABLE assistant_sessions (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    conversation_id  uuid NOT NULL,
    state            jsonb NOT NULL DEFAULT '{"step":"idle"}',
    -- A equipe assumiu: o assistente fica quieto até devolverem.
    paused           boolean NOT NULL DEFAULT false,
    paused_reason    text,
    misses           integer NOT NULL DEFAULT 0,
    handled          integer NOT NULL DEFAULT 0,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, conversation_id),
    FOREIGN KEY (tenant_id, conversation_id) REFERENCES conversations (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('assistant_sessions');
REVOKE DELETE ON assistant_sessions FROM mayas_app;
