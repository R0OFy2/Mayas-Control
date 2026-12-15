-- Estoque V1.5: lotes com bloqueio do vencido (ES-02), pedidos de produto
-- da profissional (ES-03), importação de XML de NF-e (ES-05) e inventário
-- por contagem (ES-06).

-- Saídas escolhem o lote pela validade (FEFO): índice para somar por lote.
CREATE INDEX stock_movements_lot_idx ON stock_movements (tenant_id, unit_id, product_id, lot, expires_on);

-- Pedidos de produto da profissional ao estoque.
CREATE TABLE product_requests (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    number           integer NOT NULL,
    unit_id          uuid NOT NULL,
    professional_id  uuid NOT NULL,
    product_id       uuid NOT NULL,
    -- Na unidade de consumo (g, ml, un), em milésimos.
    qty_milli        bigint NOT NULL CHECK (qty_milli > 0),
    notes            text NOT NULL DEFAULT '' CHECK (length(notes) <= 300),
    status           text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'picked', 'done', 'cancelled')),
    requested_by     uuid,
    picked_by        uuid,
    picked_at        timestamptz,
    done_by          uuid,
    done_at          timestamptz,
    cancelled_by     uuid,
    cancelled_at     timestamptz,
    cancel_reason    text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
CREATE INDEX product_requests_status_idx ON product_requests (tenant_id, status, created_at DESC);
SELECT mayas_enable_tenant_rls('product_requests');
REVOKE DELETE ON product_requests FROM mayas_app;

ALTER TABLE stock_movements ADD COLUMN request_id uuid,
    ADD CONSTRAINT stock_movements_request_fk
        FOREIGN KEY (tenant_id, request_id) REFERENCES product_requests (tenant_id, id);

-- Inventário por contagem.
CREATE TABLE inventory_counts (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    number       integer NOT NULL,
    unit_id      uuid NOT NULL,
    status       text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed', 'cancelled')),
    notes        text NOT NULL DEFAULT '' CHECK (length(notes) <= 300),
    started_by   uuid,
    closed_by    uuid,
    closed_at    timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id)
);
-- Um inventário aberto por unidade.
CREATE UNIQUE INDEX inventory_counts_open_uq ON inventory_counts (tenant_id, unit_id) WHERE status = 'open';
SELECT mayas_enable_tenant_rls('inventory_counts');
REVOKE DELETE ON inventory_counts FROM mayas_app;

CREATE TABLE inventory_count_items (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    count_id        uuid NOT NULL,
    product_id      uuid NOT NULL,
    -- Saldo do sistema na hora da contagem do item.
    expected_milli  bigint NOT NULL,
    counted_milli   bigint NOT NULL CHECK (counted_milli >= 0),
    -- loss, expired, unrecorded_use, entry_error, other.
    reason          text CHECK (reason IN ('loss', 'expired', 'unrecorded_use', 'entry_error', 'other')),
    reason_notes    text NOT NULL DEFAULT '' CHECK (length(reason_notes) <= 200),
    counted_by      uuid,
    counted_at      timestamptz NOT NULL DEFAULT now(),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, count_id, product_id),
    FOREIGN KEY (tenant_id, count_id) REFERENCES inventory_counts (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('inventory_count_items');

ALTER TABLE stock_movements ADD COLUMN inventory_id uuid,
    ADD CONSTRAINT stock_movements_inventory_fk
        FOREIGN KEY (tenant_id, inventory_id) REFERENCES inventory_counts (tenant_id, id);

-- NF-e: chave de acesso (evita importar a mesma nota duas vezes), parcelas
-- da nota para pré-preencher o recebimento, e código do produto no
-- fornecedor lembrado para as próximas notas.
ALTER TABLE purchases
    ADD COLUMN nfe_key text CHECK (nfe_key ~ '^[0-9]{44}$'),
    ADD COLUMN nfe_dues jsonb NOT NULL DEFAULT '[]';
CREATE UNIQUE INDEX purchases_nfe_key_uq ON purchases (tenant_id, nfe_key)
    WHERE nfe_key IS NOT NULL AND status <> 'cancelled';

CREATE TABLE supplier_product_codes (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE,
    supplier_id   uuid NOT NULL,
    code          text NOT NULL CHECK (length(code) BETWEEN 1 AND 60),
    product_id    uuid NOT NULL,
    -- Embalagens do produto por unidade comercial da nota, em milésimos.
    factor_milli  bigint NOT NULL DEFAULT 1000 CHECK (factor_milli > 0),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    PRIMARY KEY (tenant_id, supplier_id, code),
    FOREIGN KEY (tenant_id, supplier_id) REFERENCES suppliers (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('supplier_product_codes');

-- Avisos de estoque já enviados (lote vencendo, abaixo do mínimo).
CREATE TABLE stock_alerts (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    key         text NOT NULL,
    sent_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, key)
);
SELECT mayas_enable_tenant_rls('stock_alerts');
