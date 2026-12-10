-- Sincronização do modo offline (seção 4.3): cada operação que o aparelho
-- manda é registrada uma vez (idempotência) com o resultado. Só inserção.
CREATE TABLE sync_ops (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    device_id   uuid NOT NULL,
    user_id     uuid NOT NULL,
    hlc         text NOT NULL CHECK (length(hlc) BETWEEN 1 AND 60),
    kind        text NOT NULL CHECK (kind IN ('quick_sale', 'appointment_create', 'appointment_status')),
    entity_id   uuid,
    label       text NOT NULL DEFAULT '' CHECK (length(label) <= 200),
    outcome     text NOT NULL CHECK (outcome IN ('applied', 'duplicate', 'conflict', 'rejected')),
    message     text NOT NULL DEFAULT '' CHECK (length(message) <= 500),
    received_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('sync_ops');
REVOKE UPDATE, DELETE ON sync_ops FROM mayas_app;
CREATE INDEX sync_ops_hlc_idx ON sync_ops (tenant_id, hlc);
CREATE INDEX sync_ops_problem_idx ON sync_ops (tenant_id, received_at DESC) WHERE outcome IN ('conflict', 'rejected');
