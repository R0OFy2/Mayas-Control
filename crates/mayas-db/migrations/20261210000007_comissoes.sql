-- Comissões (CO-02 a CO-06): regras por profissional, bonificações e
-- descontos avulsos, fechamento em lote com vales e recibo assinado.

-- Regras próprias da profissional (sobrescrevem as do salão campo a campo).
ALTER TABLE professionals ADD COLUMN commission_settings jsonb NOT NULL DEFAULT '{}';

-- Lançamentos avulsos não têm comanda.
ALTER TABLE commission_entries ALTER COLUMN order_id DROP NOT NULL;
ALTER TABLE commission_entries DROP CONSTRAINT commission_entries_kind_check;
ALTER TABLE commission_entries ADD CONSTRAINT commission_entries_kind_check
    CHECK (kind IN ('service', 'product', 'assistant', 'tip', 'bonus', 'deduction'));
ALTER TABLE commission_entries
    ADD COLUMN closing_id uuid,
    ADD COLUMN notes      text NOT NULL DEFAULT '',
    ADD COLUMN created_by uuid,
    ADD CONSTRAINT commission_entries_order_or_manual
        CHECK (order_id IS NOT NULL OR kind IN ('bonus', 'deduction'));

CREATE TABLE commission_closings (
    tenant_id          uuid NOT NULL REFERENCES tenants (id),
    id                 uuid PRIMARY KEY,
    number             integer NOT NULL,
    professional_id    uuid NOT NULL,
    period_from        date NOT NULL,
    period_to          date NOT NULL,
    status             text NOT NULL DEFAULT 'closed' CHECK (status IN ('closed', 'paid', 'cancelled')),
    commissions_cents  bigint NOT NULL,
    bonus_cents        bigint NOT NULL DEFAULT 0,
    deduction_cents    bigint NOT NULL DEFAULT 0,
    advances_cents     bigint NOT NULL DEFAULT 0,
    total_cents        bigint NOT NULL,
    -- Regras usadas, para o recibo mostrar o que valia no fechamento.
    rules              jsonb NOT NULL DEFAULT '{}',
    paid_on            date,
    paid_by            uuid,
    account_id         uuid,
    transaction_id     uuid,
    cancel_reason      text,
    -- Recibo assinado (CO-06): nome digitado, traço, de onde e o hash do conteúdo.
    signed_at          timestamptz,
    signed_name        text,
    signed_ip          text,
    signed_agent       text,
    signature_svg      text,
    content_hash       text,
    created_by         uuid,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    version            bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    CHECK (period_from <= period_to),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id)
);
-- Dois cliques não fecham o mesmo lançamento duas vezes: o fechamento só
-- prende lançamentos ainda pendentes (ver repo::commissions::take_lines).
CREATE INDEX commission_closings_pro_idx ON commission_closings (tenant_id, professional_id, period_to DESC);
SELECT mayas_enable_tenant_rls('commission_closings');
REVOKE DELETE ON commission_closings FROM mayas_app;

ALTER TABLE commission_entries
    ADD CONSTRAINT commission_entries_closing_fk
        FOREIGN KEY (tenant_id, closing_id) REFERENCES commission_closings (tenant_id, id);
CREATE INDEX commission_entries_closing_idx ON commission_entries (tenant_id, closing_id);

-- Vales descontados e o pagamento ficam ligados ao fechamento.
ALTER TABLE transactions
    ADD COLUMN commission_closing_id uuid,
    ADD CONSTRAINT transactions_closing_fk
        FOREIGN KEY (tenant_id, commission_closing_id) REFERENCES commission_closings (tenant_id, id);
CREATE INDEX transactions_closing_idx ON transactions (tenant_id, commission_closing_id);
