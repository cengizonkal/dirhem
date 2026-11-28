-- Rollerin başlangıç izinleri ve arama yardımcısı.

-- İzin adları kodda tanımlıdır (crates/api-types, Permission). Yönetici hepsine sahiptir;
-- çalışan kart girer ama maliyet ve kârı görmez, iptal edemez, ayarlara ve kullanıcılara giremez.
-- Yönetici bu atamaları sonradan arayüzden değiştirebilir.
INSERT INTO role_permissions (role_id, permission)
SELECT r.id, p.permission
  FROM roles r
 CROSS JOIN (VALUES
        ('card.write'),          -- ürün, cari, kasa/banka kartı ekleme ve değiştirme
        ('cost.view'),           -- maliyet ve kârı görme
        ('invoice.cancel'),      -- fatura iptali
        ('stock.pending_sale'),  -- stokta olmayan malın satışına izin
        ('rate.edit'),           -- kur düzeltme
        ('period.lock'),         -- dönem kilidi
        ('user.manage'),         -- kullanıcı ve rol yönetimi
        ('audit.view'),          -- değişiklik geçmişi
        ('settings.edit')        -- firma ayarları
      ) AS p(permission)
 WHERE r.is_system AND r.name = 'Yönetici';

INSERT INTO role_permissions (role_id, permission)
SELECT r.id, 'card.write'
  FROM roles r
 WHERE r.is_system AND r.name = 'Çalışan';

-- Arama anahtarı: büyük/küçük harfi ve Türkçe harf ayrımını kaldırır.
-- "ISIL", "ısıl" ve "isil" aynı anahtara, "ICSI" ve "icsi" aynı anahtara iner.
-- Hem aranan metne hem aranan sütuna uygulanır (docs/veritabani-tasarimi.md 3.14).
CREATE FUNCTION search_fold(input text) RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN lower(translate(input, 'İIıŞşĞğÜüÖöÇç', 'iiissgguuoocc'));
