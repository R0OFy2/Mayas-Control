-- Marketing 3/4 (MK-04, MK-05, MK-06): lembretes com confirmação por link,
-- automações com modelo de texto e saúde das mensagens com reenvio por SMS.

-- Uma linha por tipo de automação e salão; criada com os padrões na
-- primeira leitura.
CREATE TABLE automations (
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    id           uuid PRIMARY KEY,
    kind         text NOT NULL CHECK (kind IN ('reminder', 'birthday', 'winback', 'care', 'return', 'welcome',
                                               'online_invite', 'package_expiring', 'billing', 'review')),
    enabled      boolean NOT NULL DEFAULT false,
    template     text NOT NULL CHECK (length(template) BETWEEN 1 AND 700),
    offset_value integer NOT NULL DEFAULT 0,
    send_hour    integer NOT NULL DEFAULT 10 CHECK (send_hour BETWEEN 8 AND 20),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, kind)
);
SELECT mayas_enable_tenant_rls('automations');

-- O que já saiu, para nunca mandar a mesma mensagem duas vezes
-- (chave: agendamento, comanda, cliente+data...). Só recebe o id da
-- mensagem depois de enfileirada.
CREATE TABLE automation_sends (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE,
    kind        text NOT NULL,
    dedup_key   text NOT NULL,
    client_id   uuid,
    message_id  uuid,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    PRIMARY KEY (tenant_id, kind, dedup_key),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX automation_sends_recent_idx ON automation_sends (tenant_id, kind, created_at DESC);
SELECT mayas_enable_tenant_rls('automation_sends');

-- Status detalhado e reenvio.
ALTER TABLE outbound_messages
    ADD COLUMN delivered_at timestamptz,
    ADD COLUMN read_at      timestamptz,
    ADD COLUMN failed_at    timestamptz,
    ADD COLUMN resent_from  uuid,
    ADD COLUMN resent_at    timestamptz,
    ADD FOREIGN KEY (resent_from) REFERENCES outbound_messages (id);
CREATE INDEX outbound_messages_recent_idx ON outbound_messages (tenant_id, created_at DESC);

-- Reenvio automático por SMS quando o WhatsApp falha de vez.
ALTER TABLE tenants ADD COLUMN sms_fallback boolean NOT NULL DEFAULT true;

-- Cliente pediu para remarcar pelo link do lembrete.
ALTER TABLE appointments ADD COLUMN reschedule_requested_at timestamptz;

-- O aviso de status do provedor chega sem sessão: id do provedor → salão.
CREATE TABLE message_directory (
    provider_id  text PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    message_id   uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now()
);

-- Pode receber mensagem automática? Respeita exclusão, anonimização, número,
-- recusa de WhatsApp e, nas promocionais, o consentimento de marketing (LGPD).
CREATE FUNCTION mayas_can_message(c clients, promo boolean) RETURNS boolean
    LANGUAGE sql STABLE
AS $$
    SELECT c.deleted_at IS NULL AND c.anonymized_at IS NULL AND c.merged_into_id IS NULL
       AND coalesce(c.phone, '') <> ''
       AND coalesce((SELECT k.granted FROM client_consents k
                      WHERE k.client_id = c.id AND k.purpose = 'whatsapp'
                      ORDER BY k.created_at DESC LIMIT 1), true)
       AND (NOT promo OR (NOT c.blocked AND coalesce((SELECT k.granted FROM client_consents k
                      WHERE k.client_id = c.id AND k.purpose = 'marketing'
                      ORDER BY k.created_at DESC LIMIT 1), false)))
$$;
