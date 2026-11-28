-- Teklif ve proforma (Faz 3 3.1): durum geçişlerinin izi ve gönderilmiş teklifin korunması.
--
-- Teklif taslakken serbestçe düzenlenir; "gönderildi" yapılınca numara alır ve içeriği
-- değişmez. Sonra yalnızca durumu (kabul, ret, faturalandı) ve kararın bilgileri değişir.
-- Değişiklik gerekiyorsa teklif kopyalanır, yeni taslak düzeltilip gönderilir.

ALTER TABLE quotes
    ADD COLUMN sent_at       timestamptz,
    ADD COLUMN sent_by       uuid REFERENCES users,
    ADD COLUMN decided_at    timestamptz,                -- kabul ya da ret
    ADD COLUMN decided_by    uuid REFERENCES users,
    ADD COLUMN reject_reason text,
    ADD CONSTRAINT quotes_sent_check
        CHECK (status = 'draft' OR (sent_at IS NOT NULL AND sent_by IS NOT NULL));

CREATE INDEX quotes_customer_idx ON quotes (customer_id, quote_date);
CREATE INDEX sales_invoices_quote_idx ON sales_invoices (quote_id) WHERE quote_id IS NOT NULL;

-- Gönderilmiş teklif silinemez, taslağa dönemez; içeriği ve satırları değişmez.
CREATE TRIGGER quotes_protect BEFORE UPDATE OR DELETE ON quotes
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'decided_at', 'decided_by', 'reject_reason');

CREATE TRIGGER quote_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON quote_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('quotes', 'quote_id');
