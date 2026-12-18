# Arayüz standardı

Dirhem'in web arayüzü bu belgedeki kurallara uyar. Yeni sayfa ve bileşen bu kurallarla yazılır. Kuralların ölçülebilir olanlarını testler denetler ([Denetimler](#6-denetimler)).

## 1. Kaynaklar

| Katman | Standart | Dirhem'deki yeri |
|---|---|---|
| Erişilebilirlik | [WCAG 2.2](https://www.w3.org/TR/WCAG22/), AA düzeyi | Her sayfa |
| Bileşen davranışı (klavye, roller) | [WAI-ARIA Authoring Practices](https://www.w3.org/WAI/ARIA/apg/) | Menü, arama kutusu, sekme, onay penceresi |
| Sayfa, form ve metin kuralları | [GOV.UK Design System](https://design-system.service.gov.uk/) | Her sayfa |
| Ofis içi program kalıpları | [MoJ Design System](https://design-patterns.service.justice.gov.uk/) | Liste, süzgeç, "İşlemler" menüsü, geçmiş |
| Yardım metinlerinin dili | ASD-STE100 (Türkçe uyarlama) | `crates/web/src/help_text.rs` |

Yalnız kurallar alınır. Görünüm Dirhem'indir: renkler, yazı tipi ve köşeler Tailwind sınıflarıyla `crates/web/src/ui.rs` içinde tanımlıdır. GOV.UK'nin yazı tipi ve logosu kullanılmaz; bunlar yalnız GOV.UK servisleri içindir. İki tasarım sisteminin kodu MIT, metni OGL lisanslıdır; Dirhem onlardan kod almaz.

## 2. Neden bu standart

- Kurallar Dirhem'in kendi ilkeleriyle aynı yöndedir: form için pencere yok, sade dil, her sayfa kendini anlatır, önce telefon.
- Kurallar HTML ve CSS düzeyindedir. Leptos ve Tailwind ile uygulanır; hazır bileşen kitaplığı gerekmez.
- MoJ kalıpları ofis çalışanı için yazılmıştır: yoğun liste, süzgeç, sayfa başlığındaki işlemler.

## 3. Kurallar

Sütunlar: kural, Dirhem'deki karşılığı, kuralı denetleyen test. "—" otomatik denetim olmadığını gösterir; kural gözden geçirmede aranır.

### 3.1 Sayfa

| Kural | Karşılığı | Denetim |
|---|---|---|
| Sayfanın içeriğinde tek `<h1>` vardır. | `ui::PageHeader` ya da sayfanın kendi `<h1>`'i | `standard` |
| Sekme başlığı sayfayı söyler: "Cariler – Örnek Medikal · Dirhem". | `page::install_title`; başlık `<h1>`'den okunur, sayfa ayrıca yazmaz | `standard` |
| Başlığın altında sayfanın ne işe yaradığını söyleyen bir iki cümle vardır. Ayrıntı "Yardım" panelindedir. | `ui::LEAD`, `PageHeader lead=`, `help_text.rs` | `help`, `cargo test` |
| Geri bağlantısı başlığın üstünde, soldadır. Metni üst sayfanın adıdır: "← Cariler". | `ui::BackLink` | `standard` |
| Sayfanın işlemleri başlığın sağındadır. Tek işlem düğmedir; birden çok işlem "İşlemler" menüsündedir. | `ui::PageActions` | `responsive`, senaryolar |
| Çerçevenin ilk bağlantısı "Ana içeriğe geç"tir. | `page::SkipLink` | `standard` |
| Sayfa değişince odak içeriğe geçer. Sayfa bir alanı kendi odakladıysa odak orada kalır. | `page::focus_main_on_navigation` | `standard` |
| Bölgeler adlıdır: menü `<nav aria-label="Ana menü">`, içerik `<main>`, üst çubuk `<header>`, alt bilgi `<footer>`. | `shell.rs` | `axe` |
| Sayfanın dili bellidir: `<html lang="tr">`. | `index.html` | `axe` |
| Sayfa 390 px genişlikte yatay kaymaz. Geniş tablo kendi kutusunda kayar. | `ui::TABLE_BOX` | `responsive` |

### 3.2 Form

| Kural | Karşılığı | Denetim |
|---|---|---|
| Her alanın görünen bir etiketi vardır. Etiket alanın üstündedir. | `ui::Field`, `TextField`, `TextArea`, `Checkbox`, `FilterField` | `axe` |
| Yer tutucu (`placeholder`) etiket değildir; yalnız örnek gösterir ("0,00"). | — | `axe` |
| İpucu alanın altındadır. Hata çıkınca ipucu kaybolmaz. | `Field hint=` | `standard` |
| Hata, alanın altında kırmızı metinle yazar ve ekran okuyucuya "Hata: " ile başlar. Alan `aria-invalid="true"` taşır. Renk tek işaret değildir. | `ui::Field`, `FormErrors::invalid` | `standard` |
| Kaydetme hatasında formun altındaki kutu kaç yerde düzeltme gerektiğini söyler. Odak ilk hatalı alana gider. Sekme başlığı "Hata: " ile başlar. | `ui::ErrorAlert` (`role="alert"`), `fix_summary` | `standard`, senaryolar |
| Hata metni ne yapılacağını söyler: "Unvanı yazın." Metinde "lütfen", "geçersiz", "hatalı giriş" yoktur. | Sunucu ve `ui::ClientErrors` | — |
| Alanlar kaydetmeye basınca denetlenir; yazarken denetlenmez. Bir basışta bütün hatalar görünür. | `ClientErrors` | senaryolar |
| Belge formu, kayıtta çıkacak sorunu tarih seçilince söyler: dönem kilitli, kur yok, kur eski. Kutu tarih alanlarının altındadır; cümle ve düğmeler kayıttaki hatanınkilerle aynıdır. | `ui::DateWarnings` (`GET /api/v1/date-check`) | `shortcuts` |
| Kasa ya da banka hesabı seçilince bakiyesi alanın altında yazar. Boş kasada "Kasa eksiye düşemez" eklenir. | `money_ui::AccountSelect` | `shortcuts` |
| Yinelenen belge sıfırdan yazılmaz: "Aynısından yeni" formu o belgenin bilgileriyle açar (`?kopya=`). Tarih bugündür; belgeye özel bilgi (belge numarası, SKT, parti) boş gelir. Kayıt kullanıcı kaydedince oluşur. | Satış, alış ve masraf fişi editörleri | `shortcuts` |
| Alanın genişliği beklenen içeriğe uyar. Sayı alanı sağa yaslıdır; telefonda sayı klavyesi açılır. | `ui::sized_input`, `TextField numeric=`, `inputmode` | — |
| Bir formda tek birincil düğme vardır. Düğmenin metni işi söyler: "Kaydet", "Faturayı kes". "Tamam" ve "Evet" yazılmaz. | `ui::PRIMARY_BUTTON`, `SECONDARY_BUTTON`, `FormActions` | — |
| Silen ya da geri alınamayan işlemin düğmesi kırmızıdır ve işlemden önce onay sorulur. Odak "Vazgeç"te başlar. | `ui::DANGER_BUTTON`, `ui::Confirm`, `ConfirmButton` | senaryolar |
| İş sürerken düğme kapalıdır; aynı kayıt iki kez gönderilmez. | `busy` işareti; kayıt kimliği arayüzde üretilir | senaryolar |
| Kaydedilmemiş değişiklik varken sayfadan çıkılırsa program sorar. | `ui::UnsavedGuard`, `UnsavedBar` | senaryolar |
| Birlikte anlam taşıyan seçenekler `<fieldset>` ve `<legend>` ile gruplanır. | — | — |

### 3.3 Liste ve tablo

| Kural | Karşılığı | Denetim |
|---|---|---|
| Kayıt listesi karttır; kartın tamamı kaydı açar. Karttaki işlemler sağda, adlı ikonlardır. | `ui::CARD_LIST`, `LIST_CARD`, `CARD_LINK`, `IconLink` | `axe`, `responsive` |
| Tablo rakam karşılaştırmak içindir. Başlık hücresi `scope` taşır. Sayılar sağa yaslıdır ve eşit genişlikli rakamla yazar. | `ui::TH`, `TD`, `THEAD`; `text-right tabular-nums` | `standard` |
| Boş liste neyin olmadığını ve sıradaki adımı söyler. Süzgeç her şeyi gizlediyse bunu söyler ve "Süzgeci temizle" verir. | `ui::EmptyState` | senaryolar |
| Yüklenemeyen liste boş liste gibi görünmez. | `ui::LoadError`, `error_row` (`role="alert"`) | senaryolar |
| Her süzgecin etiketi vardır. Süzgeç listeyi yerinde değiştirir; sayfa değişmez. | `ui::FilterField` | `axe` |
| Durum rozeti rengi ve metni birlikte taşır: "taslak", "kesinleşti", "iptal". | `ui::Badge`, `Tone`, `status_badge` | `axe` (karşıtlık) |

### 3.4 Bildirim

| Durum | Biçim | Karşılığı |
|---|---|---|
| İş bitti | Kısa bildirim, altta ortada. 4–9 saniye durur; uzun metin daha uzun durur. | `ui::Toasts` (`role="status"`) |
| Kullanıcıyı bekleyen iş | Menü satırında kırmızı sayı rozeti; grup kapalıyken grubun başlığında, telefonda menü düğmesinde nokta. Ekran okuyucu "3 kayıt bekliyor" diye okur. Sayı her sayfa değişiminde yenilenir. Ana sayfada aynı iş uyarı kutusunda da yazar. | `shell.rs` `count_badge` (gelen e-Faturalar) |
| İş yapılamadı | Sayfada duran kırmızı kutu. Hata hiçbir zaman yalnız kısa bildirimle verilmez. | `ui::ErrorAlert`, `LoadError`, `ErrorNote` (`role="alert"`) |
| Hatanın ardından yapılacak iş | Kutudaki düğme: "Kuru gir", "Dönem kilidini aç", "Kasaya koy". Düğmeyi sunucu verir; iznini taşımayan görmez. Açılan sayfa eksiği dolu getirir (gün, para birimi, kasa). Formda kaydedilmemiş bilgi varsa düğme yeni sekmede açılır. | `ApiError::guided` → `Problem::actions` |
| Hatadan önce yapılacak iş | Hesap alanının altında bakiye; paranın çıktığı alanlarda yanında "Para girişi" bağlantısı. Bağlantı "Kasa ve banka"yı o hesabın para girişi yolları açık getirir. Formda kaydedilmemiş bilgi varsa yeni sekmede açılır; kullanıcı dönünce bakiye yenilenir. | `money_ui::AccountSelect` (`money_in`), `money_accounts::WaysIn` |
| Kayıt bulunamadı | Cümle kaydın adını söyler: "Fatura bulunamadı. Silinmiş olabilir." Kutuda listeye dönen düğme vardır. | `error::missing` |
| Liste ya da bölüm yüklenemedi | Kırmızı kutu ve "Yeniden dene". Yalnız yüklenemeyen bölüm yeniden yüklenir; sayfa yenilenmez, formdaki bilgi kalır. Kayıt ya da izin yoksa düğme çıkmaz. | `ui::LoadError`, `problems.rs` |
| Sunucuya ulaşılamadı | Okuma isteği üç kez kendiliğinden yeniden denenir (~5 sn). Sonra neden yazılır: ağ yok, program yeniden başlıyor ya da cevap okunamadı. Yazma isteği yeniden denenmez. | `api::Fetch`, `api::ApiError` |
| Beklenmeyen hata | Kutuda altı harfli hata kodu ve "Kodu kopyala". Ayrıntı kullanıcıya gösterilmez; aynı kodla "Hata kayıtları"na yazılır. | `failures.rs`, `/hata-kayitlari` |
| Oturum bitti | Sayfanın üstünde sarı çubuk; kullanıcı parolasını yazar. Giriş sayfasına atılmaz, formdaki bilgi kalır. | `login::ReLogin` |
| Dikkat edilecek durum | Sayfada duran sarı kutu; metin "Dikkat:" ile başlayabilir. | Sayfanın kendi kutusu |
| Geri alınamayan işlem | Onay penceresi. Pencere yalnız evet/hayır sorusu içindir. | `ui::Confirm` (`role="alertdialog"`) |
| Küçük form ya da ayrıntı | Sayfanın içinde, ilgili düğmenin altında açılan bölüm. Pencere değildir. | `ui::Panel` |
| Sayfanın yardımı | Sağdan kayan panel; sayfa kullanılmaya devam eder. | `help.rs` |

### 3.5 Klavye ve odak

| Kural | Karşılığı | Denetim |
|---|---|---|
| Her iş klavyeyle yapılır. | İşlem `<button>`, sayfa geçişi `<a>` ile yazılır | `axe` |
| Klavye odağı her öğede aynı görünür: 3 px koyu mavi çerçeve. Metin kutusunda kenar ve halka aynı rengi alır. | `input.css` (`:focus-visible`), `ui::INPUT` | `standard` |
| Yapışkan üst çubuk odaklanan öğeyi örtmez. | `input.css` (`scroll-padding-top`) | — |
| Esc açık bölümü, menüyü ya da pencereyi kapatır. Odak onu açan düğmeye döner. | `ui::Panel`, `PageActions`, `Confirm`, `help.rs` | senaryolar |
| Ctrl+S (Mac'te ⌘S) açık formu kaydeder: imlecin durduğu form, yoksa editörün "Taslağı kaydet" düğmesi (`data-kaydet`), yoksa sayfadaki tek form. Onay penceresi açıkken çalışmaz. | `page::install_save_shortcut` | `shortcuts` |
| "/" imleci arama kutusuna götürür. Kutu boşken "Son açılanlar" görünür: kullanıcının en son açtığı sekiz kayıt. Liste tarayıcıda, kullanıcı başına tutulur. | `search.rs`, `recent.rs` | `shortcuts` |
| Basılacak alan en az 24 × 24 px'tir. Yalnız ikonlu düğme 40 × 40 px'tir. | `ui::ICON_LINK`, `Checkbox` | `axe` (`target-size`) |
| Hareket isteyen geçişler, hareketi azaltmak isteyende çalışmaz. | `motion-safe:` | — |

### 3.6 Dil

- Arayüz Türkçedir. Kullanıcıya "siz" denir.
- Düğme ve bağlantı metni yalnız ilk harfi büyük yazar: "Yeni cari", "Taslağı kaydet".
- Bağlantının metni nereye götürdüğünü söyler. "Tıklayın" ve "buraya" yazılmaz.
- Hesap kodu ve yazılım terimi sayfa metninde geçmez. Müşavirin aradığı ayrıntı `ui::AccountantNote` içindedir.
- Yardım metinlerinin kuralları `help_text.rs` dosyasının başındadır; `cargo test -p dirhem-web` denetler.

### 3.7 Grafik

Grafik bakışı hızlandırır; sayının yerini tutmaz. Parçalar `crates/web/src/charts.rs` içindedir.

| Kural | Karşılığı | Denetim |
|---|---|---|
| Grafiğin her sayısı bir tabloda da vardır. Tablo grafiğin altında, açılıp kapanan bir bölümdedir ya da raporun kendi tablosudur. | `charts::table_details`, `ReportView` | `reports_ledger` |
| Grafik `role="img"` taşır. Adı içindekini söyler: ne ölçüldüğü, en yüksek değer ya da paylar. | `column_chart(summary)`, `segmented_bar` | `axe`, `reports_ledger` |
| Biçimi verinin işi seçer. Zaman içindeki gidiş: sütun. Bir bütünün payları: bölmeli çubuk. Sıralama: yatay çubuk. Pasta ve halka grafik yoktur. | `column_chart`, `segmented_bar`, `reports_page::bar_chart` | — |
| Bir grafikte tek eksen vardır. Birimi farklı iki ölçü aynı grafikte çizilmez. | `charts::Scale` | — |
| Renk tek işaret değildir. Birden çok seri varsa gösterge vardır; yazı seri rengini taşımaz. | `charts::legend`, `segment_legend` | `axe` (karşıtlık) |
| Serinin rengi sabittir: ciro mavi, brüt kâr turuncu. Bir seri gizlenince ötekinin rengi değişmez. | `charts::SERIES_1`, `SERIES_2` | `reports_ledger` |
| Sıralı dilimler tek renkte açıktan koyuya boyanır; nötr dilim gridir. Kırmızı ve yeşil karşıtlığı kullanılmaz. | `charts::SEGMENTS` | — |
| Yeni renk çifti renk körlüğü benzetimiyle sınanır: komşu renkler ayrışmalı, zeminle karşıtlık 3:1'i geçmelidir. | `charts.rs` içindeki notlar | — |
| Eksen sıfırdan başlar. Çizgiler ince ve düzdür; etiketler kısadır ("20 bin"). | `Scale::fit`, `Scale::label` | `cargo test` |
| Bitmemiş dönemin sütunu soluktur ve grafiğin altındaki not bunu söyler. | `ColumnGroup::partial` | `reports_ledger` |
| İmleçle açılan değer kutusu yalnız kolaylıktır; bilgi yalnız orada durmaz. | `charts::TIP` | — |
| Grafik 390 px'te kartına sığar ve yazdırmada renkleriyle çıkar. | yüzde genişlikler; `input.css` (`.grafik`) | `responsive`, `reports_ledger` |

## 4. Bilerek ayrılınan yerler

GOV.UK kuralları halka açık, tek sorulu sayfalar içindir. Dirhem yoğun, çok sütunlu formlar kullanır. Aşağıdaki ayrılıklar bilerek seçilmiştir; yeni kodda da geçerlidir.

| GOV.UK ya da MoJ kuralı | Dirhem | Neden |
|---|---|---|
| Hata özeti sayfanın üstündedir ve her hata alanına bağlantıdır. Odak özete gider. | Kutu formun altında, "Kaydet"in yanındadır ve hata sayısını söyler. Odak ilk hatalı alana gider. | Form uzundur ve "Kaydet" alttadır. Kullanıcı o an oraya bakar; üstteki özet ekranın dışında kalır. |
| Hata ve ipucu, etiket ile alanın arasındadır. | İkisi de alanın altındadır. | Çok sütunlu formda yan yana kutular aynı hizada kalır. |
| Hata ve ipucu alana `aria-describedby` ile bağlanır. | İkisi de `<label>`'ın içindedir. | Ekran okuyucu alanın adıyla birlikte okur; kimlik üretmek gerekmez. |
| Bir sayfada tek soru sorulur. | Bir belgenin bütün alanları tek sayfadadır. | Fatura ve fiş tek bakışta görülmelidir. İlk kurulum ve aktarım adım adımdır. |
| Tarih üç ayrı kutuya yazılır. | Tarayıcının tarih kutusu (`type="date"`). | Belge tarihleri bugüne yakındır; takvim daha hızlıdır. |
| Açılır liste (`<select>`) yerine seçenek düğmeleri kullanılır. | Açılır liste kullanılır. | Yoğun formda yer azdır. |
| Başarı bildirimi sayfanın üstünde durur; kendiliğinden kaybolmaz. | Kısa bildirim 4–9 saniyede kaybolur. | Sonuç sayfada zaten görünür (kayıt listede, belge açık). Hata hiçbir zaman böyle verilmez. |
| Birincil düğme formun solundadır. | Düğmeler sağdadır: "Vazgeç", "Kaydet". Telefonda ekranın altına yapışır. | Geniş formda sağ alt, formun bittiği yerdir. |
| Odak rengi sarıdır. | Odak rengi koyu mavidir. | Görünüm Dirhem'indir; çerçeve beyaz ve gri zeminde 3:1 karşıtlığı geçer. |
| Gövde yazısı 19 px'tir. | 14 px; telefonda alanlar 16 px. | Ofis programı yoğundur. 16 px telefonda yakınlaştırmayı önler. |
| Menü düğmesi `role="menu"` ve ok tuşlarıyla çalışır. | "İşlemler" açılıp kapanan bir listedir (APG "disclosure"); Tab ile gezilir. | Liste kısadır; bağlantı ve düğmeler kendi rollerini korur. |

## 5. Yeni sayfa için denetim listesi

1. Sayfanın tek `<h1>`'i var. Altında bir iki cümlelik açıklama var.
2. Sayfanın yardım metni `help_text.rs` içinde var ve `help_text::lookup` adresi tanıyor.
3. Üst sayfası varsa `ui::BackLink` başlığın üstünde.
4. Sağ üstteki işlemler `ui::PageActions` ile verildi.
5. Alanlar `ui::Field` ya da `TextField` ile yazıldı. Hata metni ne yapılacağını söylüyor.
6. Kaydetme hatası `ui::ErrorAlert` ile, yükleme hatası `ui::LoadError` ile gösteriliyor. İstekler `api::Fetch` ile gidiyor (`send` değil). Sunucu olmayan kaydı `error::missing` ile, ardından yapılacak işi olan hatayı `ApiError::guided` ile veriyor.
7. Boş liste `ui::EmptyState` ile gösteriliyor.
8. Belge formunda tarih alanlarının altında `ui::DateWarnings` var. Kaydetmesi form gönderimi olmayan editörde "Taslağı kaydet" düğmesi `data-kaydet` taşıyor. Kayıt sayfasının adres başı `recent::KINDS` içinde.
8. Geri alınamayan işlem `ui::Confirm` ile soruluyor.
9. Tablo başlık hücreleri `scope="col"` taşıyor; sayılar sağa yaslı.
10. Grafik varsa 3.7'ye uyuyor: sayılar tabloda da var, grafiğin adı içindekini söylüyor.
11. Sayfa `e2e/lib.cjs` içindeki `PAGES` listesine eklendi. `axe`, `standard`, `responsive` ve `help` testleri sayfayı bu listeden gezer.

## 6. Denetimler

| Test | Baktığı |
|---|---|
| `e2e/run.sh axe` | WCAG 2.2 AA kuralları (axe-core): karşıtlık, etiket, düğme adı, başlık sırası, hedef boyutu |
| `e2e/run.sh standard` | Tek `<h1>`, sekme başlığı, geri bağlantısının yeri, tablo `scope`'u, "Ana içeriğe geç", odak çerçevesi, sayfa değişince odak, alan hatası |
| `e2e/run.sh responsive` | 390 px'te yatay taşma; "İşlemler" menüsü ve yardım paneli ekranda kalır |
| `e2e/run.sh help` | Her sayfanın yardım metni açılır |
| `e2e/run.sh errors` | Hata kutusunun düğmeleri, "Yeniden dene", kendiliğinden yeniden deneme, hata kodu, oturum bitince yeniden giriş |
| `e2e/run.sh shortcuts` | Tarih uyarısı, hesap bakiyesi, "Aynısından yeni", Ctrl+S, "Son açılanlar" |
| `cargo test -p dirhem-web` | Yardım metinlerinin yazım kuralları; her menü adresinin yardım konusu; sekme başlığının biçimi |

axe kuralların bir bölümünü bulur. Okunurluk, iş akışı ve metin kuralları gözden geçirme ister.

## 7. Açık işler

- Sarı uyarı kutuları ortak bileşen değildir; sayfalar aynı sınıfları kendileri yazar.
- Bağlantı sınıfı (`LINK`) dosya başına tanımlıdır.
- Onay kutusu ve seçenek gruplarının hepsi `<fieldset>` içinde değildir.
- Alan içi hata metinlerinin bir bölümü `ui::Field` dışında yazılır (fatura kalemleri); bunlar "Hata: " ön ekini taşımaz.
