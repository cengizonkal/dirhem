# Faz 6: İhtiyaç olursa

**Durum (24.11.2026): planlanmadı.**

Kaynak: [PLAN.md](../../PLAN.md) bölüm 5.3, 9, 12.

## 1. Amaç

Ertelenen konuların listesi. Bu bir faz değil, bekleme listesidir: hiçbiri sırayla yapılmaz, hiçbiri MVP'nin parçası değildir. Bir konu ancak aşağıdaki "ne zaman gündeme gelir" koşulu oluşursa ele alınır ve o zaman kendi faz belgesini alır.

## 2. Ön koşullar

- Faz 2 tamam ve program canlıda.
- Konunun gerektiğini gösteren somut bir ihtiyaç.
- Her konu için ayrı tasarım ve kullanıcı onayı.

Mali müşavirin sorularından hiçbiri bu listeyi bekletmez. E-fatura konusu müşavirden ya da vergi dairesinden gelecek bir zorunlulukla açılır.

## 3. İşler

Her madde bir konudur; iş paketlerine bölünmemiştir.

- [ ] **Çevrimdışı saha uygulaması.**
  - Ne zaman gündeme gelir: araçta mal taşınarak satış başlarsa ya da internetsiz yerde fatura kesmek gerekirse.
  - Ne gerektirir: Android uygulaması, telefonda yerel veritabanı, senkronizasyon, araç deposu, cihaz eşleştirme. Tasarımı önceki plan sürümünde (v5, bölüm 5) vardı.
  - Dikkat: telefonlar hem Android hem iPhone. v5 tasarımı yalnızca Android içindir.
- [ ] **Barkod okuma (GS1 DataMatrix / GS1-128).**
  - Ne zaman gündeme gelir: ürün kutularında barkod olduğu doğrulanırsa. Kullanıcı kutularda barkod görmediğini söyledi.
  - Ne gerektirir: GS1 çözümleyici (`domain`), ürün barkod tablosu, alış ve sayım ekranlarında okutma.
- [ ] **Zorunlu lot takibi ve lot izleme raporu.**
  - Ne zaman gündeme gelir: bir üretici geri çağırma yaparsa ya da müşteri lot bilgisi isterse. Kullanıcı lot takibinin gerekmediğini söyledi.
  - Ne gerektirir: `lots.lot_no` alanı şemada var ve isteğe bağlı. Zorunlu kılmak ürün bazında bir ayar ve "bu lot hangi müşterilere gitti" raporu ister.
- [ ] **İkinci depo, araç stoğu.**
  - Ne zaman gündeme gelir: mallar birden fazla yerde tutulmaya başlarsa. Şu an tek yer var.
  - Ne gerektirir: depo tablosu, parti bakiyesinin depo bazında tutulması, depolar arası aktarım. Şemada depo alanı yok; göç gerekir.
- [ ] **İşletmenin verdiği çekler ve senet takibi.**
  - Ne zaman gündeme gelir: işletme tedarikçilere kendi çekini ya da senedini vermeye başlarsa. Kullanıcıya soruldu, cevap beklenmiyor (sonraya bırakıldı).
  - Ne gerektirir: verilen çek kartı ve durumları, 103 Verilen Çekler hesabı, vade takibine eklenmesi.
- [ ] **E-fatura entegrasyonu.**
  - Ne zaman gündeme gelir: KKTC'de e-fatura zorunlu olursa.
  - Ne gerektirir: 15.12.2026'da planlandı: [e-Fatura planı](../e-fatura-plani.md). Sistem isteğe bağlı kullanılabiliyor; işletmenin Daire'ye başvurması gerekir.

- [ ] **OpenAPI dokümanı (`utoipa`) ve doğrulama kütüphanesi (`garde`).** Faz 1'den taşındı. Dışarıdan bir program (muhasebe yazılımı, e-fatura aracısı) API'ye bağlanacaksa açılır; bugün tek istemci kendi arayüzümüzdür ve sözleşmeyi ortak tipler korur.

## 4. Kabul ölçütleri

Liste için ortak ölçüt yoktur. Bir konu açıldığında kendi belgesinde yazılır.

Listenin kendisi için tek kural: bir konu buradan alınmadan önce ihtiyacı kullanıcı tarafından doğrulanmış ve mevcut işleyişi nasıl değiştireceği yazılmış olmalıdır.

## 5. Testler

Konu açıldığında belirlenir. Çevrimdışı uygulama için test başlıkları v5 planının 10. bölümünde durur: tekrar gönderimde tek kayıt, sıra boşluğu uyarısı, parti yetmezliğinde satışın kabul edilip incelemeye düşmesi, gerçek cihaz testi.

## 6. Riskler ve açık noktalar

- **Kapsam kayması:** Bu listedeki konular MVP'ye ya da Faz 3–5'e karıştırılmaz (PLAN.md 11).
- **Çevrimdışı uygulama en pahalı konudur:** Senkronizasyon yeni bir hata sınıfı getirir. Telefona uyumlu web ekranları (Faz 3) ihtiyacı karşılıyorsa açılmaz.
- **İkinci depo şemayı değiştirir:** Parti bakiyesi bugün yalnızca parti bazındadır. İhtiyaç erken fark edilirse göç küçük kalır.
- **Lot ve barkod birbirine bağlıdır:** GS1 barkodu lot ve SKT'yi birlikte taşır. Biri açılırsa diğeri de birlikte değerlendirilir.

## 7. Bu fazda yok

Kapsam dışı bırakılanlar bu listede de yoktur; istenirse plan yeniden ele alınır (PLAN.md 12):

- Telefon için ayrı (native) uygulama
- Kart POS, yazarkasa, Bluetooth yazıcı
- İrsaliye
- Varyant matrisi
- Bordro hesaplaması ve amortisman
- Reçeteli üretim (ürün ağacı)
- Personel avansı
