# Fazlar

[PLAN.md](../../PLAN.md) bölüm 9'daki yol haritasının iş listelerine bölünmüş hali. Her faz belgesi aynı yapıdadır: amaç, ön koşullar, işler, kabul ölçütleri, testler, riskler, bu fazda olmayanlar.

Kapsamın kaynağı PLAN.md'dir. Bu belgeler yeni özellik eklemez; planı yapılacak sıraya dizer.

## Fazlar

| Faz | Amaç | Durum (24.11.2026) |
|---|---|---|
| [0. Altyapı ve denemeler](faz-0-altyapi.md) | Pi'de çalışan boş arayüz, ofis ağından erişim, gece yedekleri. En riskli iki parça (telefonlardan HTTPS ile erişim, matbu baskı) denenmiş. | Sürüyor |
| [1. Çekirdek](faz-1-cekirdek.md) | Kartlar girilebiliyor, muhasebe motoru testli. | Tamamlandı; müşavir incelemesi bekliyor |
| [2. Ofis işlemleri ve geçiş](faz-2-ofis-islemleri-ve-gecis.md) | Mevcut programın yerini alıyor. | Yazılım tamam; iade ve ödünç müşavir cevabını, canlıya geçiş Pi provasını bekliyor |
| [3. Teklif, telefon ve haftalık rapor](faz-3-teklif-telefon-haftalik-rapor.md) | Günlük işlerin tamamı programda. | Yazılım tamam; müşavir soruları bekliyor |
| [4. Raporlar](faz-4-raporlar.md) | Yönetim raporları ve müşavir paketi. | Yazılım tamam; gerçek veriyle gözden geçirme bekliyor |
| [5. Borç/alacak+](faz-5-borc-alacak.md) | Vade hatırlatmaları, kur değerlemesi, yıl sonu. | Yazılım tamam; müşavir ve kullanıcı teyidi bekliyor |
| [6. İhtiyaç olursa](faz-6-ihtiyac-olursa.md) | Ertelenen konular. | Planlanmadı |
| [7–14. Açık kaynak ve servis](../acik-kaynak-plani.md) | Kod açılır; orta ölçekli şirketler ücretsiz kullanır; gelir kurulum, aktarım ve servisten. | Plan (28.11.2026) |

**MVP = Faz 0–2.** Faz 2 bittiğinde program canlıya geçer ve mevcut programın yerini alır.

## Sıra ve bağımlılık

```
Faz 0 ──► Faz 1 ──► Faz 2 (MVP, canlıya geçiş) ──┬──► Faz 3
                                                 ├──► Faz 4
                                                 └──► Faz 5
Faz 6: sırasız; ihtiyaç doğunca
```

- Faz 0, 1 ve 2 sırayla yapılır.
- Faz 3, 4 ve 5 birbirine bağlı değildir; hepsi Faz 2'ye dayanır. Planlanan sıra 3 → 4 → 5.
- Faz 6'daki konular bir faz değil, bekleyen işler listesidir.

## Mali müşavirin cevapları hangi fazı bekletiyor

Sorular PLAN.md bölüm 1.1'de. Cevap gelene kadar her konu ayar olarak tasarlanır ve varsayılanla ilerlenir.

| # | Soru | Beklettiği yer |
|---|---|---|
| 1 | Kur türü (alış/satış/efektif) ve hangi günün kuru. Kaynak 09.12.2026'dan beri KKTC Merkez Bankası. | Faz 1'de ayarla başlanır. **Faz 2 başlamadan cevap gerekli.** |
| 2 | Kur farkının kaydı | **Faz 2 başlamadan cevap gerekli** (tahsilat ve eşleştirme). Dönem sonu değerleme: Faz 5. |
| 3 | İthalat KDV'si, beyanname dökümü | **Faz 2 başlamadan cevap gerekli** (ithalat, KDV dökümü). |
| 4 | Hesap planı ve kodlar | Faz 1 (hesap eşlemeleri, gider hesapları). Başlangıç planıyla ilerlenir. |
| 5 | İade: iptal mi, iade faturası mı | Faz 2 (iptal ve iade kuralı). |
| 6 | Ödünç malın kaydı | Faz 2 (ödünç mal). |
| 7 | Demirbaş, hediye, kongre destekleri | Faz 2 (gider kategorileri, hediye), Faz 3 (demirbaş). |
| 8 | Hangi ithalat masrafları maliyete girer | Faz 2 (masraf dağıtımı). |
| 9 | Müşavire verilecek dökümler ve biçimi | Faz 4 (müşavir paketi). |
| 10 | KKTC Tek Düzen uyumu: 7/A mı 7/B mi, kredinin kur zararı, 692, 92/2026 kararnamesi, %10 / %20 KDV | Bekletmiyor; varsayılanlar [kktc-tekduzen-uyumu.md](../kktc-tekduzen-uyumu.md) belgesinde. |
| 11 | Geçiş gününden önce gelmiş ve ödenmiş giderler (yemek, elektrik, telefon, kira) Dirhem'e gider olarak girilsin mi? Girilecekse karşı hesap ne olsun (kasa açılış bakiyesinde zaten düşülmüş)? | Bekletmiyor. 28.11.2026'dan beri: ofis kuruluştan beri kâr/zarar istedi; eski programdan maaş, sigorta ve ihtiyat sandığı primleri ve giderler eski tarihleriyle gider olarak girer, karşı hesap 500 (açılış). Kasa, banka ve cari bakiyeleri değişmez; hâlâ ödenmemişse açık kalem ayrıca girilir. Satışlar ve satılan malın maliyeti: Q16. |
| 12 | Eski programda "hibe/devir" ile girilmiş, değeri belirlenmemiş demirbaşlar (araç, bilgisayar, telefon, yazıcı, mobilya): değeri ne olsun, nasıl kaydedilsin? | Bekletmiyor. Eski programdan aktarımda alınmadı (Dirhem'de demirbaşın bedeli zorunlu); değer gelince Demirbaşlar ekranından girilir (27.11.2026). |
| 13 | Açılış stoğunun maliyeti: eski programda maliyeti olmayan ilk stok (29.08.2026 aktarımı) için toplu tahmini bedel ne olsun? Aynı ürünün sonraki alışındaki maliyetle tahmin uygun mu? | Bekletmiyor. Varsayılan: maliyeti bilinen parti o maliyetle, aynı ürünün başka alışı varsa onun maliyetiyle (tahmini), kalanlar toplu bedelden "adet × tipik fiyat" oranında (tahmini) açılır (27.11.2026). |
| 14 | İthalat dosyasına bağlı yabancı tedarikçi faturasının kalemleri KDV'siz (%0) mi girilsin? İthalat KDV'si gümrükte ödendiği için faturada KDV yoksa tedarikçi borcu KDV'siz olur; ürün kartındaki oranla (%5) girilince borç KDV kadar şişiyor. | Bekletmiyor. Varsayılan: dosyaya bağlı faturada kalemler %0 gelir, kullanıcı değiştirebilir; gümrükte ödenen KDV masraf olarak girilir (27.11.2026, arayüz incelemesi). |
| 15 | Geçiş öncesi gelir tablosu kalemleri (Q11): (a) 500 karşı hesabı uygun mu, ayrı bir "geçmiş yıllar" hesabı mı (570/580)? (b) Eski giderlerde KDV ayrılmadı: müşavirden gelen satırlar KDV hariç, elle girilenler KDV dahil. (c) 01.08.2026'da peşin ödenen yıllık kira (12 ay) tek seferde gider yazıldı; aylara bölünsün mü (180)? (d) Primler kuruma ödenen toplamla (çalışan + işveren payı) gider yazıldı; maaş gideri net maaştır. (e) Yeni gider kategorilerinin hesapları: akaryakıt, reklam, temsil 760; ötekiler 770. | Bekletmiyor. Varsayılanlar yandaki gibi; hepsi Giderler → Kategoriler'den ya da kayıt iptal edilip yeniden girilerek değişir (28.11.2026). |
| 16 | Geçiş öncesi satışlar (eski programın faturaları): (a) iptal edilmemiş fatura KDV hariç tutarıyla, kendi tarihi ve o günün kuruyla 600 alacak / 500 borç yazıldı; alacak ve stok açılış bakiyelerinde olduğu için 120 ve 153'e dokunulmadı. Uygun mu? (b) Satılan malın maliyeti bilinmiyor (faturaların çoğunda kalem yok): brüt kâr yöntemiyle satış × oran, 621 borç / 500 alacak. Oran eski programda maliyeti bilinen kalemlerden hesaplandı (birim maliyeti satış fiyatının %10'undan az ya da 1,5 katından çok kalemler sayılmadı); hizmet satışına maliyet yazılmadı. Ofis fatura satırlarının dökümünü verecek; gelince maliyet ürün bazında hesaplanır ve kayıtlar yeniden yazılır. | Bekletmiyor. Varsayılanlar yandaki gibi (28.11.2026). |
| 17 | Aktarım dosyasıyla açılış ([aktarim-dosyasi.md](../aktarim-dosyasi.md)): (a) kasa, banka, cari, stok, çek ve kredi dışındaki bilanço hesapları ("Diğer bakiyeler") müşavirin mizanından girilir, karşılığı 500; kalan fark da 500'e düşer. Uygun mu? (b) Devam eden banka kredisi: kalan anapara 300/400 alacak, 500 borç (kullandırım bankaya yeniden girmez). (c) Portföydeki müşteri çeki: 101 borç, 500 alacak. (d) Demirbaşın birikmiş amortismanı açılışta yazılsın mı (257)? | Bekletmiyor. Varsayılanlar yandaki gibi; (d) yazılmaz, demirbaş bugünkü gibi yalnız listeye girer (30.11.2026). |
| 18 | Masraf fişinde KDV ([göç 0034](../../migrations/0034_expense_category_vat.sql)): (a) Gider kategorilerine 2025 KDV Oranları Tüzüğü'ne göre oran verildi: yemek %5, akaryakıt %10, elektrik %10, reklam %10, araç bakım ve onarım %16, tamir, ofis, müşavirlik, dışarıdan hizmet %16, kira %0, su %0; banka, sigorta primi, vergi ve harç, meslek odası KDV'siz. 2026 için yeni tüzük var mı, oranlar doğru mu? (b) Küçük faturalarda KDV ayrıca yazılmıyor, yalnız "KDV dahil" ya da hiç yazmıyor (akaryakıt 3.450 TL, yemek 1.890 TL). Program KDV'yi toplamın içinden hesaplayıp 191'e alıyor. Bu KDV indirilebilir mi, yoksa tamamı gider mi ("KDV indirilmez")? (c) Yemek ve temsil giderinin KDV'si indirilebilir mi? | Bekletmiyor. Varsayılan: oran kategoriden, KDV indirilir; fişte "KDV indirilmez" işaretlenebilir, oranlar Giderler → Gider kategorileri'nden değişir (01.12.2026). |
| 19 | Eski programda aynı alım hem demirbaş hem gider olarak kayıtlı: üç ofis lambası (29.09.2026, belge 19351, 19357, 19358) ve bir telefon (09.09.2026, belge 14708). Giderler geçiş öncesi gider olarak deftere girdi ("Ofis" kategorisi, 770); demirbaş kartları yalnız listede, muhasebe kaydı yok. (a) Bu alımlar demirbaş mı (255, amortisman) yoksa gider mi? (b) Demirbaşsa gider kaydı iptal edilip 255'e mi yazılsın? | Bekletmiyor. Varsayılan: kayıtlar olduğu gibi kalır; demirbaş kartının para birimi ve bedeli ofis tarafından faturadan düzeltilir (01.12.2026). |
| 20 | KKTC uyum incelemesi (09.12.2026): kur türü (alış, satış ya da efektif satış), bedelsiz verilen malın KDV'si, üretimde 152 / 730, işletme sahibinin borcu 131, yıl sonucunun devri 570 mi 500 mü. Sorular [kktc-tekduzen-uyumu.md](../kktc-tekduzen-uyumu.md) 6–10. | Bekletmiyor. Varsayılanlar: döviz alış; hediyede KDV yok; 153 / 731; 331; 570 / 580 (09.12.2026). |

## Bir faz ne zaman biter

1. İş listesindeki bütün maddeler işaretlenmiştir.
2. Kabul ölçütlerinin her biri Pi'deki test ortamında denenmiştir.
3. `cargo test --workspace` geçer, `cargo clippy --workspace --all-targets -- -D warnings` temizdir.
4. Faz belgesi ve PLAN.md güncel durumu gösterir.

Faz 2 için ek koşul: geçiş test ortamında prova edilmiş, canlıya alınmış ve iki haftalık paralel çalışma tamamlanmıştır.

## İş listelerini okuma

- `- [x]` tamamlandı, `- [ ]` yapılmadı.
- Madde sonunda **(sürüyor)** yazıyorsa üzerinde çalışılıyor.
- Parantez içindeki ad dokunulan yeri gösterir: `domain`, `api-types`, `server`, `web`, `migrations`, `deploy`, ya da tablo adı.
- **(kullanıcı)** yazan işler geliştirici dışında birinin yapacağı işlerdir: donanım alımı, hesap açma, müşavire soru iletme.
