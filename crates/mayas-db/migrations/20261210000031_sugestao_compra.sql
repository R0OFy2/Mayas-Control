-- Sugestão de compra e consumo fora do padrão (ES-07/08).
ALTER TABLE tenants ADD COLUMN restock_settings jsonb NOT NULL DEFAULT '{}';
CREATE INDEX stock_movements_pro_idx ON stock_movements (tenant_id, professional_id, created_at)
    WHERE professional_id IS NOT NULL;
CREATE INDEX stock_movements_out_idx ON stock_movements (tenant_id, unit_id, created_at)
    WHERE qty_milli < 0;
