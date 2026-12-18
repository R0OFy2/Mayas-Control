-- App Recepção (V2): dados da maquininha no pagamento (conciliação com a
-- adquirente) e quantas vezes o recibo foi impresso.
ALTER TABLE order_payments
    ADD COLUMN card_brand text CHECK (length(card_brand) <= 30),
    ADD COLUMN card_nsu   text CHECK (length(card_nsu) <= 40),
    ADD COLUMN card_auth  text CHECK (length(card_auth) <= 40),
    ADD COLUMN card_last4 text CHECK (card_last4 ~ '^[0-9]{4}$');

CREATE INDEX order_payments_nsu_idx ON order_payments (tenant_id, card_nsu) WHERE card_nsu IS NOT NULL;
