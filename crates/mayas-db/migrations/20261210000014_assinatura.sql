-- Minha assinatura (CF-04) e inadimplência (CF-05): faturas, dia de
-- vencimento, troca de plano e cancelamento com reembolso proporcional.

ALTER TABLE subscriptions
    ADD COLUMN billing_day     smallint NOT NULL DEFAULT 10 CHECK (billing_day BETWEEN 1 AND 28),
    -- Rebaixamento de plano vale a partir da próxima renovação.
    ADD COLUMN pending_plan    text CHECK (pending_plan IN ('solo', 'equipe', 'salao', 'rede')),
    -- Ajuste (centavos, pode ser negativo) somado à próxima fatura.
    ADD COLUMN adjustment_cents bigint NOT NULL DEFAULT 0,
    ADD COLUMN cancelled_at    timestamptz,
    ADD COLUMN cancel_reason   text,
    ADD COLUMN refund_cents    bigint NOT NULL DEFAULT 0;

-- Assinaturas que já existem: vencimento no dia em que o teste acaba.
UPDATE subscriptions SET billing_day = least(28, extract(day FROM current_period_end)::int);

CREATE TABLE subscription_invoices (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    subscription_id  uuid NOT NULL,
    kind             text NOT NULL CHECK (kind IN ('renewal', 'upgrade', 'reactivation')),
    plan             text NOT NULL CHECK (plan IN ('solo', 'equipe', 'salao', 'rede')),
    period_start     date NOT NULL,
    period_end       date NOT NULL,
    due_on           date NOT NULL,
    amount_cents     bigint NOT NULL CHECK (amount_cents >= 0),
    status           text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'paid', 'void', 'refunded')),
    paid_at          timestamptz,
    method           text CHECK (method IN ('pix', 'card', 'boleto', 'credit')),
    provider_ref     text,
    pay_url          text,
    pix_payload      text,
    refunded_cents   bigint NOT NULL DEFAULT 0,
    -- Avisos já enviados (before, due, late, grace_ending, read_only).
    notices          text[] NOT NULL DEFAULT '{}',
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    CHECK (period_end > period_start),
    CHECK ((status = 'paid' OR status = 'refunded') = (paid_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, subscription_id) REFERENCES subscriptions (tenant_id, id)
);
CREATE INDEX subscription_invoices_idx ON subscription_invoices (tenant_id, status, due_on);
-- Uma fatura de renovação por período.
CREATE UNIQUE INDEX subscription_invoices_period_uq
    ON subscription_invoices (tenant_id, subscription_id, period_start) WHERE kind = 'renewal' AND status <> 'void';
SELECT mayas_enable_tenant_rls('subscription_invoices');
REVOKE DELETE ON subscription_invoices FROM mayas_app;

-- Retorno do gateway de cobrança chega sem salão: acha pela referência.
CREATE TABLE billing_directory (
    provider_ref text PRIMARY KEY,
    tenant_id    uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now()
);
