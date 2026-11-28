-- =====================================================================
-- Cariler
-- =====================================================================

-- Müşteri, tedarikçi ve personel aynı tabloda; bir kayıt birden fazla rolde olabilir
-- (ör. hem müşteri hem ödünç mal alınan firma).
CREATE TABLE parties (
    id                       uuid PRIMARY KEY,
    name                     text NOT NULL,      -- unvan ya da ad soyad
    is_customer              boolean NOT NULL DEFAULT false,
    is_supplier              boolean NOT NULL DEFAULT false,
    is_employee              boolean NOT NULL DEFAULT false,
    tax_office               text,
    tax_no                   text,               -- bazı müşterilerde yok
    address                  text,
    phone                    text,
    email                    text,
    default_currency         text REFERENCES currencies,
    payment_term_days        int CHECK (payment_term_days >= 0),            -- vade: 30 / 60 / 90
    default_discount_percent numeric(5,2) NOT NULL DEFAULT 0
                             CHECK (default_discount_percent BETWEEN 0 AND 100),
    supplier_origin          text CHECK (supplier_origin IN ('abroad', 'turkey', 'trnc')),
    iban                     text,
    swift                    text,
    notes                    text,
    is_active                boolean NOT NULL DEFAULT true,
    created_at               timestamptz NOT NULL DEFAULT now(),
    created_by               uuid NOT NULL REFERENCES users,
    CHECK (is_customer OR is_supplier OR is_employee)
);
CREATE INDEX parties_name_idx ON parties (lower(name));

CREATE TABLE party_credit_limits (
    party_id uuid NOT NULL REFERENCES parties,
    currency text NOT NULL REFERENCES currencies,
    amount   numeric(18,2) NOT NULL CHECK (amount >= 0),
    PRIMARY KEY (party_id, currency)
);

CREATE TABLE employee_details (
    party_id        uuid PRIMARY KEY REFERENCES parties,
    national_id     text,
    job_title       text,
    hired_on        date,
    net_salary      numeric(18,2) NOT NULL CHECK (net_salary >= 0),
    salary_currency text NOT NULL DEFAULT 'TRY' REFERENCES currencies
);

-- =====================================================================
-- Ürünler
-- =====================================================================

CREATE TABLE products (
    id               uuid PRIMARY KEY,
    code             text NOT NULL UNIQUE,       -- stok kodu
    name             text NOT NULL,
    brand            text,                       -- mevcut 95 ürünün 16'sında yok; zorunlu değil
    kind             text NOT NULL DEFAULT 'goods' CHECK (kind IN ('goods', 'service')),
    category         text,
    tax_rate_id      uuid NOT NULL REFERENCES tax_rates,
    default_currency text NOT NULL REFERENCES currencies,
    list_price       numeric(18,4) CHECK (list_price >= 0),
    expiry_tracked   boolean NOT NULL DEFAULT true,     -- SKT takibi
    units_per_box    int CHECK (units_per_box > 0),     -- alış girişinde kutu → adet
    reorder_level    integer CHECK (reorder_level >= 0),
    is_active        boolean NOT NULL DEFAULT true,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    CHECK (kind = 'goods' OR NOT expiry_tracked)        -- hizmette SKT olmaz
);
CREATE INDEX products_name_idx ON products (lower(name));

-- Müşteriye özel anlaşmalı fiyat. Yoksa son fatura fiyatı önerilir.
CREATE TABLE customer_prices (
    customer_id uuid NOT NULL REFERENCES parties,
    product_id  uuid NOT NULL REFERENCES products,
    currency    text NOT NULL REFERENCES currencies,
    unit_price  numeric(18,4) NOT NULL CHECK (unit_price >= 0),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    updated_by  uuid NOT NULL REFERENCES users,
    PRIMARY KEY (customer_id, product_id)
);
