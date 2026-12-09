-- Comandas (CM-01 a CM-05, CM-07, CM-08) e a base que o faturamento grava
-- numa única transação: financeiro (contas, formas de pagamento,
-- categorias, transações), comissões e movimentos de estoque.

-- ---- Financeiro: cadastros (FN-02) ----

CREATE TABLE finance_accounts (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    unit_id       uuid,
    name          text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    kind          text NOT NULL CHECK (kind IN ('cash', 'bank', 'acquirer', 'other')),
    opening_cents bigint NOT NULL DEFAULT 0,
    active        boolean NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    deleted_at    timestamptz,
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('finance_accounts');

CREATE TABLE payment_methods (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    name             text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 60),
    kind             text NOT NULL CHECK (kind IN ('cash', 'pix', 'debit', 'credit', 'voucher', 'transfer', 'exchange', 'other')),
    -- Faixas de taxa por parcelas: [[1, 320], [2, 450], [7, 590]] (pontos-base).
    fees             jsonb NOT NULL DEFAULT '[]',
    settle_days      integer NOT NULL DEFAULT 0 CHECK (settle_days BETWEEN 0 AND 120),
    max_installments integer NOT NULL DEFAULT 1 CHECK (max_installments BETWEEN 1 AND 24),
    -- Baixa automática no vencimento (sem conferência manual).
    auto_settle      boolean NOT NULL DEFAULT true,
    account_id       uuid,
    active           boolean NOT NULL DEFAULT true,
    sort_order       integer NOT NULL DEFAULT 0,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    deleted_at       timestamptz,
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('payment_methods');

CREATE TABLE finance_categories (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    direction   text NOT NULL CHECK (direction IN ('in', 'out')),
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    parent_id   uuid,
    -- Categorias que o sistema usa sozinho (vendas, gorjetas, comissões...).
    system_key  text,
    active      boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, parent_id) REFERENCES finance_categories (tenant_id, id)
);
CREATE UNIQUE INDEX finance_categories_key_uq ON finance_categories (tenant_id, system_key) WHERE system_key IS NOT NULL;
SELECT mayas_enable_tenant_rls('finance_categories');

-- ---- Comandas ----

-- Regras de comissão do salão (o módulo de Comissões amplia).
ALTER TABLE tenants ADD COLUMN commission_settings jsonb NOT NULL DEFAULT '{"assistant_bp": 1000}';

-- Numeração sequencial por unidade (CM-07): incremento travado na linha.
CREATE TABLE unit_counters (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    unit_id     uuid NOT NULL,
    kind        text NOT NULL,
    next_value  bigint NOT NULL DEFAULT 1,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, unit_id, kind),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('unit_counters');

CREATE TABLE orders (
    tenant_id               uuid NOT NULL REFERENCES tenants (id),
    id                      uuid PRIMARY KEY,
    unit_id                 uuid NOT NULL,
    number                  bigint NOT NULL,
    client_id               uuid,
    status                  text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'billed', 'cancelled')),
    notes                   text NOT NULL DEFAULT '',
    discount_cents          bigint NOT NULL DEFAULT 0 CHECK (discount_cents >= 0),
    -- Calculados ao faturar (fotografia do fechamento).
    subtotal_cents          bigint NOT NULL DEFAULT 0,
    item_discount_cents     bigint NOT NULL DEFAULT 0,
    courtesy_cents          bigint NOT NULL DEFAULT 0,
    total_cents             bigint NOT NULL DEFAULT 0,
    tip_cents               bigint NOT NULL DEFAULT 0 CHECK (tip_cents >= 0),
    change_cents            bigint NOT NULL DEFAULT 0,
    debt_cents              bigint NOT NULL DEFAULT 0,
    opened_by               uuid,
    billed_at               timestamptz,
    billed_by               uuid,
    cancelled_at            timestamptz,
    cancel_reason           text,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now(),
    version                 bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, unit_id, number),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX orders_status_idx ON orders (tenant_id, status, created_at DESC);
CREATE INDEX orders_client_idx ON orders (tenant_id, client_id, billed_at DESC);
SELECT mayas_enable_tenant_rls('orders');

ALTER TABLE appointments
    ADD CONSTRAINT appointments_order_fk FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id);

ALTER TABLE appointment_items ADD CONSTRAINT appointment_items_tenant_id_uq UNIQUE (tenant_id, id);

CREATE TABLE order_items (
    tenant_id               uuid NOT NULL REFERENCES tenants (id),
    id                      uuid PRIMARY KEY,
    order_id                uuid NOT NULL,
    kind                    text NOT NULL CHECK (kind IN ('service', 'product')),
    service_id              uuid,
    product_id              uuid,
    description             text NOT NULL,
    professional_id         uuid,
    assistant_id            uuid,
    qty_milli               bigint NOT NULL DEFAULT 1000 CHECK (qty_milli > 0),
    unit_price_cents        bigint NOT NULL CHECK (unit_price_cents >= 0),
    discount_cents          bigint NOT NULL DEFAULT 0 CHECK (discount_cents >= 0),
    courtesy                boolean NOT NULL DEFAULT false,
    appointment_item_id     uuid,
    sort_order              integer NOT NULL DEFAULT 0,
    -- Fotografia do faturamento.
    general_discount_cents  bigint NOT NULL DEFAULT 0,
    net_cents               bigint NOT NULL DEFAULT 0,
    cost_cents              bigint NOT NULL DEFAULT 0,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now(),
    version                 bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK ((kind = 'service') = (service_id IS NOT NULL)),
    CHECK ((kind = 'product') = (product_id IS NOT NULL)),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, assistant_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, appointment_item_id) REFERENCES appointment_items (tenant_id, id)
);
CREATE INDEX order_items_order_idx ON order_items (tenant_id, order_id, sort_order);
SELECT mayas_enable_tenant_rls('order_items');

-- Gorjeta por profissional (CM-04): fora da base de comissão.
CREATE TABLE order_tips (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    order_id         uuid NOT NULL,
    professional_id  uuid NOT NULL,
    amount_cents     bigint NOT NULL CHECK (amount_cents > 0),
    PRIMARY KEY (tenant_id, order_id, professional_id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('order_tips');

-- Pagamentos do fechamento (CM-02, CM-03). `kind` diz de onde veio o valor.
CREATE TABLE order_payments (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    order_id      uuid NOT NULL,
    kind          text NOT NULL CHECK (kind IN ('method', 'credit', 'cashback', 'debt', 'package', 'coupon')),
    method_id     uuid,
    amount_cents  bigint NOT NULL CHECK (amount_cents > 0),
    installments  integer NOT NULL DEFAULT 1 CHECK (installments BETWEEN 1 AND 24),
    fee_cents     bigint NOT NULL DEFAULT 0,
    payer_name    text,
    -- Preenchido quando a comanda é reaberta (o pagamento deixa de valer).
    voided_at     timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK ((kind = 'method') = (method_id IS NOT NULL)),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, method_id) REFERENCES payment_methods (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('order_payments');
REVOKE DELETE ON order_payments FROM mayas_app;

-- ---- Transações (FN-01): bruto, taxa, líquido, vencimento, competência ----

CREATE TABLE transactions (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    unit_id          uuid NOT NULL,
    direction        text NOT NULL CHECK (direction IN ('in', 'out')),
    status           text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'settled', 'cancelled')),
    description      text NOT NULL,
    category_id      uuid,
    account_id       uuid,
    method_id        uuid,
    gross_cents      bigint NOT NULL CHECK (gross_cents > 0),
    fee_cents        bigint NOT NULL DEFAULT 0 CHECK (fee_cents >= 0),
    net_cents        bigint NOT NULL,
    due_on           date NOT NULL,
    competence_on    date NOT NULL,
    settled_on       date,
    order_id         uuid,
    payment_id       uuid,
    installment      integer NOT NULL DEFAULT 1,
    installments     integer NOT NULL DEFAULT 1,
    client_id        uuid,
    professional_id  uuid,
    reversal_of      uuid,
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (net_cents = gross_cents - fee_cents),
    CHECK ((status = 'settled') = (settled_on IS NOT NULL)),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, category_id) REFERENCES finance_categories (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id),
    FOREIGN KEY (tenant_id, method_id) REFERENCES payment_methods (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, payment_id) REFERENCES order_payments (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX transactions_due_idx ON transactions (tenant_id, status, due_on);
CREATE INDEX transactions_order_idx ON transactions (tenant_id, order_id);
SELECT mayas_enable_tenant_rls('transactions');
REVOKE DELETE ON transactions FROM mayas_app;

-- ---- Comissões (CO-03): um lançamento por item, auxiliar e gorjeta ----

CREATE TABLE commission_entries (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    professional_id  uuid NOT NULL,
    order_id         uuid NOT NULL,
    order_item_id    uuid,
    kind             text NOT NULL CHECK (kind IN ('service', 'product', 'assistant', 'tip')),
    base_cents       bigint NOT NULL,
    rate_bp          integer NOT NULL DEFAULT 0,
    amount_cents     bigint NOT NULL,
    status           text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'closed', 'paid', 'reversed')),
    competence_on    date NOT NULL,
    -- Explicação legível do cálculo (CO-04).
    detail           jsonb NOT NULL DEFAULT '{}',
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id)
);
CREATE INDEX commission_entries_pro_idx ON commission_entries (tenant_id, professional_id, status, competence_on);
SELECT mayas_enable_tenant_rls('commission_entries');
REVOKE DELETE ON commission_entries FROM mayas_app;

-- ---- Estoque (ES-01): movimentos com origem e saldo por unidade ----

CREATE TABLE stock_movements (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    unit_id          uuid NOT NULL,
    product_id       uuid NOT NULL,
    qty_milli        bigint NOT NULL CHECK (qty_milli <> 0),
    reason           text NOT NULL CHECK (reason IN ('sale', 'consumption', 'purchase', 'adjust', 'reversal', 'transfer', 'loss', 'internal_sale')),
    unit_cost_cents  bigint NOT NULL DEFAULT 0,
    order_id         uuid,
    order_item_id    uuid,
    professional_id  uuid,
    notes            text NOT NULL DEFAULT '',
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id)
);
CREATE INDEX stock_movements_product_idx ON stock_movements (tenant_id, product_id, created_at DESC);
SELECT mayas_enable_tenant_rls('stock_movements');
REVOKE UPDATE, DELETE ON stock_movements FROM mayas_app;

-- Saldo de leitura rápida, atualizado na mesma transação do movimento.
CREATE TABLE stock_balances (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    unit_id     uuid NOT NULL,
    product_id  uuid NOT NULL,
    qty_milli   bigint NOT NULL DEFAULT 0,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, unit_id, product_id),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('stock_balances');

-- Visitas reais para o painel do cliente (CL-02).
CREATE OR REPLACE VIEW client_visits WITH (security_invoker = true) AS
    SELECT o.tenant_id, o.client_id, i.professional_id, o.id AS order_id, o.billed_at AS visited_at,
           sum(i.net_cents)::bigint AS amount_cents
    FROM orders o JOIN order_items i ON i.order_id = o.id
    WHERE o.status = 'billed' AND o.client_id IS NOT NULL
    GROUP BY o.tenant_id, o.client_id, i.professional_id, o.id, o.billed_at;

-- Cadastros financeiros iniciais de um salão (chamado no cadastro e aqui
-- para os salões que já existem).
CREATE FUNCTION mayas_seed_finance(t uuid) RETURNS void
    LANGUAGE plpgsql
AS $$
DECLARE
    caixa uuid := gen_random_uuid();
    banco uuid := gen_random_uuid();
BEGIN
    PERFORM set_config('app.tenant_id', t::text, true);
    IF EXISTS (SELECT 1 FROM payment_methods WHERE tenant_id = t) THEN
        RETURN;
    END IF;
    INSERT INTO finance_accounts (tenant_id, id, name, kind) VALUES
        (t, caixa, 'Caixa do salão', 'cash'),
        (t, banco, 'Conta bancária', 'bank');
    INSERT INTO payment_methods (tenant_id, id, name, kind, fees, settle_days, max_installments, account_id, sort_order) VALUES
        (t, gen_random_uuid(), 'Dinheiro', 'cash', '[]', 0, 1, caixa, 1),
        (t, gen_random_uuid(), 'Pix', 'pix', '[]', 0, 1, banco, 2),
        (t, gen_random_uuid(), 'Cartão de débito', 'debit', '[[1, 150]]', 1, 1, banco, 3),
        (t, gen_random_uuid(), 'Cartão de crédito', 'credit', '[[1, 320], [2, 450], [7, 590]]', 30, 12, banco, 4);
    INSERT INTO finance_categories (tenant_id, id, direction, name, system_key) VALUES
        (t, gen_random_uuid(), 'in', 'Vendas (comandas)', 'sales'),
        (t, gen_random_uuid(), 'in', 'Gorjetas', 'tips'),
        (t, gen_random_uuid(), 'in', 'Outras receitas', NULL),
        (t, gen_random_uuid(), 'out', 'Comissões', 'commissions'),
        (t, gen_random_uuid(), 'out', 'Compras de estoque', 'purchases'),
        (t, gen_random_uuid(), 'out', 'Aluguel', NULL),
        (t, gen_random_uuid(), 'out', 'Contas (água, luz, internet)', NULL),
        (t, gen_random_uuid(), 'out', 'Vales e adiantamentos', 'advances'),
        (t, gen_random_uuid(), 'out', 'Despesas gerais', NULL);
END
$$;

DO $$
DECLARE r record;
BEGIN
    FOR r IN SELECT tenant_id FROM tenant_directory LOOP
        PERFORM mayas_seed_finance(r.tenant_id);
    END LOOP;
END
$$;
