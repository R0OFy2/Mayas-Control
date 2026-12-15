-- Agenda V1.5: check-in pela recepção (AG-14). Recursos físicos (AG-13) já
-- tinham as tabelas resources/service_resources; a checagem é na aplicação.
ALTER TABLE appointments ADD COLUMN arrived_at timestamptz;
ALTER TABLE appointments ADD COLUMN arrived_via text CHECK (arrived_via IN ('qr', 'reception'));
