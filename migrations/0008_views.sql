-- =====================================================================
-- Görünümler
-- =====================================================================

-- Hacim küçük olduğu için bakiyeler ayrı tablolarda biriktirilmez, hareketlerden hesaplanır.
-- Tek istisna lot_balances: eksi stok kısıtı için tablo olması gerekir.

-- Cari bakiyesi, para birimi bazında. Artı: cari bize borçlu.
CREATE VIEW party_balances AS
SELECT l.party_id,
       l.account_id,
       l.currency,
       sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) AS balance,
       sum(l.debit_try - l.credit_try)                                           AS balance_try
  FROM journal_lines l
 WHERE l.party_id IS NOT NULL
 GROUP BY l.party_id, l.account_id, l.currency;

-- Ürün bazında eldeki stok ve en yakın SKT.
CREATE VIEW stock_on_hand AS
SELECT p.id                                              AS product_id,
       coalesce(sum(b.quantity), 0)                      AS quantity,
       min(l.expiry_date) FILTER (WHERE b.quantity > 0)  AS nearest_expiry,
       coalesce(sum(b.quantity * l.unit_cost_eur), 0)    AS value_eur,
       coalesce(sum(b.quantity * l.unit_cost_try), 0)    AS value_try
  FROM products p
  LEFT JOIN lots l ON l.product_id = p.id
  LEFT JOIN lot_balances b ON b.lot_id = l.id
 WHERE p.kind = 'goods'
 GROUP BY p.id;

-- Satış faturasının kalan (ödenmemiş) tutarı, fatura para biriminde.
CREATE VIEW sales_invoice_open_amounts AS
SELECT i.id AS invoice_id,
       i.customer_id,
       i.currency,
       i.due_date,
       i.gross_amount,
       i.gross_amount - coalesce(sum(a.settled_amount) FILTER (WHERE pay.status = 'posted'), 0) AS open_amount
  FROM sales_invoices i
  LEFT JOIN payment_allocations a ON a.sales_invoice_id = i.id AND a.voided_at IS NULL
  LEFT JOIN payments pay ON pay.id = a.payment_id
 WHERE i.status = 'posted'
 GROUP BY i.id;

-- Stoğu bekleyen satışlar: henüz partiye eşlenmemiş miktarı olan satırlar.
CREATE VIEW pending_sales AS
SELECT ps.line_id,
       li.invoice_id,
       li.product_id,
       li.quantity                                         AS line_quantity,
       li.quantity - coalesce(sum(ll.quantity), 0)         AS open_quantity,
       ps.reason,
       ps.approved_by,
       ps.approved_at
  FROM pending_sale_lines ps
  JOIN sales_invoice_lines li ON li.id = ps.line_id
  JOIN sales_invoices i ON i.id = li.invoice_id AND i.status = 'posted'
  LEFT JOIN sales_invoice_line_lots ll ON ll.line_id = li.id
 GROUP BY ps.line_id, li.id
HAVING li.quantity - coalesce(sum(ll.quantity), 0) > 0;

-- Ödünç durumu: hangi firmaya hangi üründen kaç adet borç var.
CREATE VIEW open_stock_loans AS
SELECT lo.lender_id,
       ln.product_id,
       ln.id                                              AS loan_line_id,
       lo.received_on,
       ln.quantity,
       ln.quantity - coalesce(sum(st.quantity), 0)        AS open_quantity
  FROM stock_loans lo
  JOIN stock_loan_lines ln ON ln.loan_id = lo.id
  LEFT JOIN stock_loan_settlements st ON st.loan_line_id = ln.id
 WHERE lo.status = 'posted'
 GROUP BY lo.id, ln.id
HAVING ln.quantity - coalesce(sum(st.quantity), 0) > 0;
