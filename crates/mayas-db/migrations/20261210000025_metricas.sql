-- Métricas do negócio (seção 4.5, V1.5): pesquisa de NPS com os donos dos
-- salões. Resposta sem nota = "agora não" (adiar a pergunta).
CREATE TABLE platform_nps (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    user_id     uuid NOT NULL,
    score       smallint CHECK (score BETWEEN 0 AND 10),
    comment     text NOT NULL DEFAULT '' CHECK (length(comment) <= 1000),
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
CREATE INDEX platform_nps_idx ON platform_nps (tenant_id, user_id, created_at DESC);
CREATE INDEX platform_nps_time_idx ON platform_nps (created_at DESC);
SELECT mayas_enable_tenant_rls('platform_nps');
REVOKE UPDATE, DELETE ON platform_nps FROM mayas_app;
