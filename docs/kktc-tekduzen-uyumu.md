# KKTC Tek Düzen Hesap Planı uyumu

Programın muhasebe kayıtları KKTC Gelir ve Vergi Dairesi'nin **Tek Düzen Hesap Planı Kılavuzu**'na göre düzenlendi (25.11.2026).

- **Kaynak:** [KKTC Tek Düzen Hesap Planı Kılavuzu](https://www.vergi.gov.ct.tr/sites/default/files/KKTC%20TEKD%C3%9CZEN%20HESAP%20PLANI.doc), Gelir ve Vergi Dairesi. 2000 mali yılından beri geçerli, 111 sayfa. Bir kopyası: [mevzuat/KKTC-Tek-Duzen-Hesap-Plani-Kilavuzu.doc](mevzuat/KKTC-Tek-Duzen-Hesap-Plani-Kilavuzu.doc).
- **KDV oranları:** [2025 Yılı Katma Değer Vergisi Oranları Tüzüğü](https://vergi.gov.ct.tr/sites/default/files/2025%20Katma%20De%C4%9Fer%20Vergisi%20Oranlar%C4%B1%20T%C3%BCz%C3%BC%C4%9F%C3%BC.pdf). Tüzükteki oranlar %0, %5, %10, %16 ve %20.

Resmi defterler müşavirde kalır (PLAN.md 1). Program ön muhasebe tutar. Kılavuza uyumun amacı, müşavirin programın yevmiyesini ve mizanını olduğu gibi okuyabilmesidir.

## Kılavuzla zaten uyumlu olanlar

- **Hesap kodları:** Programın kullandığı her hesap kılavuzun hesap planında aynı kod ve anlamla yer alır.
- **Para birimi:** Kılavuza göre "Muhasebe işlemleri ulusal para birimine göre yapılır". Fiş dengesi TL'de kurulur; EUR yalnızca yönetim raporları içindir.
- **Gelir tablosu düzeni:** Kâr/zarar raporu kılavuzdaki gelir tablosunun sırasını izler: brüt satışlar, indirimler, satışların maliyeti, faaliyet giderleri, diğer faaliyet gelir ve giderleri, finansman giderleri, olağandışı gelir ve giderler.
- **KDV:** Tüzük, tıbbi alet ve cihazlar ile "laboratuvarlarda teşhise yönelik kullanılan malzemeler" için %5 öngörür. Faturalardaki %5 / %16 / %0 dağılımı buna uyuyor.

## Bu düzenlemeyle değişenler

| Konu | Önce | Şimdi | Kılavuzdaki dayanak |
|---|---|---|---|
| Masraf ve maaş | Doğrudan 631 / 632 | 760 Pazarlama Satış ve Dağıtım Giderleri / 770 Genel Yönetim Giderleri | 7 grubu: 7/A seçeneği, giderler fonksiyon esasına göre. Ticaret işletmesi 7/A ile 7/B arasında seçim yapabilir. |
| Kredi faizi ve masrafı | 780 | 780 (değişmedi) | 780 Finansman Giderleri |
| Kredinin kur zararı | 656 Kambiyo Zararları | 780 Finansman Giderleri | 656: "Borçlanma ile ilgili kur farkları bu hesaba alınmaz, finansman gideri olarak muhasebeleştirilir." |
| Kâr/zarar raporunda 780 | Faaliyet giderleri | Finansman giderleri (faaliyet kârının altında) | Gelir tablosu: 66 Finansman Giderleri faaliyet kârından sonra gelir. |
| Yıl sonu: 7 grubu | Doğrudan 690'a kapanırdı | Yansıtma hesaplarıyla 6 grubuna aktarılır, sonra kendi içinde kapanır | 761 / 771 / 781 yansıtma hesapları |
| Yıl sonu: sonuç | 690 → 590 / 591 | 690 → 692 → 590 / 591 | 692 Dönem Net Kârı veya Zararı |

**Yıl sonu fişleri (31.12), sırayla:**

1. **7 grubunun yansıtılması:** 631 borç / 761 alacak, 632 / 771, 660 / 781. Tutar, gider hesabında biriken giderdir.
2. **7 grubunun kapanışı:** 761 borç / 760 alacak, 771 / 770, 781 / 780.
3. **Gelir tablosu hesaplarının kapanışı:** 6 grubu hesapları 690'a kapatılır.
4. **690'ın devri:** 690'ın bakiyesi 692'ye devredilir.
5. **Net sonuç:** 692, 590 Dönem Net Kârı'na ya da 591 Dönem Net Zararı'na aktarılır.

Aktarım eşlemeleri `cost_transfers` tablosunda durur (göç 0025). Müşavir 7/B seçeneğini isterse ya da farklı bir hesap kullanıyorsa eşlemeler değiştirilir; kod değişmez. Göçten önce 631 / 632'ye yazılmış kayıtlar yerinde kalır ve yıl sonunda onlar da 690'a kapanır.

Kur farkı raporu kredinin kur zararını da gösterir. 780'deki satırlardan yalnızca dövizli fişin TL satırı kur farkı sayılır; faiz ve masraf satırları kredinin kendi para birimindedir.

## Müşavirde kalanlar

Bunlar kılavuzda var, ama resmi defterde müşavirin yaptığı işler. Program bunları yapmaz:

- **Vergi karşılığı (691 / 370):** Program 691'i kullanmaz. Bu yüzden programdaki 590 vergi öncesi kârdır.
- **Amortisman (257, 770 / 796):** Demirbaşlar 255'te izlenir; amortisman ayrılmaz.
- **Kredinin kısa ve uzun vade ayrımı:** Kılavuza göre vadesi bir yılı aşan borç 400'e, bir yıl içinde ödenecek kısmı 303'e alınır. Programda bütün kredi 300'de izlenir.
- **KDV mahsubu:** Kılavuza göre ay sonunda 191 ile 391 mahsup edilir; ödenecek kısım 360'a, devreden kısım 190'a alınır. Program yalnızca KDV dökümünü hazırlar.
- **Sayım farkları (197 / 397):** Geçici hesaplardır. Nedeni bulunamayan fark yıl sonunda zarara ya da kâra aktarılır, ya da 199 karşılığı ayrılır.
- **Şüpheli alacak ve reeskont (128 / 129, 654):** Program bunları yapmaz.
- **Bilgisayar programının onayı:** Kılavuza göre muhasebe kayıtlarını bilgisayar programıyla tutan işletme, programını ve hesap planını Gelir ve Vergi Dairesi'ne bildirip onaylatmak zorundadır. Resmi defterler müşavirin programında tutulduğu için bu yükümlülük o program içindir. Bu programın kayıtları bir gün resmi defter olarak kullanılacaksa önce bu onay alınmalıdır.

## Müşavire sorulacaklar

Sade dille, iletilmeye hazır:

1. Giderleri 7 grubunda (760 pazarlama, 770 genel yönetim, 780 finansman) topluyoruz. Yıl sonunda bunları 761 / 771 / 781 üzerinden 631 / 632 / 660'a aktarıyoruz. Siz 7/A mı, 7/B mi kullanıyorsunuz?
2. Banka kredisinin kur zararını, kılavuzdaki 656 açıklamasına göre 780 Finansman Giderleri'ne yazıyoruz. Kur kârını 646'ya yazıyoruz. Uygun mu?
3. Yıl sonunda kârı 690'dan 692'ye, oradan 590'a aktarıyoruz. Vergi karşılığını (691) siz ayırıyorsunuz. Uygun mu?
4. 92/2026 sayılı Bilançoların Güncellenmesi Kararnamesi'ni uyguladınız mı? Uyguladıysanız 31.12.2025 tarihli stok değerleri değişmiş olabilir. O zaman programdaki açılış maliyetlerini sizin defterinizle karşılaştırmalıyız.
5. Ürün kartlarında %0, %5 ve %16 KDV seçilebiliyor. Bu işte %10 ya da %20 gerekir mi? Masraf fişine her oran zaten girilebiliyor.
