-- Avaliações pós-atendimento (MK-09): nota de 0 a 10 (NPS), comentário,
-- autorização para aparecer na página do salão e tarefa para nota baixa.

CREATE TABLE reviews (
    tenant_id         uuid NOT NULL REFERENCES tenants (id),
    id                uuid PRIMARY KEY,
    order_id          uuid NOT NULL,
    client_id         uuid,
    professional_id   uuid,
    score             integer NOT NULL CHECK (score BETWEEN 0 AND 10),
    comment           text NOT NULL DEFAULT '' CHECK (length(comment) <= 1000),
    -- O cliente autorizou mostrar na página pública; o gerente pode esconder.
    allow_public      boolean NOT NULL DEFAULT false,
    hidden            boolean NOT NULL DEFAULT false,
    -- Tarefa do gerente para nota baixa.
    followup          text NOT NULL DEFAULT 'none' CHECK (followup IN ('none', 'open', 'done')),
    followup_notes    text NOT NULL DEFAULT '',
    followup_by       uuid,
    followup_at       timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    version           bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, order_id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX reviews_created_idx ON reviews (tenant_id, created_at DESC);
CREATE INDEX reviews_followup_idx ON reviews (tenant_id) WHERE followup = 'open';
SELECT mayas_enable_tenant_rls('reviews');
