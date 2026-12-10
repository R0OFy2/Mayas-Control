-- Planos de assinatura recorrente para clientes (PC-04): ex. escova semanal.

CREATE TABLE membership_plans (
    tenant_id            uuid NOT NULL REFERENCES tenants (id),
    id                   uuid PRIMARY KEY,
    name                 text NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    description          text NOT NULL DEFAULT '',
    price_cents          bigint NOT NULL CHECK (price_cents > 0),
    -- [{service_id, qty}] por ciclo mensal.
    items                jsonb NOT NULL DEFAULT '[]',
    service_discount_bp  integer NOT NULL DEFAULT 0 CHECK (service_discount_bp BETWEEN 0 AND 5000),
    product_discount_bp  integer NOT NULL DEFAULT 0 CHECK (product_discount_bp BETWEEN 0 AND 5000),
    active               boolean NOT NULL DEFAULT true,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    version              bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('membership_plans');

CREATE TABLE memberships (
    tenant_id             uuid NOT NULL REFERENCES tenants (id),
    id                    uuid PRIMARY KEY,
    client_id             uuid NOT NULL,
    plan_id               uuid NOT NULL,
    -- Retrato do plano na adesão: mudar o plano não muda quem já assinou.
    name                  text NOT NULL,
    price_cents           bigint NOT NULL CHECK (price_cents > 0),
    items                 jsonb NOT NULL,
    service_discount_bp   integer NOT NULL DEFAULT 0,
    product_discount_bp   integer NOT NULL DEFAULT 0,
    status                text NOT NULL DEFAULT 'pending'
                          CHECK (status IN ('pending', 'active', 'past_due', 'cancelled')),
    method                text NOT NULL CHECK (method IN ('pix', 'card')),
    card_token            text,
    card_last4            text,
    anchor_day            integer NOT NULL CHECK (anchor_day BETWEEN 1 AND 31),
    period_from           date,
    period_to             date,
    cancel_at_period_end  boolean NOT NULL DEFAULT false,
    cancelled_at          timestamptz,
    cancel_reason         text,
    seller_id             uuid,
    created_by            uuid,
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    version               bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, plan_id) REFERENCES membership_plans (tenant_id, id)
);
CREATE INDEX memberships_client_idx ON memberships (tenant_id, client_id);
-- Uma assinatura viva por cliente e plano.
CREATE UNIQUE INDEX memberships_live_uq ON memberships (tenant_id, client_id, plan_id)
    WHERE status <> 'cancelled';
SELECT mayas_enable_tenant_rls('memberships');
REVOKE DELETE ON memberships FROM mayas_app;

CREATE TABLE membership_invoices (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    membership_id    uuid NOT NULL,
    period_from      date NOT NULL,
    period_to        date NOT NULL,
    amount_cents     bigint NOT NULL CHECK (amount_cents > 0),
    method           text NOT NULL CHECK (method IN ('pix', 'card')),
    status           text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'paid', 'void')),
    attempts         integer NOT NULL DEFAULT 0,
    next_attempt_at  timestamptz,
    last_error       text,
    pix_charge_id    uuid,
    provider_ref     text,
    paid_at          timestamptz,
    transaction_id   uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, membership_id, period_from),
    FOREIGN KEY (tenant_id, membership_id) REFERENCES memberships (tenant_id, id),
    FOREIGN KEY (tenant_id, pix_charge_id) REFERENCES pix_charges (tenant_id, id)
);
CREATE INDEX membership_invoices_due_idx ON membership_invoices (next_attempt_at) WHERE status = 'pending';
SELECT mayas_enable_tenant_rls('membership_invoices');
REVOKE DELETE ON membership_invoices FROM mayas_app;

-- Uso das sessões incluídas, ligado à linha da comanda (some se a linha sair).
CREATE TABLE membership_uses (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    membership_id   uuid NOT NULL,
    order_item_id   uuid NOT NULL,
    service_id      uuid NOT NULL,
    period_from     date NOT NULL,
    qty             integer NOT NULL CHECK (qty > 0),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, order_item_id),
    FOREIGN KEY (tenant_id, membership_id) REFERENCES memberships (tenant_id, id),
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX membership_uses_idx ON membership_uses (tenant_id, membership_id, period_from);
SELECT mayas_enable_tenant_rls('membership_uses');
