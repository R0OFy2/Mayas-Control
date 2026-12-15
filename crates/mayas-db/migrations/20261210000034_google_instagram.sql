-- MK-13: Reserve with Google (booking server do Actions Center), link de
-- agendamento no Perfil da Empresa no Google e botão Reservar do Instagram.

ALTER TABLE appointments DROP CONSTRAINT appointments_origin_check;
ALTER TABLE appointments ADD CONSTRAINT appointments_origin_check
    CHECK (origin IN ('reception', 'online', 'whatsapp', 'phone', 'waitlist', 'recurrence', 'google', 'instagram'));

-- Canais ligados pelo salão: {"google_booking": bool, "google_profile": bool, "instagram": bool}.
ALTER TABLE tenants ADD COLUMN listing_settings jsonb NOT NULL DEFAULT '{}';

-- Situação de cada canal no parceiro.
CREATE TABLE listing_channels (
    tenant_id   uuid NOT NULL REFERENCES tenants (id),
    id          uuid PRIMARY KEY,
    channel     text NOT NULL CHECK (channel IN ('google_booking', 'google_profile', 'instagram')),
    status      text NOT NULL CHECK (status IN ('off', 'pending', 'live', 'error')),
    external_id text,
    error       text,
    synced_at   timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, channel)
);
SELECT mayas_enable_tenant_rls('listing_channels');

-- Reservas feitas pelo Google: o token de idempotência do Google evita
-- marcar duas vezes quando ele repete a chamada.
CREATE TABLE partner_bookings (
    tenant_id         uuid NOT NULL REFERENCES tenants (id),
    id                uuid PRIMARY KEY,
    partner           text NOT NULL CHECK (partner = 'google'),
    idempotency_token text NOT NULL CHECK (length(idempotency_token) BETWEEN 1 AND 200),
    appointment_id    uuid NOT NULL REFERENCES appointments (id),
    created_at        timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, partner, idempotency_token)
);
SELECT mayas_enable_tenant_rls('partner_bookings');
REVOKE UPDATE, DELETE ON partner_bookings FROM mayas_app;
