-- İlk matbu no ("Matbu formlar" sayfası): yeni ofiste eldeki formlar 1'den başlamıyorsa
-- yönetici ilk numarayı yazar. Faturayı keserken önerilen matbu no, kullanılan en büyük
-- numaranın bir fazlası ile bu numaradan büyük olanıdır.
CREATE TABLE form_start (
    id       int PRIMARY KEY CHECK (id = 1),
    start_no int NOT NULL CHECK (start_no > 0),
    set_at   timestamptz NOT NULL DEFAULT now(),
    set_by   uuid NOT NULL REFERENCES users
);
