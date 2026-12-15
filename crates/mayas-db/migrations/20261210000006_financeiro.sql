-- Financeiro e caixa (FN-01 a FN-07): lançamentos manuais com recorrência,
-- vales, transferências, sessões de caixa com fechamento cego e cobranças Pix.

-- Regras do financeiro (FN-06); ver mayas_domain::finance::FinanceRules.
ALTER TABLE tenants ADD COLUMN finance_settings jsonb NOT NULL DEFAULT '{}';
-- Chave Pix do salão usada pelo provedor simulado e exibida no QR.
ALTER TABLE tenants ADD COLUMN pix_key text;

-- ---- Caixa por operador (FN-04, FN-05) ----

CREATE TABLE cash_sessions (
    tenant_id      uuid NOT NULL REFERENCES tenants (id),
    id             uuid PRIMARY KEY,
    unit_id        uuid NOT NULL,
    account_id     uuid NOT NULL,
    operator_id    uuid NOT NULL,
    status         text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    opened_at      timestamptz NOT NULL DEFAULT now(),
    opening_cents  bigint NOT NULL DEFAULT 0 CHECK (opening_cents >= 0),
    closed_at      timestamptz,
    closed_by      uuid,
    -- [{"key": "<method_id>|cash", "expected_cents": .., "counted_cents": .., "diff_cents": ..}]
    lines          jsonb NOT NULL DEFAULT '[]',
    diff_cents     bigint NOT NULL DEFAULT 0,
    notes          text NOT NULL DEFAULT '',
    checked_at     timestamptz,
    checked_by     uuid,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    version        bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK ((status = 'closed') = (closed_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id),
    FOREIGN KEY (tenant_id, operator_id) REFERENCES users (tenant_id, id)
);
-- Um caixa aberto por operador.
CREATE UNIQUE INDEX cash_sessions_open_uq ON cash_sessions (tenant_id, operator_id) WHERE status = 'open';
CREATE INDEX cash_sessions_opened_idx ON cash_sessions (tenant_id, opened_at DESC);
SELECT mayas_enable_tenant_rls('cash_sessions');

-- ---- Lançamentos (FN-01, FN-03) ----

ALTER TABLE transactions
    ADD COLUMN kind text NOT NULL DEFAULT 'entry'
        CHECK (kind IN ('sale', 'entry', 'advance', 'transfer', 'supply', 'bleed', 'adjust')),
    ADD COLUMN counterparty text NOT NULL DEFAULT '',
    ADD COLUMN notes text NOT NULL DEFAULT '',
    ADD COLUMN document text NOT NULL DEFAULT '',
    ADD COLUMN recurrence_id uuid,
    ADD COLUMN transfer_id uuid,
    ADD COLUMN cash_session_id uuid,
    ADD COLUMN checked_at timestamptz,
    ADD COLUMN checked_by uuid,
    ADD FOREIGN KEY (tenant_id, cash_session_id) REFERENCES cash_sessions (tenant_id, id);
UPDATE transactions SET kind = 'sale' WHERE order_id IS NOT NULL;
CREATE INDEX transactions_session_idx ON transactions (tenant_id, cash_session_id);
CREATE INDEX transactions_recurrence_idx ON transactions (tenant_id, recurrence_id);
CREATE INDEX transactions_competence_idx ON transactions (tenant_id, competence_on);

-- ---- Pix com QR dinâmico (FN-07) ----

CREATE TABLE pix_charges (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    txid          text NOT NULL,
    order_id      uuid,
    method_id     uuid NOT NULL,
    amount_cents  bigint NOT NULL CHECK (amount_cents > 0),
    status        text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'paid', 'expired', 'used')),
    payload       text NOT NULL,
    provider      text NOT NULL,
    expires_at    timestamptz NOT NULL,
    paid_at       timestamptz,
    end_to_end_id text,
    payer_name    text,
    created_by    uuid,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, method_id) REFERENCES payment_methods (tenant_id, id)
);
CREATE INDEX pix_charges_order_idx ON pix_charges (tenant_id, order_id);
SELECT mayas_enable_tenant_rls('pix_charges');

-- O webhook do banco chega sem sessão: o diretório global aponta o txid ao salão.
CREATE TABLE pix_directory (
    txid       text PRIMARY KEY,
    tenant_id  uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE order_payments ADD COLUMN pix_charge_id uuid;
ALTER TABLE order_payments ADD FOREIGN KEY (tenant_id, pix_charge_id) REFERENCES pix_charges (tenant_id, id);
