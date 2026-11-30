# Geçiş el kitabı

Mevcut programdan Dirhem'e geçişin adımları ([Faz 2](fazlar/faz-2-ofis-islemleri-ve-gecis.md) 3.12–3.14). Önce test ortamında en az iki kez prova yapılır; gerçek geçiş bir hafta sonu, aylık sayımla aynı gün yapılır; ardından iki hafta iki program birlikte kullanılır.

Komutlar geliştirme bilgisayarında, depo kökünde çalıştırılır. Pi'ye `ssh dirhem.local` ile bağlanılır (ad çözülmüyorsa `DIRHEM_HOST=<ip>`).

## 1. Hazırlık

- [ ] Pi açık ve aynı ağda; RTC pili takılı (saat kaymasın).
- [ ] Gece yedeği çalışıyor: `ssh dirhem.local ls -l /var/backups/dirhem` son gecenin dosyasını gösterir.
- [ ] Kurulum güncel: `deploy/setup-pi.sh` (kur çekme zamanlayıcısı ve belge eki dizini dahil).
- [ ] Mevcut programın yedeği (`pg_dump --format=custom` ile alınmış `.dump` dosyası). 27.11.2026'dan beri aktarım bu dosyayla, Dirhem'in "Ayarlar → Eski programdan aktarım" sayfasından yapılır; Pi'ye bağlanmak gerekmez. Eski dört Excel dışa aktarımı (`Musteriler_*` …) ve `legacy-import.sh` yalnız yedek yoksa kullanılır. Dosyalar `documents/` altında durur; bu klasör depoya girmez.
- [ ] Temizlik listesi okunmuş: `cargo run -p dirhem-migrate-legacy -- report documents`. Kodsuz ürünler, eksi stoklar, test faturaları ve boş müşteri bilgileri kullanıcıyla gözden geçirilir.
- [ ] Toplu alımın tahmini bedeli ve ürünlerin tipik satış fiyatları (yoksa liste fiyatı) hazır.

## 2. Prova (test ortamı)

> **25.11.2026:** Pi'deki test ortamı kaldırıldı. Bu bölüm o düzene göre yazıldı; prova artık geliştirme bilgisayarındaki veritabanında yapılır (`cargo run -p dirhem-migrate-legacy -- import documents --as ali --apply`, bkz. [isletim.md](isletim.md)). `deploy/deploy.sh` artık değer almaz, `dirhem-yonetici-ekle --test` ve `legacy-import.sh test` yoktur.

1. Sürümü kur: `deploy/deploy.sh test`.
2. Tarayıcıda `https://dirhem.local:8443` (sarı "TEST ORTAMI" şeridi görünür). Yönetici yoksa: `ssh dirhem.local sudo dirhem-yonetici-ekle --test ali "Ali …"`.
3. **Firma ayarları:** unvan, vergi bilgileri, kur türü ve günü, SKT eşikleri, fatura kalem sınırı, ithalat KDV'si.
4. **Kasa ve banka hesapları:** her para birimi için ayrı (ör. "Kasa TL", "İş Bankası EUR").
5. **Ürün, müşteri ve geçmiş faturalar:**
   ```sh
   deploy/legacy-import.sh test documents ali            # ne yazılacağını gösterir
   deploy/legacy-import.sh test documents ali --apply    # yazar
   ```
   Araç Pi'ye geçici olarak kopyalanır; iş bitince dosyalar Pi'den silinir. Program fatura numarası eski programdan devam eder.
6. **Eksikleri tamamla:** müşterilerin adresleri ve vergi numaraları, tedarikçiler, ürünlerin KDV oranı ve SKT takibi (Cariler, Ürünler).
7. **Açılış** ("Ayarlar → Açılış (geçiş günü)"): sıradaki fatura numarasını kontrol et; kasa ve banka bakiyeleri; ödenmemiş faturalar ve borçlar (açık kalemler); açılış stoğu (sayım listesi, toplam bedel, "Dağıtımı göster", sonra "Açılış stoğunu gir").
8. **Karşılaştır:**
   - müşteri ve ürün sayıları aktarım raporuyla,
   - para birimi bazında geçmiş fatura toplamları eski programla,
   - "Vade ve bakiyeler" eski programdaki cari bakiyelerle,
   - "Stok" sayım listesiyle.
9. **Deneme işleri:**
   - fatura kes ve matbu forma bas ("Baskı denemesi" ile hizayı ayarla),
   - tahsilat gir; alış ve ithalat dosyası aç;
   - bir faturayı iptal edip yeniden kes;
   - ay sonu KDV dökümüne bak.
10. **Sıfırla ve tekrarla** (ikinci prova). 30.11.2026'dan beri arayüzden: "Ayarlar → Verileri sil" bütün kayıtları siler; kullanıcılar, firma ayarları, baskı hizası, gider kategorileri ve kurlar kalır. Dirhem silmeden önce yedek alır (`/var/lib/dirhem/files/silme-oncesi/dirhem-silmeden-once-….dump`, son 10 tanesi saklanır; gece yedeğinin `files.tar.gz`'sine de girer). Geri dönmek için bu dosya `pg_restore` ile yüklenir. Eski yol:
    ```sh
    ssh dirhem.local 'sudo systemctl stop dirhem-test && sudo -u postgres dropdb dirhem_test'
    deploy/setup-pi.sh            # boş test veritabanını yeniden açar
    deploy/deploy.sh test         # göçleri uygular
    ```

Provada çıkan her sorun düzeltilip ikinci prova temiz geçmeden canlıya geçilmez.

## 3. Kullanıcı eğitimi

Test ortamı kaldırıldı (25.11.2026); eğitim geçişten önce, canlı veritabanı sıfırlanmadan yapılır. Gerçek gibi işlerle:
- satış: fatura, kalem seçimi, fiyat önerisi, matbu numara, baskı;
- tahsilat ve çek; alış ve ithalat dosyası;
- sayım (telefonda); hediye ve imha;
- iptal ve düzelterek yeniden kesme (yönetici).

Test ortamındaki kayıtlar gerçek değildir; canlıya taşınmaz.

## 4. Geçiş günü (hafta sonu, aylık sayımla)

1. Eski programda son işler kapanır; eski programın yedeği yeniden alınır (yeni tarihli `.dump`).
2. Depo sayılır (aylık sayım): ürün, SKT, adet.
3. `deploy/release.sh` ve Pi'de "Şimdi denetle" (ya da ağdan `deploy/deploy.sh`); sürüm provadaki sürümle aynı olmalı.
4. Firma ayarları ve kasa/banka hesapları (provadaki gibi).
5. "Ayarlar → Eski programdan aktarım": yedeği seç, "Ön izle"; sayıları eski programla ve "Kontrol edin" listesini oku; "Aktar…". Aynı ya da daha yeni yedek yeniden yüklenebilir: var olan kayıt ikinci kez eklenmez.
6. Açılış: kasa ve banka bakiyeleri (ekstreden); açık kalemler ve stok kutularında "Eski programdan doldur", sonra sarı notlu satırları düzelt: tedarikçi borçlarını ekstreyle karşılaştır, SKT'si boş satırlara sayımdaki SKT'yi, maliyeti boş satırlar için toplu bedeli yaz, sayımla adetleri düzelt.
7. Matbu forma bir deneme baskısı; sıradaki matbu numarayı yazıcıdaki formla karşılaştır.
8. Pazartesi ilk fatura Dirhem'den kesilir.

## 5. İki hafta paralel çalışma

Her akşam:
- günün faturaları iki programda da var mı; para birimi bazında toplamlar aynı mı;
- tahsilatlar ve cari bakiyeler ("Vade ve bakiyeler");
- stok: satılan ürünlerin kalan adetleri.

Fark çıkarsa nedeni bulunur ve not edilir; Dirhem'deki düzeltme iptal ve yeniden kesmeyle yapılır.

## 6. Eski programın kapatılması

İki haftanın sonunda farklar kapanmışsa eski program salt okunur bırakılır; son dışa aktarım ve veritabanı yedeği arşivlenir. Ay sonunda KDV dökümü müşavire verilir ve dönem kilitlenir.
