-- Previsão de falta e sinal automático (AG-15).
ALTER TABLE tenants ADD COLUMN noshow_settings jsonb NOT NULL DEFAULT '{}';

-- Sinal pedido pela recepção (ou automaticamente pelo risco) para um
-- agendamento já marcado: se não for pago, o horário NÃO é liberado sozinho;
-- a equipe é avisada e decide.
ALTER TABLE online_deposits
    ADD COLUMN reason text NOT NULL DEFAULT 'online' CHECK (reason IN ('online', 'risk', 'manual')),
    ADD COLUMN release_on_expiry boolean NOT NULL DEFAULT true,
    ADD COLUMN requested_by uuid;

-- Histórico por cliente (faltas e cancelamentos) consultado na agenda.
CREATE INDEX IF NOT EXISTS appointments_client_status_idx
    ON appointments (tenant_id, client_id, status) WHERE deleted_at IS NULL AND client_id IS NOT NULL;
