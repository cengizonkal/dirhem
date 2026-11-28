# Faz 3: Teklif, telefon ve haftalık rapor

**Durum (24.11.2026): yazılım tamam.** Program henüz canlıda değil (Pi kapalı); Faz 2 yazılımı bittiği için Faz 3 paralel yapıldı. Açık kalanlar: müşavir ve kullanıcı soruları (bölüm 6). **Karar (25.11.2026):** telefona özel ekran yoktur; web arayüzünün mobil uyumlu olması yeter. Ayrı telefon ekranları (`/telefon`, bakiye, tahsilat, stok) kaldırıldı; aynı işler normal sayfalarla telefonda da yapılır. Gerçek cihaz denemesi beklenmez. Paylaşma düğmesi ve ana ekran kısayolu (manifest) yerinde kalır. Bütün sayfalar 390 px genişlikte `e2e/responsive.test.cjs` ile denenir. Logonun özgün dosyası gelmediğinden PDF başlıklarında programın logosu kullanılıyor.

Kaynak: [PLAN.md](../../PLAN.md) bölüm 5.2, 6.5, 6.7, 6.9, 6.10, 9.

## 1. Amaç

Günlük işlerin tamamı programdadır. Faz bitince kullanıcı teklif ve proformayı PDF olarak gönderir ve faturaya çevirir; telefondan bakiye görür, tahsilat girer, stok sorar ve sayım yapar; mal hazırlığını ve teslimatı izler; her pazartesi haftalık özeti programda bulur.

## 2. Ön koşullar

- Faz 2 tamam ve program canlıda.
- Logonun özgün dosyası: teklif ve ekstre başlığı için (PLAN.md 13.4).
- Ofis ağından HTTPS ile erişim Android ve iPhone'da çalışıyor (Faz 0, Deneme 1).
- **Mali müşavir:** Soru 7 (demirbaşın hangi hesapta izleneceği) demirbaş listesinden önce.

## 3. İşler

### 3.1 Teklif ve proforma

- [x] Teklif ve proforma belgesi: müşteri, kalemler, fiyatlar, para birimi, geçerlilik tarihi (`quotes`, `quote_lines`).
- [x] Ayrı numara serisi (`document_series`). Teklif `TK-2026-0001`, proforma `PF-2026-0001`; numara "gönderildi" anında verilir.
- [x] Teklif ekranı: satış ekranının satır editörü ve fiyat önerisiyle. Stok düşmez, muhasebe kaydı oluşmaz.
- [x] Teklif PDF'i: A4, logolu başlık (`server`, `templates/`). Proformada IBAN'lı banka hesapları ve "fatura yerine geçmez" notu; taslak PDF'i "TASLAK" damgalı.
- [x] Durumlar: taslak → gönderildi → kabul edildi | reddedildi → faturalandı. Gönderilmiş teklif değişmez; "Kopyala" ile yeni taslak açılır.
- [x] Faturaya dönüştürme: tek adımda taslak fatura (`sales_invoices.quote_id`). Aynı teklif ikinci kez dönüştürülmez; fatura silinir ya da iptal edilirse yeniden dönüştürülebilir.
- [x] Teklif listesi.

### 3.2 Hazırlık ve teslimat

- [x] Hazırlık listesi: faturanın kalemleri, hangi partiden (SKT) kaç adet alınacağıyla. Kâğıda basılır ya da telefonda açılır. Yazdırılabilir sayfa (`/hazirlik/{id}`): telefonda kalemler işaretlenir, bilgisayarda A4 basılır (imza çizgileriyle).
- [x] Teslim durumu: hazırlanıyor → teslim edildi; tarih ve teslim eden (`sales_invoices.delivery_status`). İşaretlemeyi herkes yapar; geri alma `invoice.cancel` izniyle.
- [x] Teslim edilmemiş faturalar listesi ("Satış → Teslimat"). Teslim edilince "Tahsilat gir" normal tahsilat formunu müşteri seçili açar (`/tahsilat/yeni?cari=`).

### 3.3 Telefondan kullanım

Ayrı telefon ekranı yoktur (25.11.2026 kararı); normal sayfalar telefon genişliğine sığar. Fatura kesme telefonda da çalışır ama bilgisayar için tasarlanmıştır.

- [x] ~~Telefon ekranları (`/telefon`, `/telefon/bakiye`, `/telefon/tahsilat`, `/telefon/stok`)~~: yazıldı, 25.11.2026'da kaldırıldı. Yerlerine: cari kartı ve ekstre (`/cariler`), tahsilat formu (`/tahsilat/yeni`), stok (`/stok`).
- [x] Fatura ve teklif görüntüleme.
- [x] PDF paylaşma: telefonun paylaşım menüsüyle WhatsApp ya da e-posta. Fatura sureti (düz A4, `copy.pdf`), teklif ve cari ekstresi için "Paylaş" düğmesi (`crates/web/src/share.rs`).
- [x] Faturayı "teslim edildi" olarak işaretleme.
- [x] Stok sayımı: raf başında, ürün ve SKT bazında; Faz 2'deki sayım ekranı telefonda kullanılır.
- [x] Ana ekrana kısayol: web manifest (PWA). İnternetsiz çalışma yok. `start_url: /`; ikonlar `scripts/pwa-icons.sh` ile logodan üretilir.
- [x] Telefon ekran boyutunda uçtan uca testler. `e2e/delivery.test.cjs`, `e2e/quotes.test.cjs`, `e2e/responsive.test.cjs` (390 px).

### 3.4 Haftalık otomatik özet

- [x] Özetin hesaplanması (`server`):
  - geçen haftanın cirosu ve tahsilatları (EUR toplam ve para birimi bazında),
  - vadesi geçen alacaklar; bu hafta vadesi dolacak alacaklar ve çekler,
  - SKT'sine 6 ay ve 3 ay kalan partiler, kritik stok,
  - iptal edilen faturalar ve nedenleri,
  - stoğu bekleyen satışlar ve açık ödünçler,
  - son yedeğin durumu.
- [x] Zamanlama: her pazartesi sabahı; systemd timer sunucunun alt komutunu çağırır (`deploy`). `dirhem-weekly@.timer`, pazartesi 07:00; `dirhem-server weekly-report`.
- [x] Özetin saklanması (`weekly_reports`).
- [x] Program içinde gösterim: yönetici girişte yeni özeti görür; eski haftalar listeden açılır. E-posta gönderilmez. Ana sayfada bant; `/haftalik-ozet`. Kâr yalnız `cost.view` iznine gösterilir.
- [x] Özetin istenildiği an elle de üretilebilmesi. "Şimdi üret" (`settings.edit`).

### 3.5 Üretim girişi

- [x] Üretim girişi: ürün, miktar, SKT, birim maliyet; yeni parti oluşur (`production_entries`).
- [x] İsteğe bağlı malzeme düşümü: kullanılan partiler stoktan çıkar, maliyet onlardan hesaplanır (`production_inputs`). Reçete tutulmaz.
- [x] Üretimle gelen malın stoğu bekleyen satışlara eşlenmesi. Var olan eşleme ucuyla.
- [x] Muhasebeleştirme kuralı: üretim girişi (`domain`). Malzemeli: 153'ten 153'e; malzemesiz: 153 / 731 (`production.offset`, müşaviri bekliyor).

### 3.6 Demirbaş listesi

- [x] Demirbaş kaydı: ad, alış tarihi, bedel, belge; varsa masraf fişine bağlantı (`fixed_assets`). "Demirbaş alımı" gider kategorisi 255 Demirbaşlar'a yazar (soru 7'ye kadar varsayılan); masraf fişinden "Listeye ekle" kısayolu.
- [x] Demirbaş listesi ekranı. Amortisman hesaplanmaz; müşavirde kalır.

## 4. Kabul ölçütleri

- Teklif PDF'i telefondan WhatsApp ile paylaşılır.
- Kabul edilen teklif tek adımda taslak faturaya dönüşür; kalemler, fiyatlar ve para birimi aynıdır. Teklif stok düşürmez ve yevmiye üretmez.
- Hazırlık listesi, faturadaki her kalem için hangi partiden kaç adet alınacağını gösterir.
- Android ve iPhone'da müşteri bakiyesi açılır, tahsilat girilir, fatura "teslim edildi" işaretlenir.
- Telefondan yapılan sayım bilgisayardakiyle aynı sayım belgesini ve aynı fark kaydını üretir.
- Pazartesi sabahı yeni haftalık özet programda hazırdır; yönetici girişte görür; geçmiş haftalar açılır.
- Üretim girişi yeni parti oluşturur; malzeme düşüldüyse o partilerin miktarı azalır.

## 5. Testler

- **`domain`:** üretim girişi muhasebeleştirme kuralı dengeli fiş üretir; malzemeden hesaplanan maliyet kullanılan partilerin maliyet toplamına eşittir.
- **Entegrasyon:** teklif stok hareketi ve yevmiye üretmez; faturaya dönüşen teklif ikinci kez dönüştürülemez. Haftalık özet aynı hafta için ikinci kez üretilince tek kayıt kalır.
- **Yetki:** haftalık özetteki kâr ve maliyet bilgisi izinle sınırlıdır.
- **Uçtan uca (Playwright):** teklif → fatura akışı; telefon ekran boyutunda bakiye, tahsilat ve sayım (PLAN.md 10).
- **Mobil uyum:** bütün sayfalar 390 px genişlikte açılır ve yatay kaymaz (`e2e/responsive.test.cjs`). Gerçek cihaz denemesi gerekmez (25.11.2026 kararı).

## 6. Riskler ve açık noktalar

- **Haftalık özetin içeriği taslak:** Kullanıcı kanalı seçti (program içi), içeriği ayrıca onaylamadı. PLAN.md 6.10'daki liste varsayılandır; kullanımda değişebilir.
- **Üretim akışı belirsiz:** Hangi ürünlerin neyden üretildiği bilinmiyor (PLAN.md 13.3). Basit üretim girişiyle başlanır.
- **PDF paylaşma tarayıcıya bağlı:** Paylaşım menüsü Android ve iPhone tarayıcılarında farklı davranabilir. Çalışmazsa PDF indirilip elle paylaşılır; bunun için telefona özel iş yapılmaz.
- **Logo:** Özgün dosya gelmezse teklif başlığı logosuz çıkar.
- **Varsayılanla ilerlenen kararlar (kullanıcıya sorulacak):**
  - Teklif: geçerlilik 30 gün (taslakta değişir); teklif notu faturaya taşınmaz; gönderilmiş teklif "kabul" işaretlenmeden de faturaya dönüştürülebilir (dönüştürmek kabul sayılır).
  - Teslimat: stoğu bekleyen kalemi olan fatura da teslim edilebilir (geçmişe not düşülür); geri alma fatura iptal izniyle.
  - Haftalık özet: içerik PLAN.md 6.10'daki liste; "Şimdi üret" ve ana sayfa bandı `settings.edit` iznine bağlı; zamanlanmış özet başarısız olursa yalnızca `job_runs`'ta görünür.
  - Telefon: ana ekran kısayolu ana sayfayı açar; paylaşmayı destekleyen telefonda fatura açılınca suret PDF'i önceden üretilir (iPhone'un dokunma izni için).
- **Müşavire sorulacaklar (bu fazdan):** malzemesiz üretimin karşı hesabı (şimdi 731; 397 ya da başka bir 7xx olabilir); üretilen mal 153'te mi, 152 Mamuller'de mi; demirbaş (soru 7): doğrudan gider sınırı, araçlar 254'te mi, KDV'si indirilir mi.
- **Çalışanın gördükleri:** Çalışanın maliyet ve kârı görmediği varsayılıyor; özet buna göre süzülür.

## 7. Bu fazda yok

- Ana ekran panosu (ciro, vadesi geçenler, SKT uyarıları tek ekranda): Faz 4. PLAN.md 5.2 panoyu telefon ekranları arasında sayar; yol haritası Faz 4'e koyar.
- Yönetim raporları ve müşavir paketi: Faz 4.
- Vade hatırlatmaları, tekrarlayan giderler: Faz 5.
- İnternetsiz çalışma, kamerayla barkod okuma: Faz 6.
- Reçeteli üretim, amortisman: kapsam dışı (PLAN.md 12).
