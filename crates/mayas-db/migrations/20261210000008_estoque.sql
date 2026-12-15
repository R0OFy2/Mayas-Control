-- Estoque e compras (ES-01, ES-04): fornecedores, compras com frete,
-- despesas, desconto, lote e validade, contas a pagar e custo médio.

CREATE TABLE suppliers (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    document    text,
    phone       text,
    email       text,
    contact     text NOT NULL DEFAULT '',
    notes       text NOT NULL DEFAULT '',
    active      boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX suppliers_document_uq ON suppliers (tenant_id, document)
    WHERE deleted_at IS NULL AND document IS NOT NULL;
SELECT mayas_enable_tenant_rls('suppliers');

CREATE TABLE purchases (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    number          integer NOT NULL,
    unit_id         uuid NOT NULL,
    supplier_id     uuid,
    -- Número da nota ou do pedido.
    document        text NOT NULL DEFAULT '',
    issued_on       date NOT NULL,
    status          text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'received', 'cancelled')),
    items_cents     bigint NOT NULL DEFAULT 0,
    freight_cents   bigint NOT NULL DEFAULT 0 CHECK (freight_cents >= 0),
    other_cents     bigint NOT NULL DEFAULT 0 CHECK (other_cents >= 0),
    discount_cents  bigint NOT NULL DEFAULT 0 CHECK (discount_cents >= 0),
    total_cents     bigint NOT NULL DEFAULT 0,
    -- Atualiza o custo do produto pelo custo médio ao receber.
    update_cost     boolean NOT NULL DEFAULT true,
    notes           text NOT NULL DEFAULT '',
    received_at     timestamptz,
    received_by     uuid,
    cancel_reason   text,
    created_by      uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, supplier_id) REFERENCES suppliers (tenant_id, id)
);
CREATE INDEX purchases_issued_idx ON purchases (tenant_id, issued_on DESC);
SELECT mayas_enable_tenant_rls('purchases');
REVOKE DELETE ON purchases FROM mayas_app;

CREATE TABLE purchase_items (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    purchase_id      uuid NOT NULL,
    product_id       uuid NOT NULL,
    -- Embalagens, em milésimos.
    qty_milli        bigint NOT NULL CHECK (qty_milli > 0),
    unit_cost_cents  bigint NOT NULL CHECK (unit_cost_cents >= 0),
    extras_cents     bigint NOT NULL DEFAULT 0,
    total_cents      bigint NOT NULL DEFAULT 0,
    lot              text NOT NULL DEFAULT '',
    expires_on       date,
    sort_order       integer NOT NULL DEFAULT 0,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, purchase_id) REFERENCES purchases (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
CREATE INDEX purchase_items_purchase_idx ON purchase_items (tenant_id, purchase_id);
SELECT mayas_enable_tenant_rls('purchase_items');

-- Movimentos ligados à compra, com lote e validade.
ALTER TABLE stock_movements
    ADD COLUMN purchase_id uuid,
    ADD COLUMN lot text NOT NULL DEFAULT '',
    ADD COLUMN expires_on date,
    ADD COLUMN transfer_id uuid,
    ADD CONSTRAINT stock_movements_purchase_fk
        FOREIGN KEY (tenant_id, purchase_id) REFERENCES purchases (tenant_id, id);
CREATE INDEX stock_movements_purchase_idx ON stock_movements (tenant_id, purchase_id);

-- Conta a pagar gerada pela compra.
ALTER TABLE transactions
    ADD COLUMN purchase_id uuid,
    ADD CONSTRAINT transactions_purchase_fk
        FOREIGN KEY (tenant_id, purchase_id) REFERENCES purchases (tenant_id, id);
CREATE INDEX transactions_purchase_idx ON transactions (tenant_id, purchase_id);
