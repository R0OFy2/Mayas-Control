-- Agenda (AG-01 a AG-12): agendamentos com vários serviços e profissionais,
-- bloqueios, recorrência, lista de espera e configurações da grade.
-- Horários em timestamptz (UTC); a conversão para o fuso do salão é feita
-- nas consultas com `AT TIME ZONE tenants.timezone`.

ALTER TABLE tenants
    ADD COLUMN agenda_settings jsonb NOT NULL DEFAULT '{}';

-- Categoria de agenda da profissional (Cabelo, Unhas...) para filtrar colunas (AG-10).
ALTER TABLE professionals
    ADD COLUMN agenda_group text;

CREATE TABLE appointments (
    tenant_id       uuid NOT NULL REFERENCES tenants (id),
    id              uuid PRIMARY KEY,
    unit_id         uuid NOT NULL,
    client_id       uuid,
    status          text NOT NULL DEFAULT 'unconfirmed'
                    CHECK (status IN ('unconfirmed', 'confirmed', 'waiting', 'in_service', 'billed', 'cancelled', 'no_show')),
    origin          text NOT NULL DEFAULT 'reception'
                    CHECK (origin IN ('reception', 'online', 'whatsapp', 'phone', 'waitlist', 'recurrence')),
    notes           text NOT NULL DEFAULT '',
    recurrence_id   uuid,
    order_id        uuid,       -- comanda aberta a partir do agendamento (AG-08)
    cancel_reason   text,
    created_by      uuid,
    confirmed_at    timestamptz,
    cancelled_at    timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    deleted_at      timestamptz,
    version         bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, unit_id) REFERENCES units (tenant_id, id),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX appointments_client_idx ON appointments (tenant_id, client_id) WHERE deleted_at IS NULL;
CREATE INDEX appointments_recurrence_idx ON appointments (tenant_id, recurrence_id) WHERE recurrence_id IS NOT NULL;
SELECT mayas_enable_tenant_rls('appointments');

-- Cada serviço do atendimento, com profissional e horário próprios.
CREATE TABLE appointment_items (
    tenant_id              uuid NOT NULL REFERENCES tenants (id),
    id                     uuid PRIMARY KEY,
    appointment_id         uuid NOT NULL,
    service_id             uuid NOT NULL,
    professional_id        uuid NOT NULL,
    starts_at              timestamptz NOT NULL,
    ends_at                timestamptz NOT NULL,
    processing_offset_min  integer NOT NULL DEFAULT 0 CHECK (processing_offset_min >= 0),
    processing_min         integer NOT NULL DEFAULT 0 CHECK (processing_min >= 0),
    price_cents            bigint NOT NULL DEFAULT 0 CHECK (price_cents >= 0),
    fit_in                 boolean NOT NULL DEFAULT false,   -- encaixe sobre horário ocupado
    sort_order             integer NOT NULL DEFAULT 0,
    created_at             timestamptz NOT NULL DEFAULT now(),
    updated_at             timestamptz NOT NULL DEFAULT now(),
    version                bigint NOT NULL DEFAULT 1,
    CHECK (ends_at > starts_at),
    FOREIGN KEY (tenant_id, appointment_id) REFERENCES appointments (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX appointment_items_pro_time_idx ON appointment_items (tenant_id, professional_id, starts_at);
CREATE INDEX appointment_items_time_idx ON appointment_items (tenant_id, starts_at);
CREATE INDEX appointment_items_appt_idx ON appointment_items (tenant_id, appointment_id);
SELECT mayas_enable_tenant_rls('appointment_items');

-- Bloqueios com motivo. professional_id nulo = salão inteiro (feriado).
CREATE TABLE agenda_blocks (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    professional_id  uuid,
    starts_at        timestamptz NOT NULL,
    ends_at          timestamptz NOT NULL,
    reason           text NOT NULL CHECK (length(trim(reason)) BETWEEN 1 AND 200),
    recurrence_id    uuid,
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    deleted_at       timestamptz,
    version          bigint NOT NULL DEFAULT 1,
    CHECK (ends_at > starts_at),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX agenda_blocks_time_idx ON agenda_blocks (tenant_id, starts_at) WHERE deleted_at IS NULL;
SELECT mayas_enable_tenant_rls('agenda_blocks');

-- Lista de espera (AG-12).
CREATE TABLE waitlist (
    tenant_id        uuid NOT NULL REFERENCES tenants (id),
    id               uuid PRIMARY KEY,
    client_id        uuid NOT NULL,
    service_id       uuid NOT NULL,
    professional_id  uuid,
    from_date        date NOT NULL,
    to_date          date NOT NULL,
    period           text NOT NULL DEFAULT 'any' CHECK (period IN ('any', 'morning', 'afternoon', 'evening')),
    notes            text NOT NULL DEFAULT '',
    status           text NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting', 'offered', 'booked', 'cancelled', 'expired')),
    offered_at       timestamptz,
    -- Horário oferecido (o primeiro que aceitar leva).
    offer_professional_id uuid,
    offer_starts_at  timestamptz,
    appointment_id   uuid,
    created_by       uuid,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    CHECK (to_date >= from_date),
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES services (tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES professionals (tenant_id, id)
);
CREATE INDEX waitlist_open_idx ON waitlist (tenant_id, from_date, to_date) WHERE status IN ('waiting', 'offered');
SELECT mayas_enable_tenant_rls('waitlist');

-- Fila de mensagens de saída (WhatsApp, e-mail, SMS). O envio real fica
-- atrás de um provedor configurável; sem provedor, o envio é simulado.
CREATE TABLE outbound_messages (
    tenant_id     uuid NOT NULL REFERENCES tenants (id),
    id            uuid PRIMARY KEY,
    channel       text NOT NULL CHECK (channel IN ('whatsapp', 'email', 'sms')),
    recipient     text NOT NULL,
    client_id     uuid,
    kind          text NOT NULL,     -- 'waitlist_offer', 'appointment_reminder', ...
    body          text NOT NULL,
    ref_type      text,
    ref_id        uuid,
    status        text NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'sent', 'delivered', 'read', 'failed', 'simulated')),
    provider_id   text,
    error         text,
    attempts      integer NOT NULL DEFAULT 0,
    send_after    timestamptz NOT NULL DEFAULT now(),
    sent_at       timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, client_id) REFERENCES clients (tenant_id, id)
);
CREATE INDEX outbound_messages_queue_idx ON outbound_messages (send_after) WHERE status = 'queued';
CREATE INDEX outbound_messages_ref_idx ON outbound_messages (tenant_id, ref_type, ref_id);
SELECT mayas_enable_tenant_rls('outbound_messages');

-- Links públicos (aceitar vaga da lista de espera, confirmar horário...).
-- Global, sem RLS: o link chega sem login e descobre o salão pelo hash do
-- token. Só guarda o hash; o token em si vai só na mensagem.
CREATE TABLE public_tokens (
    token_hash   text PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenants (id),
    kind         text NOT NULL,
    ref_id       uuid NOT NULL,
    expires_at   timestamptz NOT NULL,
    used_at      timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX public_tokens_ref_idx ON public_tokens (tenant_id, kind, ref_id);

-- Estatística de agendamentos por cliente (painel do cliente, CL-02).
CREATE OR REPLACE VIEW client_appointment_stats WITH (security_invoker = true) AS
    SELECT a.tenant_id, a.client_id, a.status
    FROM appointments a
    WHERE a.deleted_at IS NULL AND a.client_id IS NOT NULL;
