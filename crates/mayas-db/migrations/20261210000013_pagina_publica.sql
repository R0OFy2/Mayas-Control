-- Marketing 4/4 (MK-01 a MK-03, FN-12): página pública do salão, reserva
-- online com sinal por Pix ou cartão; sinal pago vira crédito da cliente.

ALTER TABLE tenants
    ADD COLUMN public_page      jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN booking_settings jsonb NOT NULL DEFAULT '{}';

-- Sinal (ou pagamento inteiro) de uma reserva online.
CREATE TABLE online_deposits (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    appointment_id  uuid NOT NULL,
    client_id       uuid NOT NULL,
    method          text NOT NULL CHECK (method IN ('pix', 'card')),
    amount_cents    bigint NOT NULL CHECK (amount_cents > 0),
    status          text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'paid', 'expired')),
    pix_charge_id   uuid,
    provider        text NOT NULL,
    provider_ref    text,
    checkout_url    text,
    expires_at      timestamptz NOT NULL,
    paid_at         timestamptz,
    ledger_id       uuid,
    transaction_id  uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, appointment_id) REFERENCES appointments (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, pix_charge_id) REFERENCES pix_charges (tenant_id, id)
);
CREATE INDEX online_deposits_appt_idx ON online_deposits (tenant_id, appointment_id);
CREATE INDEX online_deposits_pending_idx ON online_deposits (expires_at) WHERE status = 'pending';
SELECT mayas_enable_tenant_rls('online_deposits');
