-- Repasse de comissões por Pix em lote (CO-07).

-- Chave Pix de cada profissional. Fica fora de `professionals` para não
-- espalhar dado de pagamento pelas consultas da equipe.
CREATE TABLE professional_pix_keys (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid NOT NULL DEFAULT gen_random_uuid(),
    professional_id  uuid NOT NULL,
    key_type         text NOT NULL CHECK (key_type IN ('cpf', 'cnpj', 'email', 'phone', 'random')),
    key              text NOT NULL CHECK (length(key) BETWEEN 3 AND 77),
    holder_name      text NOT NULL DEFAULT '' CHECK (length(holder_name) <= 120),
    updated_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    PRIMARY KEY (tenant_id, professional_id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('professional_pix_keys');

CREATE TABLE payout_batches (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    number       integer NOT NULL,
    account_id   uuid NOT NULL,
    total_cents  bigint NOT NULL CHECK (total_cents > 0),
    items        integer NOT NULL CHECK (items > 0),
    provider     text NOT NULL,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('payout_batches');
REVOKE UPDATE, DELETE ON payout_batches FROM mayas_app;

CREATE TABLE payouts (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    batch_id         uuid NOT NULL,
    closing_id       uuid NOT NULL,
    professional_id  uuid NOT NULL,
    -- Cópia da chave usada: trocar a chave depois não muda o histórico.
    key_type         text NOT NULL,
    key              text NOT NULL,
    amount_cents     bigint NOT NULL CHECK (amount_cents > 0),
    status           text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed')),
    provider_id      text,
    end_to_end_id    text,
    error            text,
    attempts         integer NOT NULL DEFAULT 0,
    sent_at          timestamptz,
    transaction_id   uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, batch_id) REFERENCES payout_batches (tenant_id, id),
    FOREIGN KEY (tenant_id, closing_id) REFERENCES commission_closings (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
-- Trava contra Pix em dobro: um fechamento só tem um repasse vivo.
CREATE UNIQUE INDEX payouts_live_key ON payouts (tenant_id, closing_id) WHERE status <> 'failed';
CREATE INDEX payouts_pending_idx ON payouts (tenant_id) WHERE status = 'pending';
CREATE INDEX payouts_batch_idx ON payouts (tenant_id, batch_id);
SELECT mayas_enable_tenant_rls('payouts');
REVOKE DELETE ON payouts FROM mayas_app;
