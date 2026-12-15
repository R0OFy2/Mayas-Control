-- Ranking da equipe (CO-10): pesos das métricas, mínimo de atendimentos e
-- se a equipe vê o ranking completo.
ALTER TABLE tenants ADD COLUMN team_ranking jsonb NOT NULL DEFAULT '{}';
CREATE INDEX reviews_professional_idx ON reviews (tenant_id, professional_id, created_at);
