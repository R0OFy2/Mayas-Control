-- Fidelidade por pontos e níveis e indicação premiada (MK-11).

ALTER TABLE tenants ADD COLUMN loyalty_settings jsonb NOT NULL DEFAULT '{}';

-- Código do link de indicação da cliente (criado na primeira vez que é pedido).
ALTER TABLE clients ADD COLUMN referral_code text CHECK (referral_code ~ '^[A-Z0-9]{6,12}$');
CREATE UNIQUE INDEX clients_referral_code_uq ON clients (tenant_id, referral_code) WHERE referral_code IS NOT NULL;

-- Prêmios para trocar pontos.
CREATE TABLE loyalty_rewards (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    points        integer NOT NULL CHECK (points BETWEEN 1 AND 1000000),
    -- Valor que vira crédito da cliente na troca (0 = brinde entregue no salão).
    credit_cents  bigint NOT NULL DEFAULT 0 CHECK (credit_cents BETWEEN 0 AND 10000000),
    active        boolean NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('loyalty_rewards');
REVOKE DELETE ON loyalty_rewards FROM mayas_app;

-- Indicações: cada cliente só pode ter sido indicada uma vez.
CREATE TABLE referrals (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    referrer_id      uuid NOT NULL,
    referred_id      uuid NOT NULL,
    origin           text NOT NULL CHECK (origin IN ('link', 'manual')),
    status           text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'rewarded', 'cancelled')),
    order_id         uuid,
    referrer_points  integer NOT NULL DEFAULT 0,
    referred_points  integer NOT NULL DEFAULT 0,
    rewarded_at      timestamptz,
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    CHECK (referrer_id <> referred_id),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, referred_id),
    FOREIGN KEY (tenant_id, referrer_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, referred_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX referrals_referrer_idx ON referrals (tenant_id, referrer_id);
SELECT mayas_enable_tenant_rls('referrals');
REVOKE DELETE ON referrals FROM mayas_app;

-- Extrato de pontos (só inserções; estorno é um lançamento negativo).
CREATE TABLE loyalty_points (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    client_id    uuid NOT NULL,
    kind         text NOT NULL CHECK (kind IN ('earn', 'redeem', 'referral', 'adjust', 'reversal')),
    points       integer NOT NULL CHECK (points <> 0),
    expires_on   date,
    order_id     uuid,
    reward_id    uuid,
    referral_id  uuid,
    reason       text NOT NULL DEFAULT '' CHECK (length(reason) <= 200),
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, reward_id) REFERENCES loyalty_rewards (tenant_id, id),
    FOREIGN KEY (tenant_id, referral_id) REFERENCES referrals (tenant_id, id)
);
CREATE INDEX loyalty_points_client_idx ON loyalty_points (tenant_id, client_id, created_at);
CREATE INDEX loyalty_points_order_idx ON loyalty_points (tenant_id, order_id) WHERE order_id IS NOT NULL;
SELECT mayas_enable_tenant_rls('loyalty_points');
REVOKE UPDATE, DELETE ON loyalty_points FROM mayas_app;
