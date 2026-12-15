-- Catálogo (SV-01 a SV-08): categorias, marcas, serviços com personalização
-- por profissional, produtos com unidade de consumo fracionada, produtos
-- consumidos por serviço, recursos (cadeira, sala, equipamento) e dados
-- fiscais por item. Quantidades em milésimos da unidade de consumo.

ALTER TABLE files ADD CONSTRAINT files_tenant_id_id_key UNIQUE (tenant_id, id);

CREATE TABLE catalog_categories (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    kind        text NOT NULL CHECK (kind IN ('service', 'product')),
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    color       text,
    sort_order  integer NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX catalog_categories_name_uq ON catalog_categories (tenant_id, kind, lower(name))
    WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('catalog_categories');

CREATE TABLE brands (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX brands_name_uq ON brands (tenant_id, lower(name)) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('brands');

-- Recursos que a agenda reserva junto com a profissional (AG).
CREATE TABLE resources (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    unit_id     uuid,
    name        text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    kind        text NOT NULL DEFAULT 'station' CHECK (kind IN ('station', 'room', 'equipment')),
    quantity    integer NOT NULL DEFAULT 1 CHECK (quantity BETWEEN 1 AND 100),
    active      boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('resources');

CREATE TABLE services (
    tenant_id               uuid NOT NULL REFERENCES tenants (id),
    id                      uuid PRIMARY KEY,
    category_id             uuid,
    name                    text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    description             text NOT NULL DEFAULT '',   -- texto público
    price_type              text NOT NULL DEFAULT 'fixed' CHECK (price_type IN ('fixed', 'from', 'on_request')),
    price_cents             bigint NOT NULL DEFAULT 0 CHECK (price_cents >= 0),
    additional_cost_cents   bigint NOT NULL DEFAULT 0 CHECK (additional_cost_cents >= 0),
    duration_min            integer NOT NULL DEFAULT 30 CHECK (duration_min BETWEEN 5 AND 720),
    -- Pausa (tempo de ação da química) em que a profissional fica livre.
    processing_min          integer NOT NULL DEFAULT 0 CHECK (processing_min >= 0),
    processing_offset_min   integer NOT NULL DEFAULT 0 CHECK (processing_offset_min >= 0),
    commission_kind         text NOT NULL DEFAULT 'percent' CHECK (commission_kind IN ('percent', 'fixed')),
    commission_bp           integer NOT NULL DEFAULT 0 CHECK (commission_bp BETWEEN 0 AND 10000),
    commission_cents        bigint NOT NULL DEFAULT 0 CHECK (commission_cents >= 0),
    commission_deducts_cost boolean NOT NULL DEFAULT false,
    bookable_online         boolean NOT NULL DEFAULT true,
    photo_file_id           uuid,
    pre_care                text NOT NULL DEFAULT '',
    post_care               text NOT NULL DEFAULT '',
    return_days             integer CHECK (return_days BETWEEN 1 AND 730),
    return_message          text NOT NULL DEFAULT '',
    fiscal                  jsonb NOT NULL DEFAULT '{}',
    active                  boolean NOT NULL DEFAULT true,
    sort_order              integer NOT NULL DEFAULT 0,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now(),
    deleted_at              timestamptz,
    version                 bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (processing_offset_min + processing_min <= duration_min),
    FOREIGN KEY (tenant_id, category_id) REFERENCES catalog_categories (tenant_id, id),
    FOREIGN KEY (tenant_id, photo_file_id) REFERENCES files (tenant_id, id)
);
CREATE INDEX services_category_idx ON services (tenant_id, category_id) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('services');

-- Personalização por profissional (SV-02). Linha ausente = profissional
-- faz o serviço com os valores padrão; enabled=false = não faz.
CREATE TABLE service_professionals (
    tenant_id              uuid NOT NULL REFERENCES tenants (id),
    service_id             uuid NOT NULL,
    professional_id        uuid NOT NULL,
    enabled                boolean NOT NULL DEFAULT true,
    price_cents            bigint CHECK (price_cents >= 0),
    duration_min           integer CHECK (duration_min BETWEEN 5 AND 720),
    additional_cost_cents  bigint CHECK (additional_cost_cents >= 0),
    commission_bp          integer CHECK (commission_bp BETWEEN 0 AND 10000),
    bookable_online        boolean,
    created_at             timestamptz NOT NULL DEFAULT now(),
    updated_at             timestamptz NOT NULL DEFAULT now(),
    version                bigint NOT NULL DEFAULT 1,
    PRIMARY KEY (tenant_id, service_id, professional_id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('service_professionals');

CREATE TABLE service_resources (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    service_id   uuid NOT NULL,
    resource_id  uuid NOT NULL,
    PRIMARY KEY (tenant_id, service_id, resource_id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, resource_id) REFERENCES resources (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('service_resources');

CREATE TABLE products (
    tenant_id                 uuid NOT NULL REFERENCES tenants (id),
    id                        uuid PRIMARY KEY,
    category_id               uuid,
    brand_id                  uuid,
    name                      text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    description               text NOT NULL DEFAULT '',
    sale_price_cents          bigint NOT NULL DEFAULT 0 CHECK (sale_price_cents >= 0),
    cost_cents                bigint NOT NULL DEFAULT 0 CHECK (cost_cents >= 0),
    -- Preço para a profissional comprar (venda interna).
    professional_price_cents  bigint CHECK (professional_price_cents >= 0),
    measure                   text NOT NULL DEFAULT 'un' CHECK (measure IN ('g', 'ml', 'un')),
    -- Conteúdo de uma embalagem na unidade de consumo, em milésimos.
    content_milli             bigint NOT NULL DEFAULT 1000 CHECK (content_milli > 0),
    min_stock_milli           bigint NOT NULL DEFAULT 0 CHECK (min_stock_milli >= 0),
    barcode                   text,
    sku                       text,
    sellable                  boolean NOT NULL DEFAULT true,   -- vende na comanda
    for_use                   boolean NOT NULL DEFAULT false,  -- consumo interno
    commission_bp             integer NOT NULL DEFAULT 0 CHECK (commission_bp BETWEEN 0 AND 10000),
    photo_file_id             uuid,
    fiscal                    jsonb NOT NULL DEFAULT '{}',
    active                    boolean NOT NULL DEFAULT true,
    created_at                timestamptz NOT NULL DEFAULT now(),
    updated_at                timestamptz NOT NULL DEFAULT now(),
    deleted_at                timestamptz,
    version                   bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (sellable OR for_use),
    FOREIGN KEY (tenant_id, category_id) REFERENCES catalog_categories (tenant_id, id),
    FOREIGN KEY (tenant_id, brand_id) REFERENCES brands (tenant_id, id),
    FOREIGN KEY (tenant_id, photo_file_id) REFERENCES files (tenant_id, id)
);
CREATE UNIQUE INDEX products_barcode_uq ON products (tenant_id, barcode)
    WHERE deleted_at IS NULL AND barcode IS NOT NULL;
CREATE UNIQUE INDEX products_sku_uq ON products (tenant_id, lower(sku))
    WHERE deleted_at IS NULL AND sku IS NOT NULL;
SELECT mayas_enable_tenant_rls('products');

-- Produtos consumidos por serviço (SV-03), baixados ao faturar a comanda.
CREATE TABLE service_products (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    service_id  uuid NOT NULL,
    product_id  uuid NOT NULL,
    qty_milli   bigint NOT NULL CHECK (qty_milli > 0),
    PRIMARY KEY (tenant_id, service_id, product_id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, product_id) REFERENCES products (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('service_products');
