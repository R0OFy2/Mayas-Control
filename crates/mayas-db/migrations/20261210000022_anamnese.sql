-- Anamneses e documentos (AN-01 a AN-03).
--
-- Modelos ficam em claro (são do salão). O que a cliente responde e o texto
-- do documento gerado com os dados dela ficam cifrados pela aplicação
-- (AES-256-GCM, chave DATA_KEY) em colunas bytea: o banco nunca vê dado de
-- saúde em claro, nem em backup.

CREATE TABLE form_templates (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    kind         text NOT NULL CHECK (kind IN ('anamnesis', 'document')),
    name         text NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    description  text NOT NULL DEFAULT '' CHECK (length(description) <= 200),
    -- Anamnese: perguntas (lista de mayas_domain::forms::Field).
    fields       jsonb NOT NULL DEFAULT '[]',
    -- Documento: texto com {variáveis}.
    body         text NOT NULL DEFAULT '' CHECK (length(body) <= 20000),
    active       boolean NOT NULL DEFAULT true,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (kind = 'document' OR jsonb_array_length(fields) > 0),
    CHECK (kind = 'anamnesis' OR body <> '')
);
CREATE UNIQUE INDEX form_templates_name_idx ON form_templates (tenant_id, kind, lower(name)) WHERE active;
SELECT mayas_enable_tenant_rls('form_templates');
-- Modelo usado em ficha não some: só é arquivado.
REVOKE DELETE ON form_templates FROM mayas_app;

-- Salão que já recebeu os modelos prontos (não recria se forem arquivados).
ALTER TABLE tenants ADD COLUMN form_templates_seeded boolean NOT NULL DEFAULT false;

CREATE TABLE client_forms (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    client_id       uuid NOT NULL,
    template_id     uuid NOT NULL,
    kind            text NOT NULL CHECK (kind IN ('anamnesis', 'document')),
    title           text NOT NULL,
    -- Cópia das perguntas no momento do envio (o modelo pode mudar depois).
    fields          jsonb NOT NULL DEFAULT '[]',
    -- Documento já preenchido com os dados da cliente (cifrado).
    body_enc        bytea,
    -- Respostas (cifradas), gravadas na assinatura.
    answers_enc     bytea,
    -- Quantas respostas pedem atenção (o texto do alerta fica nas respostas cifradas).
    alert_count     integer NOT NULL DEFAULT 0,
    -- sha256 do conteúdo assinado (perguntas + respostas, ou texto do documento).
    content_hash    text,
    appointment_id  uuid,
    status          text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'signed', 'cancelled')),
    sent_at         timestamptz,
    sent_by         uuid,
    signer_name     text,
    signature_svg   text,
    ip              text,
    user_agent      text,
    signed_at       timestamptz,
    cancelled_at    timestamptz,
    cancelled_by    uuid,
    cancel_reason   text,
    -- LGPD: anonimização apaga o conteúdo e mantém só que existiu.
    erased_at       timestamptz,
    created_by      uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, template_id) REFERENCES form_templates (tenant_id, id),
    FOREIGN KEY (tenant_id, appointment_id) REFERENCES appointments (tenant_id, id),
    CHECK (erased_at IS NOT NULL OR kind = 'anamnesis' OR body_enc IS NOT NULL),
    CHECK (erased_at IS NOT NULL OR status <> 'signed'
           OR (signed_at IS NOT NULL AND content_hash IS NOT NULL AND signature_svg IS NOT NULL
               AND (kind = 'document' OR answers_enc IS NOT NULL))),
    CHECK (status <> 'cancelled' OR cancelled_at IS NOT NULL)
);
CREATE INDEX client_forms_client_idx ON client_forms (tenant_id, client_id, created_at DESC);
SELECT mayas_enable_tenant_rls('client_forms');
REVOKE DELETE ON client_forms FROM mayas_app;

-- Ficha assinada ou cancelada não muda mais. A única exceção é a
-- anonimização, que apaga o conteúdo de uma vez.
CREATE FUNCTION mayas_client_form_frozen() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.erased_at IS NOT NULL THEN
        RAISE EXCEPTION 'ficha anonimizada não muda' USING ERRCODE = 'check_violation';
    END IF;
    IF NEW.erased_at IS NOT NULL THEN
        RETURN NEW;
    END IF;
    IF OLD.status IN ('signed', 'cancelled') THEN
        RAISE EXCEPTION 'ficha assinada ou cancelada não muda' USING ERRCODE = 'check_violation';
    END IF;
    IF NEW.fields IS DISTINCT FROM OLD.fields OR NEW.body_enc IS DISTINCT FROM OLD.body_enc
       OR NEW.client_id <> OLD.client_id OR NEW.kind <> OLD.kind THEN
        RAISE EXCEPTION 'conteúdo da ficha não muda depois de criada' USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER client_forms_frozen BEFORE UPDATE ON client_forms
    FOR EACH ROW EXECUTE FUNCTION mayas_client_form_frozen();
