-- PL-04: multiunidade. As tabelas já têm unit_id desde a V1; aqui entram os
-- dados da unidade e quem da equipe trabalha em quais unidades.

ALTER TABLE units
    ADD COLUMN phone   text CHECK (phone IS NULL OR length(phone) <= 20),
    ADD COLUMN address jsonb NOT NULL DEFAULT '{}';

-- Pessoa da equipe restrita a unidades. Sem linha = todas as unidades.
-- Tabela de ligação sem id: nunca recebe UPDATE (apaga e insere).
CREATE TABLE user_units (
    tenant_id uuid NOT NULL REFERENCES tenants (id),
    user_id   uuid NOT NULL,
    unit_id   uuid NOT NULL,
    PRIMARY KEY (tenant_id, user_id, unit_id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id)
);
SELECT mayas_enable_tenant_rls('user_units');

CREATE INDEX orders_unit_idx ON orders (tenant_id, unit_id, billed_at);
CREATE INDEX cash_sessions_unit_idx ON cash_sessions (tenant_id, unit_id, opened_at DESC);
