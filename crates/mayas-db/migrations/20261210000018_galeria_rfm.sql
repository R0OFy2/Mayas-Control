-- Clientes V1.5: galeria antes e depois com termo de uso de imagem assinado
-- (CL-04) e segmentação RFM automática (CL-08).

-- Termo assinado pela cliente (no celular dela ou no tablet do salão).
CREATE TABLE image_terms (
    tenant_id      uuid NOT NULL REFERENCES tenants (id),
    id             uuid PRIMARY KEY,
    client_id      uuid NOT NULL,
    -- internal: só prontuário; social: também redes e materiais do salão.
    scope          text NOT NULL CHECK (scope IN ('internal', 'social')),
    term_text      text NOT NULL,
    term_hash      text NOT NULL,
    signer_name    text NOT NULL,
    signature_svg  text NOT NULL,
    ip             text,
    user_agent     text,
    signed_at      timestamptz NOT NULL DEFAULT now(),
    revoked_at     timestamptz,
    revoked_by     uuid,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    version        bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX image_terms_client_idx ON image_terms (tenant_id, client_id, signed_at DESC);
SELECT mayas_enable_tenant_rls('image_terms');
-- Termo assinado é prova: não se edita nem se apaga, só se revoga.
REVOKE DELETE ON image_terms FROM mayas_app;

-- Par antes/depois e legenda na galeria.
ALTER TABLE files ADD COLUMN pair_id uuid;
ALTER TABLE files ADD COLUMN caption text NOT NULL DEFAULT '' CHECK (length(caption) <= 160);
CREATE INDEX files_pair_idx ON files (tenant_id, pair_id) WHERE pair_id IS NOT NULL;

-- RFM recalculado pela rotina (uma linha por cliente com compra em 12 meses).
CREATE TABLE client_rfm (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    client_id       uuid NOT NULL,
    recency_days    integer NOT NULL,
    frequency       integer NOT NULL,
    monetary_cents  bigint NOT NULL,
    r               smallint NOT NULL CHECK (r BETWEEN 1 AND 5),
    f               smallint NOT NULL CHECK (f BETWEEN 1 AND 5),
    m               smallint NOT NULL CHECK (m BETWEEN 1 AND 5),
    segment         text NOT NULL,
    computed_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, client_id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX client_rfm_segment_idx ON client_rfm (tenant_id, segment);
SELECT mayas_enable_tenant_rls('client_rfm');
