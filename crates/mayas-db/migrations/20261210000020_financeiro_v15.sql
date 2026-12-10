-- Financeiro V1.5: conciliação de extrato e da maquininha (FN-08), DRE,
-- fluxo de caixa e ponto de equilíbrio (FN-09), exportação contábil
-- (FN-10) e notas fiscais (FN-11).

-- ---- Plano de contas: grupo da DRE e código contábil ----
ALTER TABLE finance_categories
    ADD COLUMN dre_group text NOT NULL DEFAULT 'expense'
        CHECK (dre_group IN ('revenue', 'deduction', 'cost', 'expense', 'other_in', 'other_out', 'none')),
    -- Despesa fixa entra no ponto de equilíbrio; variável reduz a margem.
    ADD COLUMN fixed boolean NOT NULL DEFAULT false,
    ADD COLUMN ledger_code text NOT NULL DEFAULT '' CHECK (length(ledger_code) <= 30);
ALTER TABLE finance_accounts
    ADD COLUMN ledger_code text NOT NULL DEFAULT '' CHECK (length(ledger_code) <= 30);

UPDATE finance_categories SET dre_group = 'revenue' WHERE direction = 'in';
UPDATE finance_categories SET dre_group = 'other_in' WHERE direction = 'in' AND system_key IS NULL;
-- Gorjeta é repasse, vale desconta da comissão e sinal vira crédito: fora
-- da DRE. Comissão e compra de estoque também ficam fora pelo caixa: a DRE
-- usa a comissão apurada e o custo dos itens vendidos (competência), para
-- não contar duas vezes.
UPDATE finance_categories SET dre_group = 'none' WHERE system_key IN ('tips', 'advances', 'deposits', 'commissions', 'purchases');
UPDATE finance_categories SET fixed = true WHERE direction = 'out' AND system_key IS NULL AND (name ILIKE 'Aluguel%' OR name ILIKE 'Contas%');

-- Novas categorias entram com o grupo certo pela direção.
CREATE FUNCTION mayas_category_group() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.direction = 'in' AND NEW.dre_group = 'expense' THEN
        NEW.dre_group := CASE WHEN NEW.system_key IS NULL THEN 'other_in' ELSE 'revenue' END;
    END IF;
    IF NEW.system_key IN ('tips', 'advances', 'deposits', 'commissions', 'purchases') THEN
        NEW.dre_group := 'none';
    ELSIF NEW.direction = 'out' AND NEW.system_key IS NULL AND (NEW.name ILIKE 'Aluguel%' OR NEW.name ILIKE 'Contas%') THEN
        NEW.fixed := true;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER finance_categories_group BEFORE INSERT ON finance_categories
    FOR EACH ROW EXECUTE FUNCTION mayas_category_group();

-- ---- Conciliação (FN-08) ----
CREATE TABLE statement_imports (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL,
    -- bank: extrato do banco (OFX/CSV); acquirer: arquivo da maquininha.
    kind          text NOT NULL CHECK (kind IN ('bank', 'acquirer')),
    format        text NOT NULL CHECK (format IN ('ofx', 'csv')),
    file_name     text NOT NULL DEFAULT '' CHECK (length(file_name) <= 200),
    first_on      date,
    last_on       date,
    created_by    uuid,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id)
);
CREATE INDEX statement_imports_created_idx ON statement_imports (tenant_id, created_at DESC);
SELECT mayas_enable_tenant_rls('statement_imports');
REVOKE UPDATE, DELETE ON statement_imports FROM mayas_app;

CREATE TABLE statement_lines (
    tenant_id      uuid NOT NULL REFERENCES tenants (id),
    id             uuid PRIMARY KEY,
    import_id      uuid NOT NULL,
    account_id     uuid NOT NULL,
    kind           text NOT NULL CHECK (kind IN ('bank', 'acquirer')),
    posted_on      date NOT NULL,
    -- Crédito positivo, débito negativo (no arquivo da maquininha = líquido).
    amount_cents   bigint NOT NULL,
    description    text NOT NULL DEFAULT '',
    -- Identificador único do banco (OFX) ou NSU/autorização (maquininha).
    ref            text NOT NULL DEFAULT '',
    gross_cents    bigint,
    fee_cents      bigint,
    brand          text NOT NULL DEFAULT '',
    installment    integer,
    installments   integer,
    status         text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'matched', 'ignored', 'created')),
    transaction_id uuid,
    -- Taxa esperada pelo cadastro da forma de pagamento (maquininha).
    expected_fee_cents bigint,
    matched_by     uuid,
    matched_at     timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    version        bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, import_id) REFERENCES statement_imports (tenant_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES finance_accounts (tenant_id, id),
    FOREIGN KEY (tenant_id, transaction_id) REFERENCES transactions (tenant_id, id)
);
-- O mesmo lançamento do banco não entra duas vezes.
CREATE UNIQUE INDEX statement_lines_ref_uq ON statement_lines (tenant_id, account_id, kind, ref) WHERE ref <> '';
CREATE INDEX statement_lines_import_idx ON statement_lines (tenant_id, import_id, posted_on);
CREATE INDEX statement_lines_status_idx ON statement_lines (tenant_id, account_id, status, posted_on);
CREATE UNIQUE INDEX statement_lines_tx_uq ON statement_lines (tenant_id, transaction_id) WHERE transaction_id IS NOT NULL;
SELECT mayas_enable_tenant_rls('statement_lines');
REVOKE DELETE ON statement_lines FROM mayas_app;

ALTER TABLE transactions ADD COLUMN reconciled_at timestamptz;

-- ---- Notas fiscais (FN-11) ----
-- {"cnpj","im","ie","regime","iss_bp","service_code","city_code","nfse_series",
--  "nfce_series","auto_issue","environment"}; ver mayas_domain::fiscal.
ALTER TABLE tenants ADD COLUMN fiscal_settings jsonb NOT NULL DEFAULT '{}';

CREATE TABLE fiscal_documents (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    kind          text NOT NULL CHECK (kind IN ('nfse', 'nfce', 'nfe')),
    order_id      uuid,
    series        text NOT NULL DEFAULT '1',
    number        integer,
    status        text NOT NULL DEFAULT 'processing'
        CHECK (status IN ('processing', 'authorized', 'rejected', 'cancelled')),
    amount_cents  bigint NOT NULL CHECK (amount_cents > 0),
    tax_cents     bigint NOT NULL DEFAULT 0,
    -- Tomador e itens no momento da emissão.
    payload       jsonb NOT NULL DEFAULT '{}',
    access_key    text,
    protocol      text,
    verify_code   text,
    xml           text,
    error         text,
    cancel_reason text,
    reissue_of    uuid,
    environment   text NOT NULL DEFAULT 'homologation' CHECK (environment IN ('homologation', 'production')),
    attempts      integer NOT NULL DEFAULT 0,
    created_by    uuid,
    issued_at     timestamptz,
    cancelled_at  timestamptz,
    cancelled_by  uuid,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, order_id) REFERENCES orders (tenant_id, id),
    FOREIGN KEY (tenant_id, reissue_of) REFERENCES fiscal_documents (tenant_id, id)
);
-- Numeração por tipo e série, sem repetir.
CREATE UNIQUE INDEX fiscal_documents_number_uq ON fiscal_documents (tenant_id, kind, series, environment, number) WHERE number IS NOT NULL;
-- Uma nota válida (ou em processamento) por comanda e tipo.
CREATE UNIQUE INDEX fiscal_documents_order_uq ON fiscal_documents (tenant_id, order_id, kind) WHERE status IN ('processing', 'authorized');
CREATE INDEX fiscal_documents_created_idx ON fiscal_documents (tenant_id, created_at DESC);
SELECT mayas_enable_tenant_rls('fiscal_documents');
REVOKE DELETE ON fiscal_documents FROM mayas_app;
