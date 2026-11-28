-- Her kurulumda bulunması gereken başlangıç verisi.
-- Firma ayarları, kullanıcılar, kasa/banka hesapları ve gider kategorileri kurulumda girilir.

INSERT INTO currencies (code, name, symbol) VALUES
    ('TRY', 'Türk lirası', '₺'),
    ('EUR', 'Euro', '€'),
    ('USD', 'ABD doları', '$');

INSERT INTO tax_rates (id, name, percent) VALUES
    (gen_random_uuid(), 'KDV %0', 0),
    (gen_random_uuid(), 'KDV %5', 5),
    (gen_random_uuid(), 'KDV %16', 16);

-- İzinler kodda tanımlıdır; rollere atanması izin kataloğuyla birlikte gelecek.
INSERT INTO roles (id, name, is_system) VALUES
    (gen_random_uuid(), 'Yönetici', true),
    (gen_random_uuid(), 'Çalışan', true);

-- Başlangıç hesap planı (PLAN.md 4.3). Kodlar müşavirin planına göre değiştirilebilir.
-- Gider hesapları müşavirin tercihine (631/632 ya da 7 grubu) göre sonra eklenecek.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '100', 'Kasa',                               'asset',     false),
    (gen_random_uuid(), '101', 'Alınan Çekler',                      'asset',     false),
    (gen_random_uuid(), '102', 'Bankalar',                           'asset',     false),
    (gen_random_uuid(), '120', 'Alıcılar',                           'asset',     true),
    (gen_random_uuid(), '153', 'Ticari Mallar',                      'asset',     false),
    (gen_random_uuid(), '159', 'Verilen Sipariş Avansları',          'asset',     true),
    (gen_random_uuid(), '191', 'İndirilecek KDV',                    'asset',     false),
    (gen_random_uuid(), '197', 'Sayım ve Tesellüm Noksanları',       'asset',     false),
    (gen_random_uuid(), '255', 'Demirbaşlar',                        'asset',     false),
    (gen_random_uuid(), '320', 'Satıcılar',                          'liability', true),
    (gen_random_uuid(), '335', 'Personele Borçlar',                  'liability', true),
    (gen_random_uuid(), '360', 'Ödenecek Vergi ve Fonlar',           'liability', false),
    (gen_random_uuid(), '391', 'Hesaplanan KDV',                     'liability', false),
    (gen_random_uuid(), '397', 'Sayım ve Tesellüm Fazlaları',        'liability', false),
    (gen_random_uuid(), '500', 'Sermaye',                            'equity',    false),
    (gen_random_uuid(), '600', 'Yurt İçi Satışlar',                  'income',    false),
    (gen_random_uuid(), '601', 'Yurt Dışı Satışlar',                 'income',    false),
    (gen_random_uuid(), '610', 'Satıştan İadeler (-)',               'income',    false),
    (gen_random_uuid(), '621', 'Satılan Ticari Mallar Maliyeti (-)', 'expense',   false),
    (gen_random_uuid(), '646', 'Kambiyo Kârları',                    'income',    false),
    (gen_random_uuid(), '656', 'Kambiyo Zararları (-)',              'expense',   false);
