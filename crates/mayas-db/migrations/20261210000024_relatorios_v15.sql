-- Relatórios V1.5 (RL-07): favoritos por pessoa e envio agendado por e-mail.

CREATE TABLE report_favorites (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    user_id     uuid NOT NULL,
    report      text NOT NULL CHECK (length(report) BETWEEN 2 AND 40),
    name        text NOT NULL CHECK (length(name) BETWEEN 2 AND 60),
    params      jsonb NOT NULL DEFAULT '{}',
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX report_favorites_user_idx ON report_favorites (tenant_id, user_id);
SELECT mayas_enable_tenant_rls('report_favorites');

CREATE TABLE report_schedules (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL,
    report        text NOT NULL CHECK (length(report) BETWEEN 2 AND 40),
    name          text NOT NULL CHECK (length(name) BETWEEN 2 AND 60),
    period        text NOT NULL CHECK (period IN ('last_7', 'last_30', 'this_month', 'last_month', 'last_week')),
    frequency     text NOT NULL CHECK (frequency IN ('weekly', 'monthly')),
    day           integer NOT NULL CHECK (day BETWEEN 0 AND 28),
    hour          integer NOT NULL CHECK (hour BETWEEN 0 AND 23),
    recipients    text[] NOT NULL CHECK (cardinality(recipients) BETWEEN 1 AND 10),
    active        boolean NOT NULL DEFAULT true,
    next_run_at   timestamptz NOT NULL,
    last_sent_at  timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX report_schedules_due_idx ON report_schedules (next_run_at) WHERE active;
SELECT mayas_enable_tenant_rls('report_schedules');
REVOKE DELETE ON report_schedules FROM mayas_app;
