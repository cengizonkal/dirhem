-- "Hata kayıtları" sayfası için bir kayıt (beklenmeyen hatayı tarayıcıdan üretmenin yolu yok).
INSERT INTO server_errors (id, reference, occurred_at, request, detail, version)
VALUES ('01900000-0000-7000-8000-0000000000e1', 'K7Q2M9', now() - interval '5 minutes',
        'GET /api/v1/money-accounts', 'deneme: veritabanı cevap vermedi', '1.12.0'),
       ('01900000-0000-7000-8000-0000000000e2', 'B4T8XW', now() - interval '2 days',
        'POST /api/v1/sales-invoices/{id}/post', 'deneme: eski hata', '1.11.1');
