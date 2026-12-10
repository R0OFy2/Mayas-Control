-- Comissões V1.5: metas com bônus (CO-08) e contrato de parceria da
-- Lei 13.352/2016 com assinatura e vigência (CO-09).

CREATE TABLE goals (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    professional_id  uuid NOT NULL,
    metric           text NOT NULL CHECK (metric IN ('revenue', 'services', 'products', 'ticket')),
    -- Primeiro dia do mês da meta.
    month            date NOT NULL CHECK (extract(day FROM month) = 1),
    target           bigint NOT NULL CHECK (target > 0),
    bonus_cents      bigint NOT NULL DEFAULT 0 CHECK (bonus_cents >= 0),
    -- Bonificação lançada nas comissões quando a meta sai (uma só vez).
    bonus_entry_id   uuid,
    reached_at       timestamptz,
    notes            text NOT NULL DEFAULT '' CHECK (length(notes) <= 200),
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, professional_id, metric, month),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, bonus_entry_id) REFERENCES commission_entries (tenant_id, id)
);
CREATE INDEX goals_month_idx ON goals (tenant_id, month);
SELECT mayas_enable_tenant_rls('goals');

CREATE TABLE partner_contracts (
    tenant_id              uuid NOT NULL REFERENCES tenants (id),
    id                     uuid PRIMARY KEY,
    number                 integer NOT NULL,
    professional_id        uuid NOT NULL,
    status                 text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'sent', 'signed', 'terminated')),
    -- Dados do contrato (domain::partnership::ContractData).
    data                   jsonb NOT NULL,
    starts_on              date NOT NULL,
    ends_on                date,
    salon_share_bp         integer NOT NULL CHECK (salon_share_bp BETWEEN 100 AND 9900),
    -- Texto congelado no envio e o hash que vai na assinatura.
    body                   text,
    body_hash              text,
    sent_at                timestamptz,
    sent_by                uuid,
    signed_at              timestamptz,
    signer_name            text,
    signature_svg          text,
    ip                     text,
    user_agent             text,
    terminated_at          timestamptz,
    terminated_on          date,
    termination_reason     text,
    terminated_by          uuid,
    renewed_from           uuid,
    warned_at              timestamptz,
    created_by             uuid,
    created_at             timestamptz NOT NULL DEFAULT now(),
    updated_at             timestamptz NOT NULL DEFAULT now(),
    version                bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, number),
    CHECK (ends_on IS NULL OR ends_on > starts_on),
    CHECK (status = 'draft' OR (status = 'terminated' AND sent_at IS NULL) OR (body IS NOT NULL AND body_hash IS NOT NULL)),
    CHECK (status <> 'signed' OR signed_at IS NOT NULL),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id),
    FOREIGN KEY (tenant_id, renewed_from) REFERENCES partner_contracts (tenant_id, id)
);
CREATE INDEX partner_contracts_pro_idx ON partner_contracts (tenant_id, professional_id, starts_on DESC);
SELECT mayas_enable_tenant_rls('partner_contracts');
-- Contrato é documento: não se apaga (rascunho vira rescindido ou fica).
REVOKE DELETE ON partner_contracts FROM mayas_app;

-- Texto assinado não muda depois de enviado.
CREATE FUNCTION mayas_contract_frozen() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.status <> 'draft' AND (NEW.body IS DISTINCT FROM OLD.body OR NEW.body_hash IS DISTINCT FROM OLD.body_hash
        OR NEW.data IS DISTINCT FROM OLD.data OR NEW.starts_on IS DISTINCT FROM OLD.starts_on
        OR NEW.salon_share_bp IS DISTINCT FROM OLD.salon_share_bp) THEN
        RAISE EXCEPTION 'contrato enviado não pode ser alterado' USING ERRCODE = 'check_violation';
    END IF;
    IF OLD.signed_at IS NOT NULL AND (NEW.signature_svg IS DISTINCT FROM OLD.signature_svg
        OR NEW.signer_name IS DISTINCT FROM OLD.signer_name OR NEW.signed_at IS DISTINCT FROM OLD.signed_at) THEN
        RAISE EXCEPTION 'assinatura não pode ser alterada' USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER partner_contracts_frozen BEFORE UPDATE ON partner_contracts
    FOR EACH ROW EXECUTE FUNCTION mayas_contract_frozen();
