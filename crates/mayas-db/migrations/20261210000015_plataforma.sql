-- Plataforma (PL-02, PL-03): chaves de API, webhooks assinados e
-- exportação total dos dados.

-- Chave de API: age em nome de quem criou, com permissões próprias.
CREATE TABLE api_keys (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    name         text NOT NULL CHECK (name <> '' AND length(name) <= 80),
    preset       text NOT NULL CHECK (preset IN ('read_only', 'booking', 'full')),
    permissions  jsonb NOT NULL,
    -- Começo da chave, para reconhecer na lista (ex.: mk_3f9a1c).
    hint         text NOT NULL,
    created_by   uuid NOT NULL,
    last_used_at timestamptz,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, created_by) REFERENCES users (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('api_keys');
REVOKE DELETE ON api_keys FROM mayas_app;

-- A requisição chega só com a chave: acha o salão pelo hash (global, sem RLS).
CREATE TABLE api_key_directory (
    token_hash bytea PRIMARY KEY,
    tenant_id  uuid NOT NULL,
    key_id     uuid NOT NULL
);

-- Quem agiu por uma chave de API fica no log de auditoria.
ALTER TABLE audit_events
    ADD COLUMN api_key_id uuid DEFAULT nullif(current_setting('app.api_key_id', true), '')::uuid;

CREATE TABLE webhook_endpoints (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    url           text NOT NULL CHECK (url LIKE 'https://%'),
    description   text NOT NULL DEFAULT '',
    secret        text NOT NULL,
    events        text[] NOT NULL CHECK (cardinality(events) > 0),
    active        boolean NOT NULL DEFAULT true,
    -- Desligado sozinho depois de falhas seguidas.
    disabled_reason text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('webhook_endpoints');

CREATE TABLE webhook_deliveries (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    endpoint_id     uuid NOT NULL,
    event           text NOT NULL,
    payload         jsonb NOT NULL,
    status          text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'delivered', 'failed')),
    attempts        int NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    response_code   int,
    response_ms     int,
    last_error      text,
    delivered_at    timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, endpoint_id) REFERENCES webhook_endpoints (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX webhook_deliveries_due_idx ON webhook_deliveries (tenant_id, next_attempt_at) WHERE status = 'pending';
CREATE INDEX webhook_deliveries_endpoint_idx ON webhook_deliveries (tenant_id, endpoint_id, created_at DESC);
SELECT mayas_enable_tenant_rls('webhook_deliveries');

-- Todo evento auditado que algum webhook assina vira entrega pendente, na
-- mesma transação: se a operação desfizer, a entrega some junto.
CREATE FUNCTION mayas_enqueue_webhooks() RETURNS trigger
    LANGUAGE plpgsql
AS $$
BEGIN
    INSERT INTO webhook_deliveries (tenant_id, id, endpoint_id, event, payload)
    SELECT NEW.tenant_id, gen_random_uuid(), e.id, NEW.action,
           jsonb_build_object(
               'id', NEW.id,
               'type', NEW.action,
               'created_at', NEW.occurred_at,
               'entity', jsonb_build_object('type', NEW.entity_type, 'id', NEW.entity_id),
               'data', COALESCE(NEW.after, NEW.before, '{}'::jsonb))
      FROM webhook_endpoints e
     WHERE e.tenant_id = NEW.tenant_id AND e.active AND NEW.action = ANY (e.events);
    RETURN NULL;
END
$$;
CREATE TRIGGER enqueue_webhooks AFTER INSERT ON audit_events
    FOR EACH ROW EXECUTE FUNCTION mayas_enqueue_webhooks();

-- Exportação total (PL-03): histórico de quem baixou e quando.
CREATE TABLE data_exports (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    requested_by uuid NOT NULL,
    size_bytes   bigint NOT NULL,
    tables       int NOT NULL,
    rows         bigint NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, requested_by) REFERENCES users (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('data_exports');
REVOKE UPDATE, DELETE ON data_exports FROM mayas_app;
