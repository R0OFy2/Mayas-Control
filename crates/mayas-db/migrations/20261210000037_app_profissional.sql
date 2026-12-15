-- App Profissional (V2): aparelhos que recebem avisos push e a fila de envio.
CREATE TABLE push_devices (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL,
    platform     text NOT NULL CHECK (platform IN ('android', 'ios', 'web')),
    token        text NOT NULL CHECK (length(token) BETWEEN 8 AND 400),
    label        text NOT NULL DEFAULT '' CHECK (length(label) <= 80),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, token),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('push_devices');
REVOKE DELETE ON push_devices FROM mayas_app;
CREATE INDEX push_devices_user_idx ON push_devices (tenant_id, user_id) WHERE revoked_at IS NULL;

-- Uma linha por aparelho e aviso. O envio sai por rotina, com nova tentativa.
CREATE TABLE push_outbox (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    device_id   uuid NOT NULL,
    user_id     uuid NOT NULL,
    event       text NOT NULL,
    title       text NOT NULL CHECK (length(title) <= 120),
    body        text NOT NULL CHECK (length(body) <= 300),
    link        text,
    status      text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed')),
    attempts    integer NOT NULL DEFAULT 0,
    last_error  text,
    sent_at     timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES push_devices (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('push_outbox');
REVOKE DELETE ON push_outbox FROM mayas_app;
CREATE INDEX push_outbox_pending_idx ON push_outbox (tenant_id, created_at) WHERE status = 'pending';
