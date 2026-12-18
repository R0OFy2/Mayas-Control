-- Promoções e cupons (MK-08, CM-02). Promoção sem código entra sozinha no
-- item da comanda; com código é cupom, aplicado na comanda inteira.

CREATE TABLE promotions (
    tenant_id               uuid NOT NULL REFERENCES tenants (id),
    id                      uuid PRIMARY KEY,
    name                    text NOT NULL CHECK (length(trim(name)) > 0),
    code                    text CHECK (code IS NULL OR code ~ '^[A-Z0-9]{3,20}$'),
    discount_kind           text NOT NULL CHECK (discount_kind IN ('percent', 'fixed')),
    discount_bp             integer NOT NULL DEFAULT 0 CHECK (discount_bp BETWEEN 0 AND 10000),
    discount_cents          bigint NOT NULL DEFAULT 0 CHECK (discount_cents >= 0),
    starts_on               date,
    ends_on                 date,
    -- Bits: segunda = 1 ... domingo = 64.
    weekdays                integer NOT NULL DEFAULT 127 CHECK (weekdays BETWEEN 1 AND 127),
    applies_all             boolean NOT NULL DEFAULT false,
    -- Comissão sobre o preço cheio (o salão absorve o desconto).
    commission_full_price   boolean NOT NULL DEFAULT false,
    max_uses                integer CHECK (max_uses IS NULL OR max_uses > 0),
    max_per_client          integer CHECK (max_per_client IS NULL OR max_per_client > 0),
    min_order_cents         bigint NOT NULL DEFAULT 0 CHECK (min_order_cents >= 0),
    active                  boolean NOT NULL DEFAULT true,
    created_by              uuid,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now(),
    version                 bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (ends_on IS NULL OR starts_on IS NULL OR ends_on >= starts_on)
);
CREATE UNIQUE INDEX promotions_code_uq ON promotions (tenant_id, code) WHERE code IS NOT NULL AND active;
SELECT mayas_enable_tenant_rls('promotions');

-- Tabela de ligação: sem UPDATE (apaga e insere).
CREATE TABLE promotion_targets (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    promotion_id  uuid NOT NULL,
    service_id    uuid,
    product_id    uuid,
    CHECK ((service_id IS NULL) <> (product_id IS NULL)),
    FOREIGN KEY (tenant_id, promotion_id) REFERENCES promotions (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id),
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
CREATE UNIQUE INDEX promotion_targets_uq ON promotion_targets (tenant_id, promotion_id, coalesce(service_id, product_id));
SELECT mayas_enable_tenant_rls('promotion_targets');

ALTER TABLE order_items ADD COLUMN promotion_id uuid;
ALTER TABLE order_items ADD CONSTRAINT order_items_promotion_fk
    FOREIGN KEY (tenant_id, promotion_id) REFERENCES promotions (tenant_id, id);

ALTER TABLE orders ADD COLUMN coupon_id uuid;
ALTER TABLE orders ADD COLUMN coupon_cents bigint NOT NULL DEFAULT 0 CHECK (coupon_cents >= 0);
ALTER TABLE orders ADD CONSTRAINT orders_coupon_fk
    FOREIGN KEY (tenant_id, coupon_id) REFERENCES promotions (tenant_id, id);
CREATE INDEX orders_coupon_idx ON orders (tenant_id, coupon_id) WHERE coupon_id IS NOT NULL;
