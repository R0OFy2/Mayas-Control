-- Pacotes de sessões (PC-01 a PC-03): modelos, venda pela comanda com
-- validade e vendedor, saldo por serviço derivado de movimentos e aviso de
-- vencimento.

ALTER TABLE tenants ADD COLUMN package_warn_days integer NOT NULL DEFAULT 7
    CHECK (package_warn_days BETWEEN 0 AND 60);

CREATE TABLE package_templates (
    tenant_id             uuid NOT NULL REFERENCES tenants (id),
    id                    uuid PRIMARY KEY,
    name                  text NOT NULL CHECK (length(trim(name)) > 0),
    description           text NOT NULL DEFAULT '',
    price_cents           bigint NOT NULL CHECK (price_cents >= 0),
    validity_days         integer NOT NULL CHECK (validity_days BETWEEN 1 AND 3650),
    -- Comissão de quem vende (percentual em pontos-base).
    seller_commission_bp  integer NOT NULL DEFAULT 0 CHECK (seller_commission_bp BETWEEN 0 AND 10000),
    active                boolean NOT NULL DEFAULT true,
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    version               bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX package_templates_name_uq ON package_templates (tenant_id, lower(name)) WHERE active;
SELECT mayas_enable_tenant_rls('package_templates');

-- Tabela de ligação: sem UPDATE (apaga e insere).
CREATE TABLE package_template_items (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    template_id  uuid NOT NULL,
    service_id   uuid NOT NULL,
    sessions     integer NOT NULL CHECK (sessions BETWEEN 1 AND 500),
    sort_order   integer NOT NULL DEFAULT 0,
    PRIMARY KEY (tenant_id, template_id, service_id),
    FOREIGN KEY (tenant_id, template_id) REFERENCES package_templates (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('package_template_items');

-- Itens de comanda: venda de pacote e sessão usada.
ALTER TABLE order_items DROP CONSTRAINT order_items_kind_check;
ALTER TABLE order_items ADD CONSTRAINT order_items_kind_check CHECK (kind IN ('service', 'product', 'package'));
ALTER TABLE order_items ADD COLUMN package_template_id uuid;
ALTER TABLE order_items ADD COLUMN package_item_id uuid;
ALTER TABLE order_items ADD CONSTRAINT order_items_package_kind_ck
    CHECK ((kind = 'package') = (package_template_id IS NOT NULL));
ALTER TABLE order_items ADD CONSTRAINT order_items_package_use_ck
    CHECK (package_item_id IS NULL OR kind = 'service');
ALTER TABLE order_items ADD CONSTRAINT order_items_package_template_fk
    FOREIGN KEY (tenant_id, package_template_id) REFERENCES package_templates (tenant_id, id);

CREATE TABLE client_packages (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    client_id       uuid NOT NULL,
    template_id     uuid,
    name            text NOT NULL,
    price_cents     bigint NOT NULL CHECK (price_cents >= 0),
    sold_on         date NOT NULL,
    expires_on      date NOT NULL,
    seller_id       uuid,
    order_id        uuid,
    order_item_id   uuid,
    cancelled_at    timestamptz,
    cancel_reason   text,
    refund_cents    bigint NOT NULL DEFAULT 0,
    warned_at       timestamptz,
    notes           text NOT NULL DEFAULT '',
    created_by      uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (expires_on >= sold_on),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, template_id) REFERENCES package_templates (tenant_id, id),
    FOREIGN KEY (tenant_id, seller_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    -- O item some se a comanda for reaberta e editada; o pacote fica.
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id) ON DELETE SET NULL (order_item_id)
);
CREATE INDEX client_packages_client_idx ON client_packages (tenant_id, client_id, sold_on DESC);
CREATE INDEX client_packages_expiry_idx ON client_packages (tenant_id, expires_on) WHERE cancelled_at IS NULL;
SELECT mayas_enable_tenant_rls('client_packages');

-- Saldo por serviço: `used` é a soma dos movimentos, gravada na mesma
-- transação para leitura rápida (seção 6.1).
CREATE TABLE client_package_items (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    package_id    uuid NOT NULL,
    service_id    uuid NOT NULL,
    sessions      integer NOT NULL CHECK (sessions > 0),
    used          integer NOT NULL DEFAULT 0 CHECK (used >= 0 AND used <= sessions),
    -- Parte do preço do pacote que cabe a este serviço.
    value_cents   bigint NOT NULL CHECK (value_cents >= 0),
    sort_order    integer NOT NULL DEFAULT 0,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, package_id) REFERENCES client_packages (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id)
);
CREATE INDEX client_package_items_pkg_idx ON client_package_items (tenant_id, package_id, sort_order);
SELECT mayas_enable_tenant_rls('client_package_items');

ALTER TABLE order_items ADD CONSTRAINT order_items_package_item_fk
    FOREIGN KEY (tenant_id, package_item_id) REFERENCES client_package_items (tenant_id, id);

-- Extrato (PC-02): venda, uso, estorno de uso, ajuste e cancelamento.
CREATE TABLE package_movements (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    package_id       uuid NOT NULL,
    package_item_id  uuid NOT NULL,
    kind             text NOT NULL CHECK (kind IN ('sale', 'use', 'reversal', 'adjust', 'cancel')),
    -- Sessões: positivo devolve saldo, negativo consome.
    sessions         integer NOT NULL,
    value_cents      bigint NOT NULL DEFAULT 0,
    order_id         uuid,
    order_item_id    uuid,
    professional_id  uuid,
    notes            text NOT NULL DEFAULT '',
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, package_id) REFERENCES client_packages (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, package_item_id) REFERENCES client_package_items (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id) ON DELETE SET NULL (order_item_id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX package_movements_pkg_idx ON package_movements (tenant_id, package_id, created_at);
CREATE INDEX package_movements_order_idx ON package_movements (tenant_id, order_id) WHERE order_id IS NOT NULL;
SELECT mayas_enable_tenant_rls('package_movements');

-- Comissão sobre a venda do pacote.
ALTER TABLE commission_entries DROP CONSTRAINT commission_entries_kind_check;
ALTER TABLE commission_entries ADD CONSTRAINT commission_entries_kind_check
    CHECK (kind IN ('service', 'product', 'package', 'assistant', 'tip', 'bonus', 'deduction'));

-- Comanda reaberta pode ter itens apagados: o histórico (comissão estornada,
-- movimento de estoque) fica e só perde o vínculo com o item.
ALTER TABLE commission_entries DROP CONSTRAINT commission_entries_tenant_id_order_item_id_fkey;
ALTER TABLE commission_entries ADD CONSTRAINT commission_entries_tenant_id_order_item_id_fkey
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id) ON DELETE SET NULL (order_item_id);
ALTER TABLE stock_movements DROP CONSTRAINT stock_movements_tenant_id_order_item_id_fkey;
ALTER TABLE stock_movements ADD CONSTRAINT stock_movements_tenant_id_order_item_id_fkey
    FOREIGN KEY (tenant_id, order_item_id) REFERENCES order_items (tenant_id, id) ON DELETE SET NULL (order_item_id);
