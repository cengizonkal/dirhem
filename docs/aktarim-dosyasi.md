# Dirhem aktarım dosyası

Eski programdan Dirhem'e tek seferde geçiş için plan (30.11.2026). [Açık kaynak planı](acik-kaynak-plani.md) Faz 10.2'nin ayrıntısıdır.

## 1. Amaç

- Bir firma eski programından tek dosyayla geçer: kartlar, açılış bakiyeleri, açık kalemler, stok ve geçmiş belgeler aynı dosyadadır.
- Dosya bir Excel'dir (`.xlsx`). Ofis onu Excel'de açar, düzeltir, yeniden yükler. Bir düzeltme için geliştiricinin yedek dosyası hazırlaması gerekmez.
- Dirhem yalnız bu dosyayı tanır. Logo, Netsis, Linasoft ve eski program için çeviriciler bu dosyayı üretir (Faz 10.3). Yeni bir program yalnız yeni bir çevirici ister; sunucu kodu değişmez.
- Aynı biçim dışa aktarımda da kullanılır: "Tüm verimi indir" bu dosyayı verir (Faz 10.4).

### Geçişten sonra: kaldığı yerden devam

Amaç, geçişin ertesi günü ofisin eski programı açmadan işe devam etmesidir.

| Konu | Geçişten sonra |
|---|---|
| Fatura numarası | Eski programın son numarasından devam eder (ör. 235 → KM-2026-00236). Matbu no da devam eder. |
| Ödenmemiş faturalar ve borçlar | Açık kalem olarak gelir. Tahsilat ve ödeme Dirhem'de normal girilir, kalemi kapatır. Vade listesi ve hatırlatmalar bunları gösterir. |
| Stok | Sayılan partiler SKT ve maliyetiyle gelir. İlk satış bu partilerden düşer. |
| Fiyat önerisi | Eski faturaların fiyatlarını da kullanır. Müşteriye özel fiyatlar gelir. |
| Kasa, banka, çek, kredi | Geçiş günü bakiyesiyle gelir; sonraki hareketler Dirhem'de. Kredinin kalan taksitleri hatırlatmalarda görünür. |
| Raporlar | Ciro ve kâr/zarar kuruluştan beri (Bilgi sayfasında "Geçmiş satışlar deftere: evet"). |
| Eski faturalar | Satış faturaları listesinde yenilerle birlikte, "eski program" işaretiyle. Aranır, açılır, kalemleri görünür. Değiştirilmez ve iptal edilmez (7.8'den sonra cari sayfasında ve ekstrede de). |
| Cari ekstresi | Geçiş günü "devir" satırıyla başlar. 7.8'den sonra geçiş öncesi faturalar ve tahsilatlar devrin üstünde, bilgi için görünür. |

Eski faturalar Dirhem faturasına çevrilmez. Çevrilseydi geçmişin bütün tahsilatları ve stok çıkışları da yeniden yazılmalıydı; eski verideki hatalar (yanlış para birimi, eksik maliyet) bakiyeleri bozardı. Bakiyeyi devirle almak, yıl devrinde muhasebe programlarının da yaptığı yöntemdir.

### Bugünkü durum ve sorun

- `/eski-program` yalnız bir programın veritabanı yedeğini okur (`server/src/old_program`). Kod o programın tablolarına bağlıdır.
- Açılış iki yerde yazılır: aktarım bir öneri saklar, ofis bakiyeleri, açık kalemleri ve stoğu sihirbazın 3–5. adımlarında ayrı ayrı gönderir.
- Ofisin her düzeltmesi için geliştirici düzeltilmiş bir yedek dosyası elle hazırladı. Bu iş ölçeklenmez.
- Çek portföyü, devam eden krediler ve öteki bilanço kalemleri için açılış yolu yoktur.

## 2. İlkeler

1. **Tek dosya, tek onay.** Dosya yüklenir, ön izlenir, "Aktar" ile hepsi tek transaction'da yazılır. Bir satırda hata varsa hiçbir şey yazılmaz.
2. **Ön izleme yazmaz.** Ön izleme aktarımı yapar ve geri alır (bugünkü yöntem). Bu yüzden prova canlı cihazda yapılabilir; test ortamı gerekmez.
3. **Hata satırıyla söylenir.** "Stok, satır 14, SKT: 31.02.2027 bir tarih değil." Bütün hatalar bir defada listelenir.
4. **Yeniden yükleme güvenlidir.** Aynı dosya ikinci kez hiçbir şeyi değiştirmez. Düzeltilmiş dosya yalnız farkı yazar.
5. **Dirhem'de işlem gören kayıt korunur.** Tahsil edilmiş açık kalem, satılmış parti, tahsil edilmiş çek dosyayla değişmez. Fark hata olarak gösterilir; düzeltme Dirhem'de yapılır.
6. **Kontrol toplamları.** Dosya eski programın rapor toplamlarını da taşır. Dirhem yazdıklarını bu toplamlarla karşılaştırır.
7. **Yalnız Bilgi sayfası zorunludur.** Boş ya da olmayan sayfa atlanır. Küçük bir firma yalnız Ürünler, Cariler ve Stok ile geçebilir.

## 3. Dosyanın yapısı

### 3.1 Genel kurallar

- Her sayfanın 1. satırı başlıktır. Veri 2. satırdan başlar. Sütunların sırası serbesttir; Dirhem sütunu başlığıyla bulur. Tanınmayan sütun atlanır ve uyarı verilir.
- `*` işaretli sütun zorunludur. Başlıktaki not sütunu açıklar. Seçmeli değerler (para birimi, evet/hayır, tür) açılır listedir.
- Tutar: Excel sayısı ya da `1.234,56` biçiminde metin. Kayan nokta hatası sütunun basamağına yuvarlanır (tutar 2, birim fiyat ve maliyet 4).
- Tarih: Excel tarihi ya da `gg.aa.yyyy`.
- Evet/hayır: `evet`, `hayır`, `e`, `h`, `x` (evet), boş (sütunun varsayılanı).
- Para birimi: `TRY`, `TL`, `EUR`, `€`, `USD`, `$`. Dirhem'de tanımlı olmayan para birimi hatadır.
- Sayfalar birbirine **kod** ile bağlanır. Cariyi söyleyen sütunun adı "Cari"dir: cari kodu ya da unvanı yazılır. Önce dosyanın kodları, sonra dosyanın ve Dirhem'in unvanları aranır (büyük/küçük harf ve Türkçe harf farkı sayılmaz, `fold`). Ürün yalnız ürün koduyla söylenir.
- Kodlar Dirhem'de saklanır (`import_links`, bkz. 6.2). Sonraki yükleme kartı adı değişse de bulur.

### 3.2 Sayfalar

Sıra, bağımlılık sırasıdır.

| # | Sayfa | Ne yazar | Muhasebe kaydı |
|---|---|---|---|
| 1 | Bilgi | Geçiş günü, numara devri, seçenekler | — |
| 2 | Ürünler | Ürün kartları | — |
| 3 | Cariler | Müşteri ve tedarikçi kartları | — |
| 4 | Personel | Personel kartları | — |
| 5 | Kasa ve banka | Hesaplar ve açılış bakiyeleri | 100/102 ↔ 500 |
| 6 | Açık kalemler | Ödenmemiş faturalar ve borçlar | 120/320 ↔ 500 |
| 7 | Stok | Açılış partileri (SKT, maliyet) | 153 ↔ 500 |
| 8 | Çekler | Portföydeki müşteri çekleri | 101 ↔ 500 (yeni) |
| 9 | Krediler | Devam eden banka kredileri | 300/400 ↔ 500 (yeni) |
| 10 | Kredi taksitleri | Kalan taksit planı | — |
| 11 | Demirbaşlar | Demirbaş listesi | — (bugünkü gibi) |
| 12 | Diğer bakiyeler | Öteki bilanço hesapları (müşavirden) | hesap ↔ 500 (yeni) |
| 13 | Müşteri fiyatları | Müşteriye özel fiyatlar | — |
| 14 | Geçmiş faturalar | Salt okunur satış arşivi | 600 ↔ 500, 621 ↔ 500 (seçenek) |
| 15 | Geçmiş fatura kalemleri | Arşiv faturalarının kalemleri | — |
| 16 | Geçmiş giderler | Geçiş öncesi gider, maaş, prim | gider ↔ 500 |
| 17 | Kontrol | Eski programın rapor toplamları | — |
| 18 | Geçmiş tahsilat ve ödemeler | Salt okunur cari geçmişi (ekstre için) | — |
| 19 | Kurlar | Geçmiş tarihlerin döviz kurları (Dirhem'de yoksa) | — |
| 20 | Geçmiş alışlar | Salt okunur alış arşivi (alış listesinde) | — |

Şablonda ayrıca "Açıklama" sayfası vardır (okunmaz): sayfaların anlatımı, örnekler, sık hatalar.

### 3.3 Sütunlar

**1. Bilgi** (iki sütun: Alan, Değer)

| Alan | Açıklama |
|---|---|
| Geçiş günü* | Açılış fişlerinin tarihi. Önerilen: ayın ilk günü (KDV dönemi başı). |
| Kaynak program | Bilgi için: "Logo Tiger 3", "Eski program" … |
| Firma unvanı | Firma ayarlarıyla karşılaştırılır; farklıysa uyarı. |
| Son fatura no | Bu yıl eski programda kesilen son fatura numarası; Dirhem sıradakinden devam eder. |
| Son matbu no | Yazıcıdaki formun son kullanılan numarası. |
| Toplu stok bedeli (EUR) | Stok sayfasında maliyeti boş satırlara dağıtılır (bugünkü açılış kuralı). |
| Geçmiş satışlar deftere | evet/hayır (varsayılan hayır). Evet: ciro ve kâr/zarar kuruluştan beri. |
| Maliyet oranı (%) | Geçmiş satışın maliyeti bilinmiyorsa kullanılır (ör. 65). Boşsa eski programdaki maliyetlerden hesaplanır. |
| Hazırlayan, Not | Bilgi için. |

**2. Ürünler:** Kod*, Ad*, Marka, Tür (mal/hizmet), Kategori, KDV %*, Para birimi*, Liste fiyatı, SKT takibi (evet/hayır, varsayılan evet), Kutu içi adet, Kritik stok, Aktif (varsayılan evet).

**3. Cariler:** Cari kodu, Unvan*, Müşteri (evet/hayır), Tedarikçi (evet/hayır), Vergi dairesi, Vergi no, Adres, Telefon, E-posta, Para birimi, Vade (gün), İskonto %, Tedarikçi yeri (yurt dışı/Türkiye/KKTC), IBAN, SWIFT, Not. Müşteri ve Tedarikçi ikisi de boşsa satır hatadır.

**4. Personel:** Personel kodu, Ad soyad*, Kimlik no, Görev, İşe giriş, Net maaş*, Maaş para birimi (varsayılan TRY).

**5. Kasa ve banka:** Ad*, Tür (kasa/banka)*, Para birimi*, IBAN, Açılış bakiyesi (geçiş günü başındaki bakiye; eksi olabilir).

**6. Açık kalemler:** Cari*, Yön (alacak/borç)*, Belge no, Belge tarihi*, Vade*, Para birimi*, Kalan tutar*, Belge tutarı. Kısmen ödenmiş belgede kalan tutar yazılır.

**7. Stok:** Ürün kodu*, SKT (SKT takibi olan üründe zorunlu), Lot no, Miktar*, Birim maliyet, Maliyet para birimi (varsayılan EUR), Tahmini maliyet (evet/hayır), Tipik satış fiyatı. Aynı ürünün her partisi ayrı satırdır. Maliyet EUR değilse geçiş günü kuruyla çevrilir.

**8. Çekler:** Cari*, Çek no*, Banka*, Keşideci, Vade*, Para birimi*, Tutar*. Yalnız portföyde duranlar. Ciro edilmiş ya da tahsil edilmiş çek girilmez.

**9. Krediler:** Kredi adı*, Banka*, Kredi no, Hesap (Kasa ve banka sayfasındaki ad)*, Para birimi*, İlk anapara*, Kalan anapara*, Yıllık faiz %, Kullandırım tarihi*.

**10. Kredi taksitleri:** Kredi adı*, Vade*, Anapara*, Faiz*, Masraf (BSİV ve öteki masraflar). Yalnız geçiş gününden sonraki taksitler. Anaparaların toplamı kredinin kalan anaparasına eşit olmalıdır.

**11. Demirbaşlar:** Demirbaş kodu, Ad*, Alış tarihi*, Para birimi*, Bedel*, Tedarikçi (kodu ya da unvanı; bulunamazsa nota yazılır), Belge no, Seri no, Yer, Not.

**12. Diğer bakiyeler:** Hesap kodu*, Hesap adı, Borç, Alacak, Para birimi (varsayılan TRY), Açıklama. Öteki sayfaların hesapları (100, 101, 102, 120, 153, 300, 320, 400) burada yazılamaz; yazılırsa hata. Hesap Dirhem'in hesap planında yoksa hata.

**13. Müşteri fiyatları:** Cari*, Ürün kodu*, Para birimi*, Fiyat*.

**14. Geçmiş faturalar:** Belge no*, Matbu no, Cari* (bulunamazsa fatura unvanla arşive girer), Tarih*, Para birimi*, KDV hariç*, KDV*, Toplam, İptal (evet/hayır), İptal nedeni. KDV hariç + KDV ≠ Toplam ise hata.

**15. Geçmiş fatura kalemleri:** Belge no*, Ürün kodu, Ürün adı*, Miktar*, Birim fiyat, KDV %, Birim maliyet. Ürün kodu boşsa ürün adıyla eşlenir; eşlenemezse kalem adıyla kalır (bugünkü arşiv gibi).

**16. Geçmiş giderler:** Kayıt no, Tarih*, Tür (gider/maaş/sigorta primi/ihtiyat sandığı)*, Kategori (gider türünde zorunlu), Personel (kodu ya da adı; maaş ve primde zorunlu), Dönem (ay, maaş ve primde), Açıklama, Para birimi*, Tutar*, KDV. Yalnız geçiş gününden önceki satırlar; sonrakiler hatadır.

**17. Kontrol** (Alan, Para birimi, Tutar): Alacak toplamı, Borç toplamı, Kasa ve banka toplamı, Stok bedeli, Portföydeki çekler, Kredi kalan anaparası. Değerler eski programın geçiş günündeki raporlarından yazılır. Boş alan karşılaştırılmaz.

**18. Geçmiş tahsilat ve ödemeler:** Cari*, Tarih*, Yön (tahsilat/ödeme)*, Para birimi*, Tutar*, Belge no, Açıklama. Yalnız geçiş gününden önceki satırlar. Muhasebe kaydı yazılmaz. Denetim: bir müşterinin geçmiş faturaları eksi geçmiş tahsilatları, Açık kalemler sayfasındaki alacağıyla karşılaştırılır; fark uyarı olarak gösterilir.

**19. Kurlar:** Tarih*, Para birimi* (EUR ya da USD), Kur*. Yeni kurulumda eski tarihlerin kuru yoktur; geçmiş belgelerin ve demirbaşların TL ve EUR karşılığı bu kurlarla hesaplanır. Dirhem'de o günün kuru varsa dosyadaki kur kullanılmaz. Belgenin günü için kur, o gün ya da önceki en yakın gündeki kurdur (firma ayarlarındaki kur türü ve günüyle).

**20. Geçmiş alışlar:** Tedarikçi* (kodu ya da unvanı; bulunamazsa alış unvanla arşive girer), Belge no, Tarih*, Para birimi*, KDV hariç*, KDV, Toplam, Açıklama. Yalnız geçiş gününden önceki satırlar. KDV hariç + KDV ≠ Toplam ise hata. Muhasebe kaydı ve stok hareketi yazılmaz: geçiş günündeki stok ve tedarikçi borcu açılış sayfalarındadır, satılan malın maliyeti geçmiş satışlardan hesaplanır. Alış faturaları listesinde "eski program" rozetiyle görünür. Dolu sayfa arşivin tamamıdır (satır içeriğinin özetiyle, Geçmiş tahsilat ve ödemeler gibi). Dosyada sayfanın yeri Geçmiş fatura kalemlerinden sonradır.

## 4. Sihirbaz

`/eski-program` yerine `/aktarim` ("Ayarlar → Aktarım"). Eski adres yeni sayfaya gider.

1. **Dosya.** "Boş şablonu indir", "Örnek dosyayı indir" (sahte verili, testlerdeki dosyanın aynısı), dosya seç. Seçilince ön izleme kendiliğinden çalışır. Eski programın `.dump` yedeği de seçilebilir: Dirhem onu aktarım dosyasına çevirir ve aynı yoldan geçirir.
2. **Kontrol.**
   - Hatalar: sayfa, satır, sütun, değer ve ne yapılacağı. Hata varken "Aktar" kapalıdır.
   - "Hataları dosyada işaretle": dosya, hatalı hücreler kırmızı ve notlu olarak geri iner. Ofis düzeltir, yeniden yükler.
   - Sayfa başına sayılar: eklenecek, değişecek, değişmeyecek, atlanacak. Değişen alanlar tek tek ("Ürün 1234: liste fiyatı 10 → 12").
   - Açılış özeti: hesap ve para birimi başına tutar; 500'e düşen fark.
   - Kontrol sayfasıyla karşılaştırma: tutan ✓, tutmayan farkıyla.
   - Uyarılar (aktarımı durdurmaz): örneğin maliyeti tahmini stok, vadesi geçmiş açık kalem.
3. **Aktar.** Bir onay ("Evet/Hayır" penceresi). Hepsi tek transaction'da yazılır.
4. **Bitti.** Yazılanların özeti, kontrol karşılaştırması, sıradaki işler (ilk fatura, matbu deneme baskısı).

Açılış sayfası (`/acilis`) kalır: dosyasız küçük düzeltmeler ve elle açılış için. Sihirbazın bugünkü 3–5. adımları (önerilen formlar) kalkar; açılış dosyadan yazılır.

## 5. Yeniden yükleme

| Kayıt | Anahtar | Dosyadaki değer farklıysa |
|---|---|---|
| Ürün | Kod | Dolu hücre Dirhem'deki değeri değiştirir. Boş hücre silmez. |
| Cari, personel | Cari / personel kodu, yoksa ad | Ürün gibi. |
| Kasa ve banka hesabı | Ad | Kart ürün gibi; bakiye açılış gibi. |
| Açılış (bakiye, açık kalem, stok, çek, kredi, diğer) | Sayfa başına bir fiş | İşlem görmemişse fiş ters kayıtla kapanır, yenisi yazılır. İşlem görmüş satır değişmez; değişiklik hata olur. |
| Demirbaş | Demirbaş kodu, yoksa ad + alış tarihi | Kart ürün gibi. |
| Geçmiş fatura | Belge no | Tutar değiştiyse arşiv güncellenir, deftere yazılmışsa ters kayıt ve yenisi (bugünkü kural). |
| Geçmiş gider | Kayıt no, yoksa satırın içeriği | Ters kayıt ve yenisi. |

"İşlem görmüş": açık kaleme tahsilat ya da ödeme eşlenmiş; partiden satış, sayım farkı ya da imha çıkmış; çek tahsil, ciro ya da karşılıksız; krediye ödeme yapılmış.

## 6. Teknik tasarım

### 6.1 Kod yapısı

```
crates/server/src/transfer/        (aktarım)
  model.rs      dosyanın tipli hali: Transfer { info, products, parties, … }
  columns.rs    sayfa ve sütun tanımları (ad, zorunlu mu, tür, açıklama) — tek kaynak
  read.rs       xlsx → Transfer; satır hataları (calamine)
  template.rs   boş şablon, örnek dosya, işaretli hata dosyası, dışa aktarım (rust_xlsxwriter)
  apply.rs      Transfer → veritabanı; ön izleme = aynı iş + geri alma
  opening.rs    dosya açılışları: yazma, karşılaştırma, ters kayıtla değiştirme
  history.rs    geçmiş satışlar ve giderler (old_program/history.rs'ten genelleşir)
  old_program.rs  eski programın yedeği → Transfer (old_program/source.rs'i kullanır)
```

- `columns.rs` tek kaynaktır: şablon, okuyucu ve Açıklama sayfası buradan üretilir. Sütun eklemek bir satır değişikliğidir.
- `apply.rs`, bugünkü `old_program/mod.rs` içindeki kart, arşiv, banka ve demirbaş kodunun genel halidir. Açılış yazımı `opening.rs`'teki bugünkü hesap kurallarını (stok maliyet dağıtımı, açılış günü kuru) yeniden kullanır.
- Okuma için sunucuya `calamine` eklenir (`migrate-legacy`'de zaten var). Yazma için `rust_xlsxwriter` zaten var; açılır listeler `DataValidation` ile.
- Yükleme sınırı bugünkü gibi 64 MB.

### 6.2 Veritabanı

- `import_links (kind, key text, target_id)`: dosyadaki kodun Dirhem kaydı. `legacy_links` buraya taşınır (eski kimlik metne çevrilir; eski program çevirici aynı anahtarı üretir, var olan kartlar yeniden eşlenir).
- `opening_proposals` kalkar (öneri yerine dosya).
- Açılış fişleri `source_type = 'opening'` olarak kalır; dosyadan gelenler kendi kaynak kimliğiyle (sayfa başına) ayrılır.
- Yeni açılış türleri: çek (`cheques` satırı portföyde, 101 ↔ 500), kredi (`loans` + kalan taksitler; kullandırım fişi yerine 300/400 ↔ 500), diğer bakiyeler (hesap ↔ 500).

### 6.3 Çeviriciler (Faz 10.3)

- Eski program: sunucuda, `.dump` yüklenince. Ayrıca "Excel olarak indir": ofis dosyayı düzeltip yeniden yükler. Bundan sonra düzeltilmiş yedek elle hazırlanmaz.
- Logo Tiger/Go, Netsis, Linasoft: geliştiricinin bilgisayarında komut satırı aracı (`migrate-legacy` crate'i `dirhem-aktarim` olur): `dirhem-aktarim logo <kaynak> -o firma.xlsx`. Örnek veri gelince yazılır.
- Bugünkü dört Excel'lik eski araç (`dirhem-migrate-legacy import`) kalkar; işi yeni dosya görür.

## 7. İş sırası

Her adım bitince commit, sürüm ve Pi'ye kurulum.

**Durum:**
- 7.1 bitti (30.11.2026): `server/src/transfer` (`cells`, `model`, `read`, `validate`, `template`, `sample`), sayfa `/aktarim` (şablon, örnek dosya, denetim).
- 7.2 bitti (30.11.2026): `apply` (kartlar, kurlar, müşteri fiyatları, geçmiş faturalar ve kalemleri, numara devri), göç 0030 (`import_links`, `legacy_invoice_lines.unit_cost`), "Aktar…". Karar: eski programın yedeği bu yola taşınmadı. Kullanıcı 27.11.2026'da "Bu import sürekli olmayacak. Üzerinde çok emek harcama." dedi; ilk müşterinin geçişi o sayfayla bitti. `/eski-program` olduğu gibi kalır; yeni firmalar `/aktarim` kullanır. Yedeği Excel'e çeviren araç gerekirse çeviricilerle (6.3) yazılır.
- 7.3 bitti (30.11.2026): `transfer/opening.rs`, göç 0031 (`transfer_openings`, `opening_items.source_id`). Sayfa başına bir açılış fişi; satırların özeti aynıysa yazılmaz; değiştiyse ve işlem görmediyse eski fiş ters kayıtla kapanır (açık kalemler silinir, eski partilerin stoğu eksi açılış hareketiyle sıfırlanır), yenisi yazılır. Stok maliyeti açılış sayfasının dağıtım kuralıyla (`opening::plan_stock`). Kontrol sayfası dosyanın açılış toplamlarıyla karşılaştırılır; tutmayan satır uyarıdır.
- 7.4 bitti (30.11.2026): çekler (portföy kartı, 101 ↔ 500; tahsil ve ciro bugünkü gibi), krediler (kredi kartı kalan anapara ve kalan taksitlerle, kullandırımı geçiş günü tarihli; fiş kullandırımın kaynağıyla yazılır, anapara hesabı ↔ 500; kredi ekranındaki ödeme ve iptal bugünkü gibi), diğer bakiyeler (hesap ↔ 500). Alan modelinde `OpeningBalances.loans` ve `accounts`. Açılış durumunda yeni tür `OpeningKind::Other`.
- 7.5 bitti (30.11.2026): `transfer/history.rs`. Geçmiş satışlar Bilgi'de "evet" ise eski programdaki kuralla deftere (600 ↔ 500, maliyet 621 ↔ 500); maliyet kalemin birim maliyetinden, olmayan malın payına oran (Bilgi'deki ya da dosyada maliyeti bilinen kalemlerden; birim hatası olan kalemler sayılmaz); yalnız hizmet satan faturanın maliyeti yoktur. "hayır" yazılınca yazılmış fişler geri alınır. Geçmiş giderler satır içeriğinin özetiyle (`import_links`, `past_expense`); dolu sayfa geçmiş giderlerin tamamıdır: silinen ya da değişen satırın eski kaydı ters kayıtla iptal edilir. Maaş yalnız TL; KDV deftere girmez, nota yazılır.
- 7.6 bitti (30.11.2026): sayfa `/aktarim` üç bölümdür: 1. Şablon, 2. Dosyayı denetle (seçilince ön izleme), 3. Aktar (onay penceresi); aktarımdan sonra "Sonraki işler". "Hataları dosyada işaretle": dosya hatalı hücreleri kırmızı, uyarıları sarı ve notlu olarak geri iner; ilk sayfa "Dirhem hataları" (okuyucu bu sayfayı okumaz). Yardım metni, e2e (`e2e/transfer.test.cjs`) ve 390 px denetimi. `/eski-program` kaldı (bkz. 7.2).
- 7.8 bitti (30.11.2026): göç 0032 `legacy_payments` (salt okunur arşiv, satır içeriğinin özetiyle; dolu sayfa arşivin tamamıdır). Cari ekstresi (`Statement.history`) devrin üstünde "Geçiş öncesi" bölümü: eski faturalar (iptal edilmemiş, KDV dahil) ve geçmiş tahsilat/ödemeler; bakiyeye girmez. Denetim: tahsilatı olan müşteride geçmiş faturalar − tahsilatlar açık alacak kalemleriyle karşılaştırılır, fark uyarıdır. Cari sayfasındaki "Eski faturalar" bağlantısı zaten vardı. PDF ekstre geçiş öncesini göstermez.
- 01.12.2026: "Geçmiş alışlar" sayfası. Göç 0035 `legacy_purchases` (salt okunur arşiv, `legacy_payments` gibi), `GET /api/v1/legacy-purchases`, alış faturaları listesinde "eski program" kartları. Dışa aktarım geçiş öncesi alışları (Dirhem'de kesinleşenler ve arşivdekiler) bu sayfaya yazar. Neden: ilk müşteri "Yerel alış faturaları yok" dedi; eski alışlar yalnız açılış stoğunda ve tedarikçi bakiyesinde görünüyordu.
- 7.7 bitti (30.11.2026): "Tüm verimi indir" (`transfer/export.rs`, `GET /api/v1/transfer/export`). Bugünkü durum, geçiş günü yarın: kartlar, kasa/banka bakiyeleri, açık faturalar ve açılış kalemleri, stoktaki partiler (EUR maliyetle), portföy çekleri, kalan anaparalı krediler ve ödenmemiş taksitler, demirbaşlar, öteki bilanço hesaplarının TL bakiyeleri, müşteri fiyatları, arşiv (eski ve Dirhem satış faturaları, tahsilat/ödemeler), kurlar ve Kontrol toplamları. Gelir/gider hesapları girmez: boş kurulumda bilanço hesapları aynıdır, dönemin sonucu açılış hesabına düşer. Dosyaya giremeyenler (eşlenmemiş avans, cari isteyen öteki hesaplar) Bilgi'nin notundadır. Dışa aktarım dosyası kayıtları olan kuruluma yüklenmez (denetim hatası). Kodlu carilerde aynı unvan artık uyarıdır. Test: örnek dosya aktarılır, dışa aktarılır, boş kurulum denetiminde hata yok. İlk müşterinin `/eski-program` sayfası 7.2'ye kadar bugünkü gibi çalışır.

| Adım | İş | Boy |
|---|---|---|
| 7.1 | `columns`, `model`, `read`, `template`: şablon ve örnek dosya indirilir, dosya yüklenip yalnız denetlenir (yazma yok). | O |
| 7.2 | `apply`: kartlar, kasa/banka kartları, demirbaşlar, müşteri fiyatları, geçmiş faturalar ve kalemleri, numara devri. `import_links`. Eski program yedeği `Transfer`'e çevrilip bu yoldan geçer; bugünkü fixture ile sonuçlar aynı kalır. | B |
| 7.3 | Açılış: kasa/banka bakiyesi, açık kalemler, stok. Sayfa başına fiş, yeniden yüklemede değiştirme, işlem görmüş satır kilidi. Kontrol sayfası. | B |
| 7.4 | Yeni açılışlar: çek, kredi ve taksitleri, diğer bakiyeler. | O |
| 7.5 | Geçmiş: satışlar deftere (maliyet kalemden, yoksa ürünün açılış maliyetinden, yoksa oran), giderler, maaş ve primler. | O |
| 7.6 | Sihirbaz `/aktarim` (4 adım), hataları işaretli dosya, yardım metinleri (`help_text.rs`), e2e ve 390 px denetimi. Eski sihirbaz kalkar. | O |
| 7.7 | Dışa aktarım: "Tüm verimi indir" aynı biçimde. Gidiş-dönüş testi. | K–O |
| 7.8 | Cari geçmişi: geçmiş tahsilat ve ödemeler sayfası; ekstrede devrin üstünde eski hareketler; cari sayfasında eski faturalar. | O |

K: küçük, O: orta, B: büyük.

## 8. Testler

- Okuyucu: her sütun türü için doğru ve yanlış değer; hata metni sayfa, satır ve sütunu söyler; bütün hatalar bir defada gelir.
- Örnek dosya boş bir veritabanına aktarılır; sayılar ve açılış toplamları beklenen değerlerdir.
- Aynı dosya ikinci kez: hiçbir kayıt değişmez.
- Düzeltilmiş dosya: yalnız farklı satırlar değişir; açılış fişi ters kayıtla değişir.
- İşlem görmüş satır: tahsilatı olan açık kalem ve satılmış parti değişmez; hata gelir.
- Herhangi bir hata: hiçbir şey yazılmaz.
- Eski program fixture'ı (`tests/fixtures/eski-program.dump`): yeni yoldan aynı kartlar, arşiv ve geçmiş kayıtlar.
- Gidiş-dönüş (7.7): dışa aktarılan dosya boş kuruluma yüklenince mizan aynıdır.
- Gerçek dosyalar `documents/` içinde kalır; testlerde yalnız sahte veri.

## 9. Kabul ölçütleri

- Ofis bir dosyayı Excel'de doldurur, yükler, hataları sayfa ve satırıyla görür, düzeltir, tek onayla aktarır.
- Aktarımdan sonra cari bakiyeleri, kasa/banka, stok bedeli, çekler ve kredi Kontrol sayfasıyla tutar.
- Aynı dosyanın ikinci yüklemesi hiçbir şeyi değiştirmez.
- Eski programın yedeği aynı yoldan geçer; ilk müşterinin verisi değişmez.
- Dışa aktarılan dosya boş kuruluma yüklenince aynı mizan çıkar.

## 10. Geçiş günü (tek seferde)

1. Prova: dosya hazırlanır ve Dirhem'de ön izlenir. Ön izleme yazmaz; istenen kadar tekrarlanır.
2. Geçiş günü önerisi ayın ilk günüdür. Önceki ay eski programda kapanır. Depo sayılır.
3. Son dosya: sayım (Stok), gün sonu bakiyeleri (Kasa ve banka, Açık kalemler, Çekler, Krediler), eski programın raporlarından Kontrol sayfası.
4. Yükle, ön izle, aktar. Kontrol karşılaştırması tutmuyorsa farkı bul; dosyayı düzelt, yeniden yükle.
5. Matbu deneme baskısı. İlk fatura Dirhem'den.

## 11. Riskler

- Kaynak programın verisi kirli olabilir (yanlış para birimi, eksik maliyet). Dosya bunu ofisin gözü önüne koyar; çevirici tahmin ettiği değeri "Tahmini" işaretler.
- Excel'in kendi biçimlendirmesi (tarih yerine metin, binlik ayırıcı) okumayı bozabilir. Okuyucu iki biçimi de kabul eder; tanımadığını satır hatası olarak söyler.
- "Hataları dosyada işaretle" dosyayı yeniden yazar; ofisin renkleri ve formülleri kaybolur. Notta söylenir.
- Büyük dosya (10.000+ satır) Pi'de yavaş olabilir. 7.2'de 20.000 satırlık sahte dosyayla ölçülür.

## 12. Açık sorular

Bloklamayan sorularda varsayılanla ilerlenir.

| # | Soru | Varsayılan |
|---|---|---|
| 1 | Dosyadaki değer Dirhem'de değiştirilmiş bir kartın üstüne yazsın mı? | Evet, dolu hücre yazar; ön izleme her değişen alanı gösterir. |
| 2 | Herhangi bir Excel listesini (ör. Logo'nun cari listesi) şablona çeviren sütun eşleme ekranı gerekir mi? | Şimdilik hayır; çeviriciler geliştiricide. Kendi kuranlar isterse sonra. |
| 3 | Eski program sayfası ayrı kalsın mı? | Hayır; `/aktarim` içinde bir kaynak olur. |

Müşavire (fazlar/README.md, soru 17): diğer bakiyeler sayfası ve 500 farkı; devam eden kredinin açılışı (300/400 ↔ 500); portföydeki çekin açılışı (101 ↔ 500); demirbaşın birikmiş amortismanı açılışta yazılsın mı (257).
