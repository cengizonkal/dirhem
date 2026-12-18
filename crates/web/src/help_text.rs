//! Yardım metinleri: her sayfa için ne işe yaradığı, nasıl kullanıldığı, ekrandaki düğme ve
//! durumların anlamı, bilinmesi gerekenler. `help.rs` adrese göre seçip gösterir.
//!
//! Yazım kuralları: ASD-STE100 (Simplified Technical English) kurallarının Türkçeye uyarlaması.
//! Ölçülebilen kuralları `help.rs` içindeki `topics_follow_the_writing_rules` testi denetler
//! (tırnak içindeki ekran adı tek kelime sayılır).
//!
//! 1. Kısa cümle: talimat cümlesi (`steps`) en çok 20, açıklama cümlesi en çok 25 kelime.
//! 2. Bir cümlede bir talimat. Talimat emir kipiyle biter: "basın", "yazın". Adımın ilk cümlesi
//!    talimattır. Sonucu ikinci cümle söyleyebilir: "Sayfa açılır."
//! 3. Koşul talimattan önce gelir ve virgülle ayrılır: "Cari müşteriyse, iskontoyu yazın."
//! 4. Etken çatı: işi kim ya da ne yapıyorsa özne odur. "Liste daraltılır" değil, "Düğme listeyi
//!    daraltır". Talimatta edilgen yoktur.
//! 5. Noktalı virgül, parantez, üç nokta, "vb." yok: her bilgi kendi cümlesindedir. İki nokta
//!    yalnız bir listeden ya da bir açıklamadan önce gelir.
//! 6. Bir maddede en çok altı cümle; her madde tek konu.
//! 7. "-arak", "-ıp" ile ya da sıfat-fiil zinciriyle birden çok eylemi tek cümlede bağlamayın.
//!    "Kontrolünün yapılması" gibi isim yığını yerine fiil: "kontrol edin".
//! 8. Uyarı notların başındadır ve "Dikkat:" ile başlar. İlk cümle ne yapılacağını söyler,
//!    ikincisi nedenini.
//! 9. Kısa, yaygın sözcük; dolgu yok ("ilgili", "söz konusu", "mevcut", "gerçekleştirmek").
//!    Sayılar rakamla yazılır.
//! 10. `steps` yalnız talimattır. Ekrandaki düğme ve durumların anlamı `terms`te, kural ve
//!     uyarılar `notes`tadır.
//!
//! Talimat fiilleri (her biri tek anlamda):
//! - "basın": düğmeye, bağlantıya, simgeye, satıra. ("tıklayın" kullanılmaz.)
//! - "yazın": kutuya metin, sayı ya da tarih. ("girin" kullanılmaz.)
//! - "seçin": listeden, açılır kutudan ya da sekmeden.
//! - "işaretleyin" / "işaretini kaldırın": onay kutusu.
//! - "açın": sayfa ya da menü grubu. "bakın": ekrandaki bilgiyi okumak. "kontrol edin":
//!   iki şeyi karşılaştırmak ya da doğruluğunu görmek.
//!
//! Kullanıcıya "siz" diye seslenilir. Düğme ve sekme adları ekranda yazdığı gibi, tırnak içinde
//! geçer. Hesap kodu ve yazılım terimi kullanılmaz (müşavirin bilmesi gereken hesap kodları
//! sayfada `ui::AccountantNote` satırındadır). Bir sayfa değişince metni de burada güncellenir.
//!
//! Sözlük (ekrandaki bütün metinler için; aynı şeye iki ad verilmez):
//! - Satış faturası "kesilir": düğme "Faturayı kes…", onay "Faturayı kes", durum "kesildi",
//!   süzgeç "Kesilenler".
//! - Öteki belgeler (alış, tahsilat, ödeme, sayım, masraf fişi) "kesinleşir": düğme
//!   "Kesinleştir", durum "kesinleşti", süzgeç "Kesinleşenler".
//! - İptal başlatan düğme her yerde "İptal et"; eşleştirmeyi kaldıran "Geri al"; vazgeçme
//!   düğmesi "Vazgeç".
//! - "Matbu no": matbu formun üstündeki numara (sütun, alan ve bilgi satırında aynı ad).
//! - "Parti": stoğa bir girişle gelen mal. "Lot no": üreticinin numarası; "lot 123" yazılır.
//! - Kartın kullanımda olması "Aktif" işaretidir; işareti kalkan kart "pasif"tir.
//! - Gider belgesi "masraf fişi"dir: "Yeni masraf fişi", şablondan "Fişi kes".
//! - "Ödeme" (tediye değil), "Tahsilat"; "Kaydet" yalnızca kart ve taslak için. Kesinleştiren
//!   düğme ne yaptığını yazar ("Kaydet ve stoğa al", "Fişi kes").
//! - Kullanıcı metninde hesap kodu, "yevmiye", "ters fiş" geçmez; "ters kayıtla geri alınır"
//!   denir.
//! - Pencere yalnız evet/hayır onayı içindir: "onay penceresi". Form ve kayıt için pencere yoktur:
//!   "açılan bölümde", "sayfasında" denir.
//! - Programın kendisi "Dirhem"dir ("program" yalnız "eski program" için). Faturanın satırı
//!   "kalem"dir; listedeki girdi "satır"dır. İzinler ekrandaki adıyla, tırnak içinde yazılır.
//! - Tutarın yanında para biriminin kodu yazar: "1.250,00 EUR", "2.981,83 TRY". Düz metinde Türk
//!   lirası "TL" diye geçer ("Tutarlar TL'dir", "TL kasa").
//! - Belge eki "fotoğraf ya da PDF"tir: düğme "Fotoğraf ya da PDF ekle", bölüm "Belge ekleri".
//! - Personelin aylık maaşı "yazılır" (muhasebedeki tahakkuk): düğme "Ayın maaşlarını yaz",
//!   liste "Yazılan maaşlar". "Tahakkuk" yalnız müşavir satırında geçer.

use crate::help::Topic;

/// Adres parçalarından (`/satis/yeni` → `["satis", "yeni"]`) konuyu bulur.
pub fn lookup(segments: &[&str]) -> Option<&'static Topic> {
    Some(match segments {
        [] => &HOME,
        ["hatirlatmalar"] => &REMINDERS,
        // Satış
        ["satis"] => &SALES,
        ["satis", _] => &SALES_INVOICE,
        ["teklifler"] => &QUOTES,
        ["teklifler", _] => &QUOTE,
        ["tahsilat"] => &COLLECTIONS,
        ["odemeler"] => &DISBURSEMENTS,
        ["tahsilat" | "odemeler" | "odeme", _] => &PAYMENT,
        ["teslimat"] => &DELIVERIES,
        ["hazirlik", _] => &PICKING,
        ["cekler"] => &CHEQUES,
        ["bekleyen"] => &PENDING_SALES,
        ["eski-faturalar"] | ["eski-faturalar", _] => &LEGACY_INVOICES,
        // Alış
        ["alis"] => &PURCHASES,
        ["alis", _] => &PURCHASE_INVOICE,
        ["gelen-faturalar"] | ["gelen-faturalar", _] => &INCOMING,
        ["ithalat"] => &IMPORTS,
        ["ithalat", _] => &IMPORT_FILE,
        // Stok
        ["urunler"] => &PRODUCTS,
        ["urunler", "yeni"] | ["urunler", _, "duzenle"] => &PRODUCT_FORM,
        ["urunler", _] => &PRODUCT,
        ["stok"] => &STOCK,
        ["stok", "giris"] => &STOCK_ENTRY,
        ["sayim"] => &STOCK_COUNTS,
        ["sayim", _] => &STOCK_COUNT,
        ["uretim"] => &PRODUCTION,
        ["uretim", "yeni"] => &PRODUCTION_NEW,
        ["uretim", _] => &PRODUCTION_ENTRY,
        ["stok-cikis"] => &STOCK_ISSUES,
        ["stok-cikis", "yeni"] => &STOCK_ISSUE_NEW,
        // Cariler ve para
        ["cariler"] => &PARTIES,
        ["cariler", "yeni"] | ["cariler", _, "duzenle"] => &PARTY_FORM,
        ["cariler", _] => &PARTY,
        ["vade"] => &DUES,
        ["kasa-banka"] => &MONEY_ACCOUNTS,
        ["kasa-banka", _] | ["kasa-banka", _, "duzenle"] => &MONEY_ACCOUNT_FORM,
        ["hesap-hareketleri", _] => &ACCOUNT_MOVEMENTS,
        ["krediler"] => &LOANS,
        ["krediler", "yeni"] => &LOAN_NEW,
        ["krediler", _] => &LOAN,
        ["giderler"] => &EXPENSES,
        ["giderler", "yeni"] => &EXPENSE_NEW,
        ["giderler", _] => &EXPENSE,
        ["personel"] => &PAYROLL,
        ["personel", _] => &EMPLOYEE,
        ["demirbaslar"] => &FIXED_ASSETS,
        ["demirbaslar", _] => &FIXED_ASSET,
        ["kurlar"] => &RATES,
        // Raporlar ve ay sonu
        ["raporlar"] => &REPORTS,
        ["raporlar", _] => &REPORT,
        ["haftalik-ozet"] => &WEEKLY,
        ["kdv"] => &VAT,
        ["musavir-paketi"] => &ACCOUNTANT_PACKAGE,
        ["donem-sonu"] => &PERIOD_END,
        ["matbu"] => &FORMS,
        // Ayarlar
        ["ayarlar"] => &SETTINGS,
        ["e-fatura"] => &E_INVOICE,
        ["kurulum"] => &SETUP,
        ["kullanicilar"] => &USERS,
        ["kullanicilar", _] => &USER_FORM,
        ["roller"] => &ROLES,
        ["gecmis"] => &AUDIT,
        ["aktarim"] => &TRANSFER,
        ["eski-program"] => &OLD_PROGRAM,
        ["acilis"] => &OPENING,
        ["acilis-kalemi", _] => &OPENING_ITEM,
        ["guncelleme"] => &UPDATE,
        ["yedek"] => &BACKUP,
        ["hata-kayitlari"] => &ERROR_LOG,
        ["verileri-sil"] => &ERASE,
        ["baski-denemesi"] => &PRINT_TRIAL,
        _ => return None,
    })
}

/// Tanınmayan adreste gösterilen genel konu. `notes` her sayfanın yardımında "Her sayfada
/// geçerli olanlar" başlığıyla da görünür.
pub static GENERAL: Topic = Topic {
    title: "Dirhem nasıl kullanılır",
    about: "Dirhem satış, alış, stok, tahsilat ve ay sonu işlerini tek yerde tutar. Soldaki menü \
            sayfaları açar. Her sayfanın yardımı üst çubuktaki \"Yardım\" düğmesindedir.",
    steps: &[
        "Telefondaysanız, önce sol üstteki üç çizgili düğmeye basın. Menü açılır.",
        "Menüde \"Satış\" gibi bir grubun adına basın. Grup açılır.",
        "Gruptaki sayfanın adına basın. Sayfa açılır.",
        "Bir faturayı, ürünü ya da cariyi bulmak için üstteki arama kutusuna yazın.",
        "Günün işlerini görmek için \"Ana sayfa\"ya ve \"Hatırlatmalar\"a bakın.",
        "Ana sayfaya dönmek için sol üstteki logoya basın.",
        "Sayfanın nasıl kullanıldığını görmek için \"Yardım\" düğmesine basın.",
    ],
    terms: &[],
    notes: &[
        "Arama: Üstteki kutu faturayı, teklifi, tahsilatı, ödemeyi, çeki, eski faturayı, ürünü ve \
         cariyi bulur. Faturayı numarasıyla ya da \"Matbu no\" ile arayabilirsiniz. Çeki çek \
         numarasıyla arayın. Sonuç çeki getiren tahsilatı açar.",
        "Son açılanlar: Arama kutusu boşken, kutuya basın. Dirhem en son açtığınız sekiz kaydı \
         gösterir. Liste bu tarayıcıda durur ve yalnız size görünür.",
        "Klavye: / tuşu imleci arama kutusuna götürür. ↑ ve ↓ tuşları sonuçlar arasında gezer. \
         Enter tuşu seçili sonucu açar. Ctrl ve S tuşları birlikte açık formu kaydeder.",
        "Tutarları 1.234,56 biçiminde yazın. Binlik ayracı nokta, kuruş ayracı virgüldür.",
        "Belge ekleri: Bir kayda fotoğraf ya da PDF ekleyebilirsiniz. Dosya en çok 15 MB \
         olabilir. Dirhem büyük fotoğrafı küçültür ve JPEG olarak saklar. Fotoğraftaki yazı \
         okunur kalır.",
        "Taslak belgeyi değiştirebilir ve silebilirsiniz. Kesinleşen belgeyi değiştiremezsiniz. \
         Kesinleşen belge yanlışsa, belgeyi iptal edin. Sonra doğrusunu yeniden kesin.",
        "\"İşlemler\": Sayfanın sağ üstündeki menüdür. Sayfada birden çok işlem varsa, işlemler bu \
         menüdedir. Tek işlem varsa, menü yerine o işlemin düğmesi görünür.",
        "Silen ya da geri alınamayan bir işi yapan düğme önce bir pencerede onay ister. \
         \"Vazgeç\" düğmesi ve Esc tuşu hiçbir şeyi değiştirmez.",
        "Ay sonu kilidi bir dönemi kilitler. Kilitli döneme kayıt ekleyemezsiniz. O dönemin \
         belgelerini iptal edemezsiniz.",
        "Dirhem her değişikliği, kimin ve ne zaman yaptığıyla saklar. Kartların ve belgelerin \
         altındaki \"Geçmiş\" kutusu bu kayıtları gösterir.",
        "Menüde bir sayfayı ya da düğmeyi göremiyorsanız, rolünüzde o izin yoktur. İzin için \
         yöneticinize sorun.",
        "Hata kutusu: Bir iş yapılamazsa, Dirhem nedeni kırmızı bir kutuda yazar. Kutudaki düğme \
         eksiği tamamlayacağınız sayfayı açar. Örnek: \"Kuru gir\" düğmesi \"Kurlar\" sayfasını o \
         günle açar. Formda kaydedilmemiş bilgi varsa, sayfa yeni sekmede açılır. Form eski \
         sekmede bekler.",
        "Tarih uyarısı: Belge formunda tarihi seçtiğinizde Dirhem dönem kilidine ve kura bakar. \
         Sorun varsa, tarihin altında bir kutu çıkar. Kutudaki düğme sorunu gidereceğiniz sayfayı \
         açar.",
        "Kasa ya da banka hesabını seçtiğinizde, hesabın bakiyesi alanın altında yazar. Paranın \
         çıktığı alanlarda bakiyenin yanında \"Para girişi\" bağlantısı vardır. Bağlantı \"Kasa \
         ve banka\" sayfasını açar ve o hesaba para girişinin yollarını gösterir. Formda \
         kaydedilmemiş bilgi varsa, sayfa yeni sekmede açılır.",
        "\"Aynısından yeni\": Faturanın, alışın ve masraf fişinin \"İşlemler\" menüsündedir. Yeni \
         form o belgenin bilgileriyle açılır. Tarih bugündür. Bilgileri denetleyin, sonra \
         kaydedin.",
        "\"Yeniden dene\": Bir liste yüklenemezse bu düğmeye basın. Dirhem yalnız yüklenemeyen \
         bölümü yeniden yükler. Formdaki bilgiler silinmez.",
        "Hata kodu: Beklenmeyen bir hatada kutu altı harfli bir kod gösterir. \"Kodu kopyala\" \
         düğmesine basın ve kodu yöneticinize gönderin. Yönetici kaydı \"Hata kayıtları\" \
         sayfasında bulur.",
        "Oturum: Uzun süre işlem yapmazsanız oturum kapanır. Sayfanın üstünde sarı bir çubuk \
         çıkar. Parolanızı çubuğa yazın. Sayfadaki bilgiler silinmez. Sonra yarım kalan işi \
         yeniden yapın.",
    ],
    related: &[("Ana sayfa", "/"), ("Hatırlatmalar", "/hatirlatmalar")],
};

// ---------------------------------------------------------------------------------------------
// Cariler ve para
// ---------------------------------------------------------------------------------------------

static PARTIES: Topic = Topic {
    title: "Cariler",
    about: "Bu sayfa müşteri ve tedarikçi kartlarını listeler. Her kart carinin bakiyesini ve \
            iletişim bilgisini gösterir. Kartın sağındaki simgeler sık yapılan işleri açar.",
    steps: &[
        "Bir cariyi bulmak için kutuya unvanını, vergi numarasını ya da telefonunu yazın.",
        "Yalnız müşterileri ya da yalnız tedarikçileri görmek için \"Müşteriler\" ya da \
         \"Tedarikçiler\" düğmesine basın.",
        "Yalnız size borcu olan carileri görmek için \"Bakiye\" kutusundan \"Bize borçlu\"yu \
         seçin. Bakiyesi olmayan cariler listeden çıkar.",
        "Borcu en eski olan cariyi başta görmek için \"Sıra\" kutusundan \"En eski borç\"u seçin. \
         Açık faturası en eski olan cari listenin başına gelir.",
        "Carinin hesabını görmek için karttaki adına basın. Carinin sayfası açılır ve bakiyeyi, \
         açık faturaları ve son işlemleri gösterir.",
        "Sık yapılan bir iş için kartın sağındaki simgeye basın. Simgelerin anlamı \"Ekranda \
         gördükleriniz\" bölümündedir.",
        "Yeni müşteri ya da tedarikçi için \"Yeni cari\"ye basın.",
    ],
    terms: &[
        (
            "Telefon simgesi",
            "Cariyi arar. Simge yalnız kartta telefon yazılıysa görünür.",
        ),
        ("Belge simgesi", "Carinin ekstresini açar."),
        ("Aşağı ok", "Bu müşteri için yeni tahsilat sayfasını açar."),
        ("Yukarı ok", "Bu tedarikçi için yeni ödeme sayfasını açar."),
        ("Kalem simgesi", "Kartın düzenleme sayfasını açar."),
        (
            "bize borçlu / biz borçluyuz",
            "Carinin bakiyesidir. Her para biriminin bakiyesi ayrı yazar.",
        ),
        (
            "En eski açık fatura",
            "Carinin açık faturalarından en eskisinin tarihidir. Gün sayısı, faturanın tarihinden \
             bugüne geçen gündür. Yazı 31 günden sonra sarı, 61 günden sonra turuncu, 91 günden \
             sonra kırmızıdır.",
        ),
        (
            "pasif",
            "Artık kullanılmayan caridir. Pasif cari yeni belgelerde çıkmaz.",
        ),
    ],
    notes: &[
        "Cariyi silemezsiniz. Bir cariyle artık çalışmıyorsanız, kartın düzenleme sayfasında \
         \"Aktif\" işaretini kaldırın.",
        "Bir cari hem müşteri hem tedarikçi olabilir.",
        "Pasif carileri görmek için \"Pasifleri de göster\"i işaretleyin.",
    ],
    related: &[
        ("Vade ve bakiyeler", "/vade"),
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
    ],
};

static PARTY: Topic = Topic {
    title: "Cari sayfası",
    about: "Bu sayfa bir carinin hesabını gösterir: bakiye, açık ve vadesi geçmiş tutarlar, son \
            işlemler ve kart bilgileri.",
    steps: &[
        "Bir işi başlatmak için üstteki düğmelerden birine basın. \"Fatura kes\" ve \"Teklif \
         ver\" yeni belgeyi bu müşteriyle açar. \"Tahsilat\" yalnız müşteride, \"Ödeme\" yalnız \
         tedarikçide görünür.",
        "Her para biriminin hesabına hesap kutusunda bakın. Kutu bakiyeyi, açık alacağı ya da \
         borcu ve vadesi geçmiş kısmı gösterir. Vadesi geçmiş kısım kırmızıdır.",
        "Son hareketlere \"Son işlemler\" bölümünde bakın. Bir harekete basarsanız, belgenin \
         sayfası açılır.",
        "Açılış kalemi yanlışsa, \"Son işlemler\" bölümünde kaleme basın. Kalemin sayfası \
         açılır ve kalemi orada düzeltirsiniz.",
        "Açık tutarın hangi belgelerden geldiğini görmek için hesap kutusundaki açık tutara \
         basın. Açık faturaların listesi açılır.",
        "Eşlenmemiş avansı bir faturaya eşlemek için \"Eşlenmemiş avans\" satırındaki kayda \
         basın. Kaydın sayfası açılır.",
        "Bütün hareketleri görmek için \"Tüm hareketler →\" bağlantısına basın. Ekstre açılır.",
        "Kart bilgilerini değiştirmek için \"Düzenle\"ye basın.",
    ],
    terms: &[
        (
            "Cari bize borçlu / Biz cariye borçluyuz",
            "Bakiyenin yönünü gösterir. \"Hesap kapalı\" yazıyorsa, bakiye yoktur.",
        ),
        (
            "Carinin avansı / Verdiğimiz avans",
            "Henüz bir faturaya eşlenmemiş tahsilat ya da ödeme. Bakiye, açık tutarlardan bu \
             avans kadar farklıdır.",
        ),
        (
            "Son işlemler",
            "Artı tutar carinin bize borcunu artırır. Örneğin satış faturası artıdır. Eksi tutar \
             borcu azaltır. Örneğin tahsilat eksidir.",
        ),
        (
            "Risk limiti",
            "Kartta yazılan limiti ve kalan kısmı gösterir. Limit aşılırsa, \"aşıldı\" yazar. \
             Limit yalnız bilgi içindir ve satışı engellemez.",
        ),
        (
            "Portföydeki çek",
            "Bu müşteriden alınan ve henüz tahsil edilmeyen çeklerdir.",
        ),
        (
            "Anlaşmalı fiyatlar",
            "Bu müşteriye özel fiyatlardır. Her fiyatın yanında son fatura fiyatı yazar. Yeni \
             fiyatı fatura satırındaki \"Anlaşmalı yap\" düğmesi ekler. \"Değiştir\" fiyatı \
             yerinde düzeltir, \"Kaydet\" ya da Enter tuşu kaydeder. \"Kaldır\" önce onay ister. \
             Fiyat kalkınca, Dirhem sonraki faturada son fatura fiyatını, o da yoksa liste \
             fiyatını önerir.",
        ),
        ("Geçmiş", "Kartı kimin, ne zaman değiştirdiğini gösterir."),
    ],
    notes: &[
        "Carinin birden çok para biriminde hesabı varsa, sayfa toplam bakiyenin bugünkü kurla EUR \
         karşılığını da gösterir.",
        "Hesap kutusundaki \"Muhasebe ayrıntısı\" satırı borç ve alacak toplamlarını gösterir. \
         Bu bilgi müşavir içindir.",
        "\"Fatura kes\" ve \"Teklif ver\" yalnız aktif müşteride görünür.",
    ],
    related: &[
        ("Cariler", "/cariler"),
        ("Vade ve bakiyeler", "/vade"),
        ("Çekler", "/cekler"),
    ],
};

static PARTY_FORM: Topic = Topic {
    title: "Cari kartı",
    about: "Bu sayfada yeni cari açarsınız ya da var olan kartın bilgilerini değiştirirsiniz. \
            Kartın para birimi, vadesi ve iskontosu bu cariye açılan yeni belgelere kendiliğinden \
            gelir.",
    steps: &[
        "Unvanı yazın.",
        "\"Müşteri\", \"Tedarikçi\" ya da ikisini birden işaretleyin.",
        "Vergi dairesini, vergi numarasını, telefonu, e-postayı ve adresi yazın.",
        "\"Varsayılan para birimi\"ni seçin. Bu cariye açılan belge bu para birimiyle başlar.",
        "\"Vade (gün)\" kutusuna gün sayısını yazın. Dirhem belgenin vadesini bu güne göre \
         önerir.",
        "Cari müşteriyse, varsayılan iskontoyu yazın. İsterseniz risk limitini de yazın.",
        "Cari tedarikçiyse, yerini, ödeme koşulunu ve banka bilgilerini yazın. Banka bilgileri \
         IBAN ve SWIFT kodudur.",
        "\"Kaydet\"e basın.",
    ],
    terms: &[
        (
            "Risk limiti",
            "Müşterinin açık hesabı için düşündüğünüz üst sınırdır. Bir para biriminin kutusu \
             boşsa, o para biriminde limit yoktur.",
        ),
        (
            "e-Fatura kullanıyor",
            "Müşteri de e-Fatura kullanıyorsa işaretleyin. Faturayı keserken Dirhem e-Fatura'yı \
             önerir. Vergi no alanında 9 haneli VKN olmalıdır.",
        ),
        (
            "Aktif",
            "İşareti kaldırılan cari pasif olur. Pasif cari listelerde ve yeni belgelerde \
             görünmez. Carinin eski kayıtları kalır.",
        ),
    ],
    notes: &[
        "Dikkat: \"Müşteri\" ya da \"Tedarikçi\" işaretini kaldırmadan önce kartı kontrol edin. \
         \"Müşteri\" işareti kalkınca, Dirhem iskontoyu ve risk limitlerini siler. \"Tedarikçi\" \
         işareti kalkınca, Dirhem yeri ve ödeme koşulunu siler.",
        "Cariyi silemezsiniz. Cari artık kullanılmayacaksa, \"Aktif\" işaretini kaldırın. Cari \
         pasif olur.",
        "\"Kaydet\"e bastığınızda Dirhem bütün alanları bir seferde denetler. Her hata kendi \
         alanının altında yazar. Alttaki kutu kaç yerde düzeltme gerektiğini söyler.",
        "Kaydedilmeyen bir değişiklik varken başka bir sayfaya geçerseniz, Dirhem önce sorar.",
        "Kart açmak ve değiştirmek için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir.",
    ],
    related: &[("Cariler", "/cariler")],
};

static EXPENSES: Topic = Topic {
    title: "Giderler",
    about: "Kira, elektrik ve kırtasiye gibi işletme giderlerini masraf fişiyle kaydedersiniz. \
            Her dönem tekrarlanan giderler için şablon açarsınız.",
    steps: &[
        "Yeni gider için \"Yeni masraf fişi\"ne basın. Fiş kendi sayfasında açılır.",
        "Bir fişi açmak için kartına basın. Fişin sayfası ayrıntıyı, belge eklerini ve geçmişi \
         gösterir.",
        "Listeyi tarihe göre süzmek için \"Başlangıç\" ve \"Bitiş\" tarihlerini yazın.",
        "Yalnız bir kategorinin fişlerini görmek için \"Kategori\" kutusundan kategoriyi seçin.",
        "Her dönem gelen bir gider için \"Tekrarlayan\" sekmesini seçin.",
        "Şablon açmak için \"Yeni şablon\"a basın.",
        "Şablonun dönemi gelince, şablonun satırındaki \"Fişi kes…\" düğmesine basın. Dirhem o \
         dönemin fişini kesmek için bir bölüm açar.",
        "Gider türlerini düzenlemek için \"Gider kategorileri\" sekmesini seçin.",
        "Yeni tür için \"Yeni kategori\"ye, var olan tür için satırdaki kalem simgesine basın. \
         Form hemen altında açılır.",
    ],
    terms: &[
        (
            "Masraf fişleri",
            "Kaydettiğiniz giderlerin listesidir. Her kart bir fiştir.",
        ),
        (
            "Tekrarlayan",
            "Kira gibi her dönem tekrarlanan giderlerin şablonlarıdır. Dönemi gelen şablon \
             \"Hatırlatmalar\" sayfasında da görünür. \"Fişi kes…\" satırın altında bir bölüm \
             açar. Bu bölümde tutarı düzeltebilirsiniz. \"Fişi kes\" o dönemin fişini keser.",
        ),
        (
            "Gider kategorileri",
            "Giderlerin türleridir. Bu sekmeyi yalnız firma ayarlarını değiştirebilen kullanıcı \
             görür.",
        ),
        (
            "kesinleşti / iptal",
            "Fişin durumudur. Kesilen fiş hemen kesinleşir. İptal edilen fiş listede kalır, soluk \
             görünür ve tutarının üstü çizilir.",
        ),
        (
            "veresiye",
            "Ödenmemiş giderdir. Dirhem tutarı tedarikçiye borç yazar.",
        ),
        (
            "pasif",
            "\"Aktif\" işareti kaldırılan kategori ya da şablondur. Pasif kategoriyi yeni fişte \
             seçemezsiniz. Dirhem pasif şablonu hatırlatmaz.",
        ),
        (
            "Primler (personel maliyeti)",
            "\"Kategori\" kutusundaki bu seçenek bütün prim kategorilerinin fişlerini gösterir. \
             Prim kategorisi, \"Personel maliyetine sayılır\" işareti olan kategoridir.",
        ),
        (
            "Süzgeci temizle",
            "Tarih ve kategori süzgecini kaldırır. Bütün fişler görünür.",
        ),
        (
            "Ataş simgesi",
            "Fişin belge eki vardır. Ek, faturanın ya da fişin fotoğrafıdır ya da PDF'idir.",
        ),
    ],
    notes: &[
        "Liste bu ayın fişleriyle açılır. Bu ayda fiş yoksa, liste bütün fişleri gösterir.",
        "Kesinleşen fişi değiştiremezsiniz. Fiş yanlışsa, fişin sayfasında \"İşlemler\" menüsünden \"İptal et\"i seçin. \
         Açılan bölüme iptalin nedenini yazın. Sonra doğru fişi yeniden kesin.",
        "Sayfa ilk açılışta bu ayın fişlerini gösterir. Önceki aylar için \"Başlangıç\" tarihini \
         değiştirin. Alttaki toplam iptal edilen fişleri saymaz.",
        "Yeni şablon %20 KDV ve ayın 1'iyle başlar. Para birimi, kullanımdaki hesapların para \
         birimidir.",
        "Kategorinin bağlı olduğu hesap müşavir içindir. Hesaplara \"Muhasebe ayrıntısı\" \
         satırında bakın.",
        "Kategorinin \"KDV %\" alanı, masraf fişine gelen KDV oranıdır. Alan boşsa, fişe %16 \
         gelir.",
        "Demirbaş alımını da bu sayfada, \"Demirbaş alımı\" kategorisiyle kaydedin. Demirbaşın \
         kartını sonra \"Demirbaşlar\" sayfasında açın.",
        "Sigorta ve ihtiyat sandığı primlerini de bu sayfada kaydedin. Kategori \"Sosyal sigorta \
         primleri\" ya da \"İhtiyat sandığı primleri\"dir. \"Personel\" sayfasındaki prim \
         düğmeleri aynı fişi açar.",
        "Bir şablondan her dönem için yalnız bir fiş kesebilirsiniz. O dönemin fişi iptal \
         edilirse, fişi yeniden kesebilirsiniz.",
        "Şablon eklemek ve değiştirmek için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir.",
        "Ödeme yerinde \"geçiş öncesi\" yazan fiş eski programdan gelir. Ödemesi açılış \
         bakiyelerinin içindedir. Kasa ve banka bakiyesi bu fişle değişmez.",
        "Açık sekme sayfanın adresinde durur. Adresi saklarsanız, aynı sekme açılır. Tarayıcının \
         geri tuşu önceki sekmeye döner.",
    ],
    related: &[
        ("Demirbaşlar", "/demirbaslar"),
        ("Hatırlatmalar", "/hatirlatmalar"),
        ("Kasa ve banka", "/kasa-banka"),
    ],
};

static EXPENSE_NEW: Topic = Topic {
    title: "Yeni masraf fişi",
    about: "Bu sayfada bir gideri masraf fişiyle kaydedersiniz. Fiş kesilince hemen kesinleşir. \
            Masraf fişinin taslağı yoktur.",
    steps: &[
        "Tarihi yazın.",
        "Kategoriyi seçin. KDV oranı kategoriden gelir.",
        "Kategori bir prim kategorisiyse, \"Personel\" kutusundan primin personelini seçin.",
        "Açıklamayı yazın. Örnek: \"Kasım kirası\".",
        "Ödemeyi seçin. Seçenekler \"Peşin (kasa/banka)\" ve \"Veresiye (tedarikçiye borç)\" \
         ödemesidir.",
        "Ödeme peşinse, ödenen hesabı seçin.",
        "Ödeme veresiyeyse, tedarikçiyi seçin.",
        "Para birimini seçin.",
        "Faturadaki tutarı yazın. Faturada yalnız genel toplam varsa, genel toplamı yazın.",
        "Tutarın yanındaki kutuyu kontrol edin. Kutu \"KDV dahil\" ile başlar. Tutar KDV \
         hariçse, \"KDV hariç\"i seçin.",
        "KDV oranını kontrol edin. Faturada başka bir oran yazıyorsa, oranı değiştirin. KDV \
         tutarı kutusu boşsa, Dirhem KDV tutarını hesaplar.",
        "KDV hariç tutarı, KDV'yi ve toplamı alttaki satırlarda kontrol edin.",
        "\"Fişi kes\"e basın. Bir alan eksik ya da hatalıysa, nedeni alanın altında yazar.",
        "Açılan fiş sayfasında \"Fotoğraf ya da PDF ekle\"ye basın. Faturanın ya da fişin \
         fotoğrafını seçin.",
    ],
    terms: &[
        (
            "KDV dahil",
            "Tutarın içinde KDV vardır. Faturadaki genel toplam ya da yekün KDV dahildir. \
             Dirhem KDV'yi bu tutarın içinden hesaplar.",
        ),
        (
            "KDV %",
            "Kategorinin KDV oranıdır. Kategoride oran yoksa, %16 gelir. %16 genel orandır.",
        ),
        (
            "KDV indirilmez (gidere eklenir)",
            "İşaretliyse, Dirhem KDV'yi indirilecek KDV'ye değil, giderin kendisine yazar.",
        ),
        (
            "Veresiye (tedarikçiye borç)",
            "Gider ödenmemiştir. Dirhem tutarı tedarikçiye borç yazar. Borcu sonra \"Ödemeler\" \
             sayfasından ödersiniz.",
        ),
        (
            "Belge no",
            "Faturanın ya da fişin üstündeki numaradır. Bu alan isteğe bağlıdır.",
        ),
        (
            "Personel",
            "Primin kimin için olduğunu gösterir. Fiş o personelin sayfasındaki \"Primler\" \
             listesinde de görünür. Kutu yalnız prim kategorisinde çıkar ve isteğe bağlıdır.",
        ),
        (
            "Yeni prim fişi",
            "\"Personel\" sayfasındaki prim düğmesi masraf fişini bu adla açar. Kategori seçili \
             gelir. Para birimi TL ile başlar.",
        ),
        (
            "Vazgeç",
            "Fişi kesmeden listeye döner. Yazdıklarınız silinir.",
        ),
    ],
    notes: &[
        "Kesilen fişte bir alan yanlışsa, fişin sayfasında \"İşlemler\" menüsünden \"Düzelt\"i \
         seçin. Dirhem eski fişi iptal eder ve düzeltilmiş fişi keser.",
        "Prim kategorisi, \"Personel maliyetine sayılır\" işareti olan kategoridir. Birkaç kişinin \
         primi tek fişteyse, \"Personel\" kutusunu boş bırakın.",
        "\"Personel\" kutusunu yalnız \"Personel ve maaş\" izni olan kullanıcılar görür.",
        "Ödenen hesabın para birimi giderin para birimiyle aynı olmalıdır. Para birimini \
         değiştirirseniz, hesabı yeniden seçin.",
        "Yalnız aktif kategorileri seçebilirsiniz.",
        NEW_SUPPLIER,
        "Kategorilerin KDV oranları 2025 KDV Oranları Tüzüğü'ne göre girildi. Örnek: yemek %5, \
         akaryakıt %10, araç bakımı %16. Oranı \"Gider kategorileri\" sekmesinde \
         değiştirebilirsiniz.",
        "Para birimi, kullanımdaki kasa ve banka hesaplarının para birimiyle başlar.",
        "Form yarımken başka bir sayfaya geçerseniz, Dirhem önce sorar.",
    ],
    related: &[
        ("Giderler", "/giderler"),
        ("Ödemeler", "/odemeler"),
        ("Demirbaşlar", "/demirbaslar"),
    ],
};

static EXPENSE: Topic = Topic {
    title: "Masraf fişi",
    about: "Bu sayfa kesilmiş bir masraf fişini gösterir: tutarı, ödemesi, belge ekleri ve \
            geçmişi.",
    steps: &[
        "Fişin tarihine, kategorisine, ödemesine ve tutarlarına üstteki kutuda bakın.",
        "Faturanın ya da fişin fotoğrafını eklemek için \"Fotoğraf ya da PDF ekle\"ye basın. \
         Telefonda kamera da açılır. Dosya en çok 15 MB olabilir.",
        "Ekli bir belgeyi açmak için belgenin adına basın.",
        "Fişte bir alan yanlışsa, \"İşlemler\" menüsünden \"Düzelt\"i seçin. Form fişin değerleriyle \
         açılır.",
        "Yanlış alanı düzeltin. Örnek: tarih, tutar ya da kategori.",
        "\"Düzeltilmiş fişi kes\"e basın. Dirhem eski fişi iptal eder ve yerine yenisini keser.",
        "Gider hiç olmadıysa, \"İşlemler\" menüsünden \"İptal et\"i seçin. Başlığın altında bir bölüm \
         açılır.",
        "Bölüme iptalin nedenini yazın.",
        "\"Fişi iptal et\"e basın.",
    ],
    terms: &[
        ("kesinleşti / iptal", "Fişin durumudur."),
        (
            "Düzelt",
            "Kesinleşmiş fişi düzeltme formunda açar. Dirhem eski fişi iptal eder ve yerine \
             düzeltilmiş fişi keser. Belge ekleri yeni fişe geçer. Eski fiş listede \"iptal\" \
             olarak kalır.",
        ),
        (
            "veresiye",
            "Ödenmemiş giderdir. Yanında borç yazılan tedarikçinin adı yazar.",
        ),
        (
            "Karşılığı",
            "Dövizli fişin, fiş günü kuruyla TL ve EUR tutarıdır.",
        ),
        (
            "Geçmiş",
            "Fişi kimin, ne zaman kestiğini ve iptal ettiğini gösterir.",
        ),
    ],
    notes: &[
        "Dikkat: \"Fişi iptal et\"e basmadan önce fişi kontrol edin. İptal geri alınamaz. Dirhem \
         kaydı ters kayıtla geri alır. Fiş veresiyeyse, tedarikçiye yazılan borç düşer.",
        "Kesinleşmiş fiş yerinde değişmez. \"Düzelt\" eski fişi iptal eder ve yenisini keser.",
        "Düzeltme ve iptal için rolünüzde \"Fatura iptali\" izni gerekir. İzniniz yoksa, \
         \"Düzelt\" ve \"İptal et\" işlemleri görünmez.",
        "Kilitli dönemin fişini düzeltemez ve iptal edemezsiniz.",
        "Geçiş öncesinden gelen masrafta \"Düzelt\" işlemi yoktur.",
    ],
    related: &[("Giderler", "/giderler"), ("Demirbaşlar", "/demirbaslar")],
};

static PAYROLL: Topic = Topic {
    title: "Personel",
    about: "Bu sayfa personel kartlarını, her ay yazılan maaşları, maaş ödemelerini ve girilen \
            primleri gösterir. Ödenmemiş maaş, personelin kartında \"Ödenecek\" diye yazar.",
    steps: &[
        "Yeni personel için \"İşlemler\" menüsünden \"Yeni personel\"i seçin.",
        "Kartın sayfasında ad soyadı, görevi ve net maaşı yazın.",
        "Her ay \"İşlemler\" menüsünden \"Ayın maaşlarını yaz\"ı seçin. Başlığın altında bir bölüm \
         açılır.",
        "Bölümde dönemi seçin.",
        "O ay maaş alacak personeli işaretleyin.",
        "Gerekiyorsa, net maaşı düzeltin ya da bir ek tutar yazın. Ek tutar prim ya da mesai \
         olabilir.",
        "\"Maaşları yaz\"a basın. Bir satırda sorun varsa, nedeni o satırın altında yazar.",
        "Maaşı ödediğinizde, personelin kartındaki \"Öde\"ye basın. \"İşlemler\" menüsündeki \
         \"Maaş öde\" de aynı bölümü açar.",
        "Açılan bölümde ödenen hesabı seçin.",
        "Ödenen tutarı yazın.",
        "\"Öde\"ye basın. Dirhem ödemeyi kaydeder.",
        "Bir personelin yazılan maaşlarını ve ödemelerini görmek için kartına ya da ekstre \
         simgesine basın. Kart bilgilerini de bu sayfada değiştirebilirsiniz.",
        "Yanlış yazılan bir maaşı ya da ödemeyi geri almak için alttaki listede satırın \"İptal \
         et\" düğmesine basın. Dirhem iptalin nedenini satırın altında sorar.",
        "Sigorta primi için \"İşlemler\" menüsünden \"Sosyal sigorta primi gir\"i seçin. Prim fişinin \
         sayfası açılır.",
        "İhtiyat sandığı primi için \"İşlemler\" menüsünden \"İhtiyat sandığı primi gir\"i \
         seçin.",
        "Prim fişinde tutarı yazın. Sonra \"Fişi kes\"e basın.",
        "Kaydedilen primlere sayfanın altındaki \"Girilen primler\" listesinde bakın.",
    ],
    terms: &[
        (
            "Sosyal sigorta primi gir / İhtiyat sandığı primi gir",
            "Primi masraf fişiyle kaydedersiniz. Bu işlem fişi kendi kategorisi seçili açar. Fişte \
             \"Personel\" kutusundan primin personelini seçin. Aynı işlemler personelin kendi \
             sayfasında da vardır.",
        ),
        (
            "Girilen primler",
            "Prim fişlerinin listesidir. En yeni fiş üsttedir. Fişi açmak için satırdaki \
             kategori adına basın.",
        ),
        (
            "Tümü Giderler'de",
            "\"Giderler\" sayfasını açar. Liste yalnız prim fişlerini gösterir.",
        ),
        (
            "Ayın maaşlarını yaz",
            "Dirhem o ayın maaşını personele borç yazar. Kasadan para çıkmaz. Muhasebede bu işin \
             adı maaş tahakkukudur.",
        ),
        ("Ödenecek", "Yazılan ama henüz ödenmeyen maaştır."),
        (
            "Öde",
            "Bu düğme yalnız ödenecek maaşı olan personelin kartında görünür.",
        ),
        (
            "ayrıldı",
            "Kartında \"Aktif\" işareti kaldırılan personeldir. \"Ayın maaşlarını yaz\" \
             bölümünde görünmez. Kalan alacağını ödeyebilirsiniz.",
        ),
        (
            "kesinleşti / iptal",
            "Yazılan maaşın ve ödemenin durumudur.",
        ),
    ],
    notes: &[
        "Dikkat: Bir kaydı iptal etmeden önce doğru satırı seçtiğinizi kontrol edin. İptal geri \
         alınamaz. Dirhem iptali ters kayıtla yapar.",
        "İptal için \"Fatura iptali\" izni gerekir. İzniniz yoksa, \"İptal et\" düğmesi görünmez.",
        "Maaşlar yalnız TL'dir. Maaşı yalnız TL kasa ya da TL banka hesabından ödeyebilirsiniz. \
         TL hesap yoksa, \"Maaş öde\" bölümü hesap açma bağlantısını gösterir.",
        "Bir kişinin bir ayın maaşını yalnız bir kez yazabilirsiniz. Düzeltmek için önce yazılan \
         maaşı iptal edin.",
        "Ödenecek tutardan fazlasını ödeyemezsiniz. Maaş avansı yoktur.",
        "Listeler son 40 yazılan maaşı, ödemeyi ve prim fişini gösterir. Eski maaşlar ve \
         ödemeler personelin ekstresindedir.",
        "\"Geçiş öncesi\" yazan maaş eski programdan gelir. Bu maaş ödendi. Personelin \
         bakiyesine ve ekstresine girmez.",
        "Prim fişini fişin kendi sayfasında düzeltir ya da iptal edersiniz.",
        "Prim kategorisi, \"Personel maliyetine sayılır\" işareti olan gider kategorisidir. \
         Kategorileri \"Giderler\" sayfasında düzenlersiniz.",
        "Maaşların ve primlerin toplamı \"Raporlar\" sayfasındaki \"Personel maliyeti\" \
         raporundadır.",
        "Bu sayfayı yalnız \"Personel ve maaş\" izni olan kullanıcılar görür.",
    ],
    related: &[
        ("Giderler", "/giderler"),
        ("Kasa ve banka", "/kasa-banka"),
        ("Raporlar", "/raporlar"),
    ],
};

static EMPLOYEE: Topic = Topic {
    title: "Personel kartı",
    about: "Bu sayfa bir personeli gösterir: ödenecek maaşı, ekstresi, primleri ve kart bilgileri. \
            Ekstre yazılan maaşları ve ödemeleri listeler. Yeni personeli de bu formla açarsınız.",
    steps: &[
        "Yeni personel için ad soyadı ve net maaşı yazın.",
        "\"Kaydet\"e basın.",
        "Var olan personelde net maaşa ve ödenecek tutara sayfanın üstünde bakın.",
        "Bu personelin ayın maaşını yazmak için \"İşlemler\" menüsünden \"Ayın maaşını yaz\"ı \
         seçin.",
        "Maaşı ödemek için \"İşlemler\" menüsünden \"Maaş öde\"yi seçin. Ödeme bölümü özetin altında \
         açılır.",
        "Yazılan maaşlara, ödemelere ve her satırdan sonra kalan bakiyeye \"Ekstre\" bölümünde \
         bakın.",
        "Bu personelin sigorta primi için \"İşlemler\" menüsünden \"Sosyal sigorta primi gir\"i \
         seçin. Prim fişi bu personel seçili açılır.",
        "Bu personelin ihtiyat sandığı primi için \"İşlemler\" menüsünden \"İhtiyat sandığı primi \
         gir\"i seçin.",
        "Prim fişinde tutarı yazın. Sonra \"Fişi kes\"e basın.",
        "Bu personelin primlerine \"Primler\" bölümünde bakın.",
        "Kart bilgilerini \"Kart bilgileri\" bölümünde değiştirin.",
        "\"Kaydet\"e basın.",
    ],
    terms: &[
        (
            "Net maaş (TL)",
            "Aylık net maaştır. \"Ayın maaşlarını yaz\" bu tutarı önerir. Tutarı o ay için ayrıca \
             düzeltebilirsiniz.",
        ),
        ("Ödenecek", "Yazılan ama henüz ödenmeyen maaştır."),
        (
            "Ayın maaşını yaz",
            "Dirhem o ayın maaşını bu personele borç yazar. Kasadan para çıkmaz. Bu işlem ayrılan \
             personelde görünmez.",
        ),
        (
            "Maaş öde",
            "Ödeme bölümünü açar. Ödenecek maaş yoksa, bölüm bunu yazar. O durumda önce ayın \
             maaşını yazın.",
        ),
        (
            "Fazla ödenen",
            "Ekstrede bakiye eksiye düşmüştür. Maaş, ayın son günü yazılan maaştan önce \
             ödenmiştir. O ayın maaş satırı bakiyeyi kapatır.",
        ),
        (
            "Aktif",
            "İşareti kaldırılan personel ayrılmış sayılır. \"Ayın maaşlarını yaz\" bölümünde \
             görünmez. Kalan alacağını ödeyebilirsiniz.",
        ),
        (
            "Sosyal sigorta primi gir / İhtiyat sandığı primi gir",
            "Primi masraf fişiyle kaydedersiniz. Bu işlem fişi kendi kategorisi ve bu personel \
             seçili açar.",
        ),
        (
            "Primler",
            "Bu personele bağlı prim fişlerinin listesidir. En yeni fiş üsttedir. Fişi açmak için \
             satırdaki kategori adına basın.",
        ),
        ("Geçmiş", "Kartı kimin, ne zaman değiştirdiğini gösterir."),
    ],
    notes: &[
        "Personel kartını silemezsiniz. Personel ayrılınca, kartındaki \"Aktif\" işaretini \
         kaldırın.",
        "Prim fişini fişin kendi sayfasında düzeltir ya da iptal edersiniz. Primler ekstreye ve \
         ödenecek tutara girmez.",
        "Personeli seçilmeyen prim fişi bu sayfada görünmez. O fiş \"Personel\" sayfasındaki \
         \"Girilen primler\" listesindedir.",
        "Ödenecek tutardan fazlasını ödeyemezsiniz. Maaş avansı yoktur.",
        "Yazılan maaşı ve ödemeyi \"Personel\" sayfasındaki listelerde iptal edersiniz.",
        "Görev, kimlik no, telefon, işe giriş ve IBAN isteğe bağlıdır.",
        "IBAN'ı boşluklu yazabilirsiniz. IBAN geçersizse, alanın altında bir uyarı çıkar.",
        "Bu sayfayı yalnız \"Personel ve maaş\" izni olan kullanıcılar görür.",
    ],
    related: &[
        ("Personel", "/personel"),
        ("Giderler", "/giderler"),
        ("Kasa ve banka", "/kasa-banka"),
    ],
};

static FIXED_ASSETS: Topic = Topic {
    title: "Demirbaşlar",
    about: "Bu sayfa işletmenin demirbaşlarını listeler. Her kart demirbaşın ne olduğunu, ne \
            zaman, kimden ve kaça alındığını gösterir. Liste yalnız kayıt içindir. Dirhem \
            amortisman hesaplamaz, amortisman hesabı mali müşavirdedir.",
    steps: &[
        "Önce demirbaşın alımını \"Giderler\" sayfasında masraf fişiyle kaydedin.",
        "Fişte \"Demirbaş alımı\" kategorisini seçin.",
        "Bu sayfada üstteki sarı kutuda \"Listeye ekle\"ye basın. Yeni kart sayfası fişteki \
         bilgilerle dolu açılır.",
        "Fişi olmayan eski bir demirbaş için \"Yeni demirbaş\"a basın. Boş bir kart açılır.",
        "Bir demirbaşın kartını açmak için kartına basın.",
        "Alım fişini açmak için karttaki \"Masraf fişi\" bağlantısına basın.",
    ],
    terms: &[
        (
            "Masraf fişi",
            "Demirbaşın alım fişidir. Bağlantı fişin sayfasını açar.",
        ),
        (
            "elden çıktı",
            "Satılan ya da hurdaya ayrılan demirbaştır. Listede soluk görünür.",
        ),
        (
            "Elde … demirbaş",
            "Elden çıkmayan demirbaşların sayısını gösterir. Yanında alış bedellerinin alış günü \
             kuruyla EUR toplamı yazar.",
        ),
    ],
    notes: &[
        "Demirbaş elden çıkınca, kartı silmeyin. Kartına elden çıkarma tarihini yazın.",
        "İki kez girilen ya da yanlış açılan kartı, kartın sayfasındaki \"Kartı sil\" ile \
         silin.",
        "Bu liste muhasebe kaydı oluşturmaz. Kayıt masraf fişinden gelir.",
        "Kart açmak ve değiştirmek için \"Kart ekleme ve değiştirme\" izni gerekir. İzniniz \
         yoksa, \"Yeni demirbaş\" ve \"Listeye ekle\" düğmeleri görünmez.",
    ],
    related: &[("Giderler", "/giderler")],
};

static FIXED_ASSET: Topic = Topic {
    title: "Demirbaş kartı",
    about: "Bu sayfa bir demirbaşın kartıdır. Kart demirbaşın adını, alış bilgisini, bedelini, \
            bağlı masraf fişini, belge eklerini ve geçmişini gösterir. Yeni demirbaşı da bu \
            formla açarsınız.",
    steps: &[
        "Alımı masraf fişiyle kaydettiyseniz, \"Masraf fişi\" kutusundan fişi seçin. Ad, tarih, \
         tedarikçi, belge no ve bedel fişten gelir.",
        "Eksik bilgileri yazın.",
        "\"Kaydet\"e basın. Kartın sayfası açılır.",
        "Faturayı ya da garanti belgesini \"Belge ekleri\"nden ekleyin.",
        "Demirbaş satılınca ya da hurdaya ayrılınca, \"Elden çıkarma tarihi\"ni yazın.",
        "\"Kaydet\"e basın.",
    ],
    terms: &[
        (
            "Bedel",
            "Demirbaşın alış bedelidir. Bedel kendi para biriminde yazar.",
        ),
        (
            "Alış günü kuruyla",
            "Bedelin alış günü kuruyla TL ve EUR karşılığıdır.",
        ),
        (
            "kartı var",
            "Masraf fişi listesinde görünür. O fişe bağlı bir demirbaş kartı zaten vardır.",
        ),
        ("Geçmiş", "Kartı kimin, ne zaman değiştirdiğini gösterir."),
        (
            "Kartı sil",
            "Kartı siler. Silme geri alınmaz. Yalnız iki kez girilen ya da yanlış açılan kart \
             için kullanın.",
        ),
    ],
    notes: &[
        "Demirbaş elden çıkınca, kartı silmeyin. \"Elden çıkarma tarihi\"ni yazın.",
        "Belge eki olan kartı silemezsiniz.",
        "İptal edilen masraf fişine kart bağlayamazsınız.",
        "Kart muhasebe kaydı oluşturmaz. Kayıt masraf fişinden gelir.",
        "Kartı değiştirmek için \"Kart ekleme ve değiştirme\" izni gerekir. İzniniz yoksa, \
         alanları yalnız okuyabilirsiniz.",
    ],
    related: &[("Demirbaşlar", "/demirbaslar"), ("Giderler", "/giderler")],
};

static LOANS: Topic = Topic {
    title: "Krediler",
    about: "Bu sayfa işletmenin bankadan aldığı kredileri gösterir: ödeme planını, yaklaşan ve \
            gecikmiş taksitleri ve kalan anaparayı.",
    steps: &[
        "Yeni kredi için \"Yeni kredi\"ye basın. Kredinin kart sayfası açılır.",
        "Bir kredinin sayfasını açmak için kartına basın. Ödeme planı, taksit ödemeleri ve ekstre \
         bu sayfadadır.",
        "Önümüzdeki 30 günün taksitlerine alttaki \"Yaklaşan ve gecikmiş taksitler\" listesinde \
         bakın.",
        "Bir taksitin kredisini açmak için listedeki kartına basın.",
    ],
    terms: &[
        (
            "Kalan kredi borcu",
            "Devam eden kredilerin kalan anaparasıdır. Her para biriminin borcu ayrı yazar.",
        ),
        (
            "kullandırılmadı",
            "Kartı açılan ama parası henüz hesaba geçmeyen kredidir.",
        ),
        (
            "devam ediyor",
            "Kullandırılan ve taksitleri süren kredidir.",
        ),
        ("kapandı", "Anaparası biten kredidir."),
        (
            "Gecikmiş",
            "Vadesi geçen ama ödenmeyen taksitlerin toplamıdır.",
        ),
    ],
    notes: &[
        "Vadesi yaklaşan taksitler \"Hatırlatmalar\" sayfasında da görünür.",
        "Bu sayfayı yalnız \"Maliyet ve kârı görme\" izni olan kullanıcılar görür.",
    ],
    related: &[
        ("Hatırlatmalar", "/hatirlatmalar"),
        ("Kasa ve banka", "/kasa-banka"),
    ],
};

static LOAN_NEW: Topic = Topic {
    title: "Yeni kredi",
    about: "Bu sayfada kredinin kartını açarsınız. Kart tek başına para hareketi oluşturmaz. Önce \
            ödeme planını kaydedersiniz. Sonra krediyi kullandırırsınız ve tutar hesaba geçer.",
    steps: &[
        "Kredinin adını, bankayı ve kredi tutarını yazın.",
        "Para birimini seçin.",
        "Kullandırım tarihini yazın.",
        "Paranın yatacağı hesabı seçin. Hesabın para birimi kredinin para birimiyle aynı \
         olmalıdır.",
        "Banka kullandırımda masraf kestiyse, masrafı \"Kullandırım masrafı\" kutusuna yazın.",
        "\"Kaydet\"e basın. Kredinin sayfası açılır.",
        "Kredinin sayfasında önce bankanın planını \"Ödeme planı\" bölümüne yazın.",
        "Sonra kullandırımı \"Kullandır\" düğmesiyle kaydedin.",
    ],
    terms: &[(
        "Yıllık faiz %",
        "Bilgi içindir. Dirhem ödeme planını üretirken bu oranı öneri için kullanır.",
    )],
    notes: &[
        "Kullandırımdan önce kartı istediğiniz gibi değiştirebilir ve krediyi silebilirsiniz.",
        "Para birimi, kullanımdaki kasa ve banka hesaplarının para birimiyle başlar.",
        "Bir alan eksik ya da hatalıysa, Dirhem bütün sorunları bir seferde gösterir. Her sorun \
         kendi alanının altında yazar.",
    ],
    related: &[("Krediler", "/krediler")],
};

static LOAN: Topic = Topic {
    title: "Kredi sayfası",
    about: "Bu sayfa bir krediyi gösterir: kartı, ödeme planı, taksit ödemeleri ve ekstresi.",
    steps: &[
        "\"Ödeme planı\"na basın. Plan düğmelerin altında açılır.",
        "\"Planı üret\"e basın. Dirhem taksitleri hesaplar.",
        "Tutarları bankanın verdiği plana göre düzeltin. Anaparaların toplamı kredi tutarına eşit \
         olmalıdır.",
        "\"Planı kaydet\"e basın.",
        "\"Kullandır\"a basın. Bir bölüm açılır.",
        "\"Kullandırımı kaydet\"e basın. Dirhem kredi tutarından masrafı düşer ve kalanı seçilen \
         hesaba yazar. Kredi borcunu da kaydeder.",
        "Bir taksit ödenince, planda o taksitin \"Öde\" düğmesine basın. Taksitin altında bir \
         bölüm açılır.",
        "Ödeme tarihini, faizi ve varsa BSİV gibi masrafı yazın.",
        "Ödenen hesabı seçin.",
        "\"Ödemeyi kaydet\"e basın.",
        "Kredi erken kapanacaksa, \"Erken kapat\"a basın. Bir bölüm açılır.",
        "Bölümde kalan anaparayı, birikmiş faizi ve masrafı tek ödemeyle yazın.",
        "Kredinin kartını değiştirmek için \"Kartı düzenle\"ye basın.",
    ],
    terms: &[
        (
            "bekliyor / gecikmiş / ödendi / erken kapandı",
            "Taksitin durumudur.",
        ),
        (
            "Kur farkı",
            "Dövizli kredide, kullandırım günü kuru ile ödeme günü kuru arasındaki farkın TL \
             tutarıdır. Ekranda \"kur farkı kârı\", \"kur farkı zararı\" ya da \"kur farkı yok\" \
             yazar.",
        ),
        (
            "kullandırım günü kuruyla",
            "Dövizli kredide kalan anaparanın, kullandırım günü kuruyla TL karşılığıdır.",
        ),
        (
            "Kredi ekstresi",
            "Kullandırımın ve ödemelerin dökümüdür. İptalleri bu listeden yaparsınız.",
        ),
        (
            "Sil",
            "Yalnız kullandırılmayan kredide görünür. Basınca önce onay ister.",
        ),
    ],
    notes: &[
        "Dikkat: Yeni bir bölüm açmadan önce açık bölümü kaydedin. Sayfada aynı anda yalnız bir \
         bölüm açık durur. Yeni bölüm açılınca, önceki bölümde kaydedilmeyen bilgiler silinir.",
        "Kullandırımdan sonra tutarı, tarihi ve hesabı değiştiremezsiniz. Bunları değiştirmek \
         için kullandırımı iptal edin.",
        "Yanlış bir ödemeyi geri almak için ekstrede satırın \"İptal et\" düğmesine basın. Dirhem \
         iptalin nedenini satırın altında sorar. İptalden sonra taksit yeniden ödenmemiş görünür.",
        "Kullandırımı iptal etmek için önce bütün ödemeleri iptal edin.",
        "Ödenen taksitleri planda değiştiremezsiniz.",
        "Bir taksitin anaparasını bölüp ödeyemezsiniz. Faizi ve masrafı ödeme sırasında \
         düzeltebilirsiniz.",
        "İptal için \"Fatura iptali\" izni gerekir. İzniniz yoksa, \"İptal et\" düğmesi görünmez.",
    ],
    related: &[("Krediler", "/krediler"), ("Kasa ve banka", "/kasa-banka")],
};

static RATES: Topic = Topic {
    title: "Kurlar",
    about: "Bu sayfa KKTC Merkez Bankası'nın günlük kurlarını gösterir: EUR ve USD, alış ve satış. \
            Her belge kendi tarihindeki kuru bu tablodan alır.",
    steps: &[
        "Son 30 günün kurlarına tabloda bakın.",
        "Üstteki satıra bakın. Satır son kur çekmenin başarılı olup olmadığını söyler.",
        "Bir günün kuru eksikse, \"Kur gir\"e basın. Başlığın altında bir bölüm açılır.",
        "Bülten tarihini kontrol edin. Kutu bugünün tarihiyle gelir.",
        "Dövizi seçin.",
        "Alış ya da satış türünü seçin.",
        "\"1 birim döviz kaç TL\" kutusuna kuru yazın.",
        "\"Kaydet\"e basın.",
        "Var olan bir kuru düzeltmek için tablodaki çerçeveli rakama basın. Bölüm o günün kuruyla \
         açılır. Bölüm kurun nereden geldiğini de yazar: KKTC Merkez Bankası ya da kuru elle yazan kişi.",
    ],
    terms: &[
        (
            "elle",
            "Elle yazılan kurdur ve mavi görünür. Bankadan sonra gelen kur bu kurun üstüne yazmaz.",
        ),
        (
            "Çerçeveli rakam ve kalem",
            "Düzeltilebilen kurdur. Yalnız \"Kur girme ve düzeltme\" izni olan kullanıcı kuru \
             böyle görür.",
        ),
        (
            "—",
            "O gün için kur yoktur. İzniniz varsa, bu işarete basın. Kur bölümü açılır.",
        ),
    ],
    notes: &[
        "Dirhem kurları her gün KKTC Merkez Bankası'ndan kendiliğinden alır. Banka yarının kurunu \
         bugün yayımlar.",
        "09.12.2026'dan önceki kurlar TCMB'den alındı. Bu kurlar tabloda kalır.",
        "Kesilen belgeler kendi kurunu taşır. Bu sayfadaki düzeltme o belgeleri değiştirmez.",
        "Cuma günü yayımlanan kur cumartesi, pazar ve pazartesi için geçerlidir. Tatil öncesi \
         yayımlanan kur tatil günleri için de geçerlidir.",
        "Belgenin tarihinde ve öncesinde hiç kur yoksa, belge kesinleşmez. Bu durumda kuru bu \
         sayfada elle yazın.",
        "Hangi kurun kullanılacağını \"Firma ayarları\" sayfasında seçersiniz: alış ya da satış.",
        "Kur yazmak ve düzeltmek için rolünüzde \"Kur girme ve düzeltme\" izni gerekir.",
    ],
    related: &[("Firma ayarları", "/ayarlar")],
};

// ---------------------------------------------------------------------------------------------
// Ana sayfa ve hatırlatmalar
// ---------------------------------------------------------------------------------------------

static HOME: Topic = Topic {
    title: "Ana sayfa",
    about: "Ana sayfa günün özetini gösterir: bu ayın cirosu, kur, yedek durumu ve ilgilenmeniz \
            gereken işler. Bu işler hatırlatmalar, SKT'si yaklaşan mallar, vadesi geçen \
            alacaklar, kritik stok ve bekleyen işlerdir. İki grafik son 12 ayın cirosunu ve açık \
            alacakların vadesini gösterir. Sık işlerin düğmeleri başlığın yanındadır.",
    steps: &[
        "Güne bu sayfadan başlayın.",
        "Yönetici iseniz, önce \"Kuruluş adımları\" kartındaki adımları sırayla yapın. Her adımın \
         sağındaki bağlantı o adımın sayfasını açar.",
        "Yeni fatura, tahsilat ya da teklif için başlığın yanındaki düğmeye basın.",
        "Üstte sarı ya da kırmızı bir uyarı varsa, önce uyarıya bakın. Örneğin kur ya da gece \
         yedeği alınamamış olabilir.",
        "Ayrıntı görmek için üstteki ciro ya da kur kutusuna basın. Ciro kutusu ciro raporunu, \
         kur kutusu \"Kurlar\" sayfasını açar.",
        "Bir işin tam listesini açmak için kartın sağ üstündeki bağlantıya basın. Bağlantılar \
         örneğin \"Hatırlatmalar\", \"Stok\" ve \"Vade listesi\"dir.",
        "Stoğu bekleyen satışları ve taslak faturaları açmak için \"Bekleyen işler\" kartındaki \
         sayılara basın.",
        "Bir satırın belgesini ya da carisini açmak için satırdaki ada basın.",
        "Bir grafiğin sayılarını görmek için grafiğin altındaki \"Sayıları göster\" ya da \
         \"Tutarları göster\" satırına basın. Tablo açılır.",
        "Bir ayın ciro raporunu açmak için tablodaki ay adına basın.",
    ],
    terms: &[
        (
            "Kuruluş adımları",
            "Dirhem'i kullanmaya başlamadan önce yapılacak işlerdir: firma bilgileri, kasa ve banka \
             hesapları, açılış, kullanıcılar ve matbu numara. Biten adımın yanında ✓ vardır. Kartı \
             yalnız \"Firma ayarları\" izni olan kullanıcı görür.",
        ),
        (
            "Kartı gizle",
            "Kuruluş adımları kartını bu tarayıcıda kaldırır. Bütün adımlar bitince kart \
             kendiliğinden kalkar.",
        ),
        (
            "Bu ayın cirosu",
            "Ayın başından bugüne kesilen faturaların KDV hariç EUR toplamıdır. Toplam iptal \
             edilen faturaları saymaz.",
        ),
        (
            "Bu ayın brüt kârı",
            "Ciro eksi satılan malın maliyetidir. Bu kutuyu yalnız \"Maliyet ve kârı görme\" izni olan \
             kullanıcılar görür.",
        ),
        (
            "Son 12 ay",
            "Her ayın iki sütunu vardır: mavi sütun ciro, turuncu sütun brüt kârdır. Tutarlar EUR \
             ve KDV hariçtir. Son sütun bu aydır. Ay bitmediği için bu sütun soluktur. Brüt kâr \
             sütununu yalnız \"Maliyet ve kârı görme\" izni olan kullanıcılar görür.",
        ),
        (
            "Açık alacaklar",
            "Ödenmemiş alacakları vadeden bugüne geçen güne göre gösterir. Her para biriminin bir \
             çubuğu vardır. Çubuğun bölmeleri şunlardır: vadesi gelmemiş, 0–30, 31–60, 61–90 ve \
             90+ gün. Bölme koyulaştıkça alacak eskidir. Bölmedeki yüzde, o dilimin toplamdaki \
             payıdır. \"Müşterilere göre\" bağlantısı aynı tutarları müşteri bazında gösteren \
             \"Alacak yaşlandırma\" raporunu açar.",
        ),
        (
            "Bugünkü kur (TL)",
            "Kullanılan son KKTC Merkez Bankası kurudur. Kur kırmızıysa, kur eskidir ya da yoktur.",
        ),
        (
            "Son yedek",
            "Gece alınan yedeğin zamanıdır. \"eski\" ya da \"Yok\" yazıyorsa, geliştiriciye haber \
             verin.",
        ),
        (
            "Diskte yer azalıyor",
            "Bu kırmızı uyarı, diskteki boş yer %20'nin altına inince çıkar. Disk dolarsa, Dirhem \
             yedek alamaz ve belge eki saklayamaz. Uyarıyı görünce geliştiriciye haber verin.",
        ),
        (
            "SKT uyarıları",
            "Son kullanma tarihi yaklaşan ya da geçen partilerdir.",
        ),
        (
            "e-Fatura uyarıları",
            "Maliye'ye ulaşmayan e-Fatura'yı, azalan pulu ve kayıt bekleyen gelen e-Fatura'yı \
             gösterir. Faturayı açmak için kutudaki bağlantıya basın. e-Fatura kullanmıyorsanız \
             bu kutu çıkmaz.",
        ),
        (
            "Kritik stok",
            "Eldeki miktarı, ürün kartındaki kritik stok seviyesinin altına inen ürünlerdir.",
        ),
    ],
    notes: &[
        "Vadesi geçen alacaklar yalnız \"Vadesi geçen alacaklar\" kartında görünür. \"Bugünkü \
         hatırlatmalar\" kartı aynı satırları ikinci kez göstermez.",
        "SKT uyarısının kaç gün kala başlayacağını \"Firma ayarları\" sayfasında belirlersiniz.",
        "Haftalık özet hazır olunca, üstte bir bant çıkar. Bandı yalnız firma ayarları izni olan \
         kullanıcılar görür.",
        "Bir kartta kırmızı \"Yüklenemedi\" yazıyorsa, Dirhem o kartın bilgisini alamamıştır. \
         Kart boş değildir. Sayfayı yenileyin. Sorun sürerse, geliştiriciye haber verin.",
    ],
    related: &[
        ("Hatırlatmalar", "/hatirlatmalar"),
        ("Raporlar", "/raporlar"),
        ("Haftalık özet", "/haftalik-ozet"),
    ],
};

static REMINDERS: Topic = Topic {
    title: "Hatırlatmalar",
    about: "Bu sayfa bugün ilgilenmeniz gereken işleri gösterir. Bunlar vadesi yaklaşan ya da \
            geçen alacaklar, portföydeki çekler, dönemi gelen tekrarlayan giderler ve kredi \
            taksitleridir. Dirhem müşteriye kendiliğinden mesaj göndermez. Müşteriye hatırlatmayı \
            siz yaparsınız.",
    steps: &[
        "Müşteriye ulaşmak için karttaki \"WhatsApp\", \"Ara\" ya da \"Mesajı kopyala\" düğmesine \
         basın.",
        "Müşteriye ulaştıktan sonra \"Hatırlatıldı\"ya basın. Satır listeden düşer. Hatırlatma \
         günü gelince, satır listeye geri gelir.",
        "Müşteri bir ödeme günü verdiyse, \"Ertele…\"ye basın.",
        "Açılan bölümde o günü seçin.",
        "İsterseniz bir not yazın. Örnek: \"cuma ödeyecekmiş\".",
        "Dönemi gelen bir giderde \"Fişi kes…\"e basın. Kartın altında bir bölüm açılır.",
        "Bölümde tutarı kontrol edin.",
        "\"Fişi kes\"e basın. Dirhem masraf fişini keser.",
        "Yanlışlıkla ertelediğiniz bir satırı geri getirmek için \"Bugüne al\"a basın. Düğme \
         alttaki \"Ertelenen ve hatırlatılanlar\" listesindedir.",
    ],
    terms: &[
        ("WhatsApp", "Müşteriyle sohbeti hazır bir mesajla açar."),
        ("Ara", "Müşterinin telefonunu arar."),
        (
            "Mesajı kopyala",
            "Mesajın metnini kopyalar. Metni başka bir yere yapıştırabilirsiniz.",
        ),
        (
            "Hatırlatıldı",
            "Müşteriye ulaştığınızı kaydeder. Vade gelmediyse, satır vade günü yeniden görünür. \
             Vade geçtiyse, satır ayarlardaki aralıkla yeniden görünür.",
        ),
        ("Ertele…", "Satırı seçtiğiniz güne kadar listeden kaldırır."),
        (
            "Ekstre PDF / Paylaş",
            "\"Ekstre PDF\" müşterinin ekstresini PDF'te açar. \"Paylaş\" ekstreyi telefonun \
             paylaşım menüsüne verir.",
        ),
        (
            "Bu dönemi atla",
            "Tekrarlayan giderin bu dönemini atlar: bu dönem için fiş kesilmez. Dirhem bu dönemi \
             bir daha hatırlatmaz. Düğme \"Ertele…\" bölümündedir. Atlama geri alınamaz, bu \
             yüzden düğme önce onay ister.",
        ),
        (
            "Son",
            "Bu satır için en son yapılan işi gösterir: kim, ne zaman, hangi notla.",
        ),
    ],
    notes: &[
        "Dikkat: \"Bu dönemi atla\"ya basmadan önce dönemi kontrol edin. Atlanan dönem geri \
         alınamaz.",
        "Arama ve mesaj düğmeleri kayıt tutmaz. Müşteriye ulaştıktan sonra \"Hatırlatıldı\"ya \
         basın.",
        "Fatura tahsil edilince, çek portföyden çıkınca ya da fiş kesilince, satır listeden \
         kendiliğinden kalkar.",
        "Hatırlatmanın kaç gün kala başlayacağını ve kaç günde bir yineleneceğini \"Firma \
         ayarları\" sayfasının \"Vade hatırlatmaları\" bölümünde belirlersiniz.",
        "\"WhatsApp\" düğmesi yalnız cari kartında geçerli bir telefon numarası varsa görünür.",
        "Kredi taksitlerini yalnız \"Maliyet ve kârı görme\" izni olan kullanıcılar görür.",
        "Ana sayfadaki \"Bugünkü hatırlatmalar\" kartı vadesi geçen alacakları göstermez. Bu \
         alacaklar ana sayfada \"Vadesi geçen alacaklar\" kartındadır.",
    ],
    related: &[
        ("Vade ve bakiyeler", "/vade"),
        ("Çekler", "/cekler"),
        ("Giderler", "/giderler"),
        ("Firma ayarları", "/ayarlar"),
    ],
};

// ---------------------------------------------------------------------------------------------
// Satış
// ---------------------------------------------------------------------------------------------

static SALES: Topic = Topic {
    title: "Satış faturaları",
    about: "Bu sayfa taslak, kesilen ve iptal edilen satış faturalarını gösterir. Yeni fatura da \
            bu sayfada başlar.",
    steps: &[
        "Yeni bir fatura için \"Yeni fatura\" düğmesine basın.",
        "Bir faturayı açmak için faturanın numarasına basın. Fatura sayfası açılır.",
        "Bir faturayı bulmak için kutuya fatura numarasını, matbu nosunu ya da müşterinin adını \
         yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin.",
        "Bir tarih aralığı için \"Başlangıç\" ve \"Bitiş\" tarihlerini yazın.",
    ],
    terms: &[
        (
            "taslak",
            "Henüz kesilmeyen fatura. Taslağın numarası yoktur. Taslak stoğu ve hesapları \
             etkilemez. Taslağı değiştirebilirsiniz.",
        ),
        (
            "kesildi",
            "Kesilen fatura. Fatura numara aldı ve mal stoktan düştü. Faturayı matbu forma \
             basabilirsiniz.",
        ),
        (
            "iptal",
            "İptal edilen fatura. Dirhem faturanın kaydını saklar. Faturanın malı stoğa geri \
             döndü.",
        ),
        (
            "ödendi / kalan / ödenmedi",
            "Kesilen faturanın ödeme durumu. \"ödendi\": tahsilatlar faturayı kapattı. \"kalan\": \
             faturanın bir kısmı ödendi, rozet ödenmeyen tutarı yazar. \"ödenmedi\": faturaya \
             henüz tahsilat eşlenmedi.",
        ),
        ("Matbu", "Faturanın basıldığı matbu formun numarası."),
        (
            "eski program",
            "Eski programdan aktarılan fatura. Kartına basınca faturanın \"Eski faturalar\" \
             sayfası açılır. Bu faturayı değiştiremezsiniz.",
        ),
    ],
    notes: &[
        "Taslaklar listenin başındadır. Taslağın kartında numara yerine \"Taslak fatura\" yazar.",
        "Ödeme durumu yalnız faturaya eşlenen tahsilatları sayar. Faturaya eşlenmeyen tahsilat \
         carinin bakiyesinde görünür.",
        "Liste en çok 500 faturayı gösterir. Daha eski bir faturayı bulmak için kutuya numarasını \
         yazın ya da tarih aralığını daraltın.",
        "Eski programdan aktarılan faturalar listenin sonundadır. Kartlarında \"eski program\" \
         yazar. Dirhem bu faturaları ciroya ve kâr/zarar raporuna katar.",
    ],
    related: &[
        ("Teklifler", "/teklifler"),
        ("Teslimat", "/teslimat"),
        ("Tahsilatlar", "/tahsilat"),
        ("Eski faturalar", "/eski-faturalar"),
    ],
};

/// Müşteri kutusundaki "Yeni müşteri aç" (`party_search`): satış faturası, teklif, tahsilat.
const NEW_CUSTOMER: &str = "Müşteri listede yoksa, \"Yeni müşteri aç\"a basın. Cari formu yeni \
    sekmede açılır ve yazdığınız unvan formda hazır gelir. Cariyi kaydedin. Sonra müşteriyi bu \
    sayfada yeniden arayın.";

/// Tedarikçi kutusundaki "Yeni tedarikçi aç": alış, masraf fişi, ödeme.
const NEW_SUPPLIER: &str = "Tedarikçi listede yoksa, \"Yeni tedarikçi aç\"a basın. Cari formu yeni \
    sekmede açılır ve yazdığınız unvan formda hazır gelir. Cariyi kaydedin. Sonra tedarikçiyi bu \
    sayfada yeniden arayın.";

static SALES_INVOICE: Topic = Topic {
    title: "Satış faturası",
    about: "Faturayı önce taslak olarak hazırlarsınız, sonra kesersiniz. Kesilen fatura numara alır \
            ve mal stoktan düşer. Kesilen faturayı matbu forma basarsınız.",
    steps: &[
        "Müşteri kutusuna müşterinin unvanını ya da vergi numarasını yazın.",
        "Listeden müşteriyi seçin. Para birimi, vade ve iskonto müşterinin kartından gelir.",
        "\"Ürün ekle\" kutusuna ürünün adını ya da kodunu yazın. Sonuçta satış fiyatı ve \
         stoktaki adet yazar.",
        "Listede ürüne basın. Ürün faturada yeni bir kalem olur.",
        "Birden çok ürünü birlikte eklemek istiyorsanız, ürünlerin kutularını işaretleyin. Sonra \
         \"Seçilenleri ekle\" düğmesine basın.",
        "Ürün bulunamazsa, \"Yeni ürün aç\" bağlantısına basın. Ürün formu yeni sekmede açılır \
         ve fatura olduğu gibi kalır.",
        "Ürünü kaydedin. Sonra faturada ürünü yeniden arayın.",
        "Her kalemde miktarı ve birim fiyatı kontrol edin. Dirhem fiyatı bu sırayla önerir: \
         anlaşmalı fiyat, bu müşteriye son kesilen fiyat, liste fiyatı.",
        "İstediğiniz zaman \"Taslağı kaydet\" düğmesine basın. Taslak stoğu ve hesapları \
         etkilemez.",
        "Fatura hazır olunca, \"Faturayı kes…\" düğmesine basın. Düğmelerin üstünde bir bölüm \
         açılır.",
        "Bölümde yazıcıdaki boş formun numarasını kontrol edin.",
        "Numara doğruysa, \"Yazıcıdaki boş formun numarası bu\" kutusunu işaretleyin.",
        "Faturada KDV'siz kalem varsa, \"KDV'siz satışı onaylıyorum\" kutusunu işaretleyin.",
        "\"Faturayı kes\" düğmesine basın. Fatura numara alır ve mal stoktan düşer.",
        "e-Fatura kesecekseniz, bölümde önce \"e-Fatura\"yı seçin. Sonra \"e-Fatura kes\" \
         düğmesine basın. Matbu no gerekmez.",
        "Faturayı matbu forma basmak için \"İşlemler\" menüsünden \"Yazdır (PDF)\"yi seçin.",
        "Müşteri ödeyince, kesilen faturada \"İşlemler\" menüsünden \"Tahsilat gir\"i seçin. Tahsilat sayfası \
         müşteri ve fatura seçili olarak açılır.",
    ],
    terms: &[
        (
            "Parti",
            "Malın hangi partiden verileceğini seçen bölüm. Bölüm satırın altında açılır ve her \
             partinin SKT'sini gösterir. Parti seçmezseniz, Dirhem malı SKT'si en yakın \
             partiden düşer. Başka bir parti istiyorsanız, partiyi bu bölümde seçin.",
        ),
        (
            "stok 120 adet",
            "Kalemin miktar kutusunun altında yazar: bugün satılabilen adet. SKT'si geçen parti \
             sayılmaz. Miktar stoktan fazlaysa, yazı turuncu olur. Eksik kısım için faturayı \
             keserken bir neden seçersiniz.",
        ),
        (
            "Fiyat geçmişi",
            "Bu müşteriye bu ürün için önceden kesilen fiyatlar. Eski programdan aktarılan \
             faturalar da listededir. Bu satırlarda \"eski fatura\" yazar. \"Kullan\" düğmesi \
             fiyatı satıra yazar.",
        ),
        (
            "Anlaşmalı yap",
            "Satırdaki fiyatı bu müşterinin anlaşmalı fiyatı yapar ve hemen kaydeder. Anlaşmalı \
             fiyat sonraki faturalara kendiliğinden gelir. Müşterinin o üründe anlaşmalı fiyatı \
             varsa, Dirhem değiştirmeden önce satırın içinde sorar.",
        ),
        (
            "Matbu no",
            "Yazıcıdaki boş formun üstünde basılı numara. Dirhem sıradaki numarayı önerir. \
             Formdaki numara farklıysa, formdaki numarayı yazın.",
        ),
        (
            "e-Fatura",
            "Maliye'nin sistemine kesilen fatura. Seçenek, yönetici e-Fatura kesmeyi açınca \
             çıkar. Dirhem faturayı gönderir ve Maliye'nin onayını bekler. Kesilen faturada \
             \"Doğrulama sayfası\" bağlantısı vardır.",
        ),
        (
            "Maliye onayı bekliyor",
            "Maliye'den cevap gelmedi. Fatura Dirhem'de kesildi. Dirhem her dakika yeniden \
             sorar. Onay gelince PDF açılır.",
        ),
        (
            "Maliye reddetti",
            "Maliye faturayı kabul etmedi. Nedeni faturanın üstünde yazar. Faturayı iptal edin, \
             sonra düzelterek yeniden kesin.",
        ),
        (
            "KDV'siz satış",
            "Faturada KDV'si %0 olan kalem varsa, \"Faturayı kes\" bölümünde görünür. Dirhem \
             KDV'siz kalemleri yazar ve onay ister. Kutuyu işaretlemeden fatura kesilmez. KDV \
             yanlışsa, \"Vazgeç\"e basın. Sonra kalemin KDV'sini düzeltin.",
        ),
        (
            "TL karşılığı",
            "Fatura tarihindeki kurla TL tutarı. Fatura kesilince kur sabit kalır.",
        ),
        (
            "Teslimat",
            "Kesilen faturada malın hazırlanmasını ve teslimini izleyen kutu. Kutuda \"Hazırlık \
             listesi\" ve \"Teslim edildi\" vardır.",
        ),
        (
            "ödendi / kalan / ödenmedi",
            "Kesilen faturanın ödeme durumu. Başlıkta rozet olarak yazar. Toplamların altında \
             \"Tahsil edilen\" ve \"Kalan\" tutarlar da yazar.",
        ),
        (
            "Tahsilat gir",
            "Ödenmeyen kısmı olan kesilen faturada görünür. Tahsilat sayfasını müşteri ve fatura \
             seçili olarak açar.",
        ),
        (
            "İptal et",
            "Kesilen faturayı iptal eder. İptal için nedeni yazmanız gerekir. Mal aynı partilere \
             döner. İptali geri alamazsınız.",
        ),
        (
            "Düzelterek yeniden kes",
            "İptal edilen faturanın kopyasını yeni bir taslak olarak açar. Taslağı düzeltin. Sonra \
             faturayı kesin.",
        ),
    ],
    notes: &[
        "Dikkat: Faturayı kesmeden önce kalemleri ve matbu noyu kontrol edin. Kesilen faturayı \
         değiştiremez ve silemezsiniz.",
        "Kesilen fatura yanlışsa, faturayı iptal edin. Sonra \"Düzelterek yeniden kes\" düğmesine \
         basın. Yeni taslakta yanlışı düzeltin. Sonra yeni faturayı kesin. Yeni fatura yeni bir \
         numara ve yeni bir matbu no alır.",
        "Matbu forma sığan kalem sayısı sınırlıdır. Sağ üstte \"2 / 15 kalem\" gibi bir sayaç \
         yazar. Kalem sayısı sınırı aşarsa, Dirhem faturayı kaydetmez. Fazla kalemleri ikinci bir \
         faturayla kesin.",
        "Stok yetmezse, kesme bölümü eksik miktarı gösterir. İzniniz varsa, her eksik satırda bir \
         neden seçin. Sonra onaylayın. Eldeki miktar stoktan düşer, kalanı \"Stoğu bekleyen \
         satışlar\"a geçer. İzniniz yoksa, miktarı azaltın ya da faturayı yöneticiye kestirin.",
        "\"Faturayı kes\" düğmesi kapalıysa, düğmenin altında nedeni yazar.",
        "Fatura tarihinde ve daha önce hiç kur yoksa, Dirhem faturayı kesmez. Bu durumda kuru \
         \"Kurlar\" sayfasına yazın.",
        "Dirhem tahsilat eşlenmiş faturayı iptal etmez. Önce tahsilattaki eşleştirmeyi geri alın.",
        "İptal için rolünüzde \"Fatura iptali\" izni gerekir.",
        "e-Fatura en geç sonraki ayın 20'sinde iptal edilebilir. Son iptal günü faturada yazar. \
         Dirhem faturayı Maliye'de de iptal eder.",
        "e-Fatura en çok 14 gün önceki tarihle kesilebilir. Her e-Fatura için pul harcanır.",
        "Matbu forma sığmayan fatura e-Fatura olarak kesilebilir.",
        "Kaydetmeden başka bir sayfaya geçerseniz, Dirhem önce sorar. Değişiklikleri korumak için \
         önce \"Taslağı kaydet\" düğmesine basın.",
        "Klavye: Enter tuşu bir sonraki kutuya geçer. Ürün aramada ↑ ve ↓ tuşları sonuçlar \
         arasında gezer. Enter seçili sonucu ekler. Shift+Enter seçili sonucu işaretler.",
        NEW_CUSTOMER,
        "Cari sayfasından açılan yeni faturada müşteri seçili gelir.",
    ],
    related: &[
        ("Satış faturaları", "/satis"),
        ("Teslimat", "/teslimat"),
        ("Stoğu bekleyen satışlar", "/bekleyen"),
        ("Matbu formlar", "/matbu"),
        ("Kurlar", "/kurlar"),
    ],
};

static QUOTES: Topic = Topic {
    title: "Teklifler",
    about: "Müşterilere verilen teklifler ve proformalar. Teklif stoğu ve hesapları etkilemez. \
            Müşteri teklifi kabul ederse, teklifi faturaya dönüştürürsünüz.",
    steps: &[
        "Yeni bir teklif için \"Yeni teklif\" düğmesine basın. Teklif sayfası açılır.",
        "Açılan sayfada teklifin türünü seçin. Tür teklif ya da proformadır.",
        "Bir teklifi açmak için teklifin kartına basın.",
        "Bir teklifi bulmak için kutuya numarasını ya da müşterinin adını yazın.",
        "Listeyi daraltmak için \"Durum\" ve \"Tür\" kutularından seçin.",
        "Arama ya da süzgeç hiçbir teklif göstermiyorsa, \"Süzgeci temizle\" düğmesine basın.",
    ],
    terms: &[
        (
            "taslak",
            "Hazırlanan teklif. Taslağın numarası yoktur. Taslağı değiştirebilirsiniz.",
        ),
        (
            "gönderildi",
            "Müşteriye verilen teklif. Teklif numara aldı. Artık teklifi değiştiremezsiniz.",
        ),
        (
            "kabul edildi / reddedildi",
            "Müşterinin kararı. Teklif faturalanana kadar bu kararı değiştirebilirsiniz.",
        ),
        ("faturalandı", "Bu tekliften bir taslak fatura açtınız."),
        (
            "süresi geçti",
            "Gönderilen teklifin geçerlilik tarihi geçti.",
        ),
    ],
    notes: &[
        "Kartta numara, durum, müşteri, tarih, geçerlilik tarihi, tür ve tutar yazar. Taslağın \
         kartında numara yerine \"Taslak teklif\" ya da \"Taslak proforma\" yazar.",
        "Liste en çok 500 teklifi gösterir. Daha eski bir teklifi bulmak için kutuya numarasını ya \
         da müşterinin adını yazın.",
    ],
    related: &[("Satış faturaları", "/satis")],
};

static QUOTE: Topic = Topic {
    title: "Teklif ve proforma",
    about: "Teklifi önce taslak olarak hazırlarsınız. Sonra müşteriye PDF olarak verir ve \
            müşterinin kararını işaretlersiniz. Müşteri kabul ederse, teklifi faturaya \
            dönüştürürsünüz.",
    steps: &[
        "Müşteriyi seçin.",
        "\"Teklif\" ya da \"Proforma\" türünü seçin.",
        "Geçerlilik tarihini yazın.",
        "Ürünleri faturadaki gibi ekleyin. Dirhem fiyatı faturadaki sırayla önerir.",
        "\"Taslağı kaydet\" düğmesine basın.",
        "Teklifin görünüşüne bakmak için \"PDF ön izleme\" düğmesine basın.",
        "Teklif hazır olunca, \"Gönderildi olarak işaretle…\" düğmesine basın. Dirhem taslağı \
         kaydeder ve düğmelerin üstünde bir onay bölümü açar.",
        "Onay bölümünde \"Gönderildi olarak işaretle\" düğmesine basın. Teklif numara alır ve \
         artık değişmez. Bundan sonra PDF numaralı çıkar.",
        "Numaralı PDF'i açmak için \"PDF\" ya da \"Paylaş\" düğmesine basın. Sonra PDF'i \
         müşteriye gönderin. Dirhem teklifi kendisi göndermez.",
        "Müşteri kabul ederse, \"Kabul edildi\" düğmesine basın.",
        "Müşteri reddederse, \"Reddedildi\" düğmesine basın. Düğmelerin altında bir bölüm açılır.",
        "İsterseniz, bölüme ret nedenini yazın. Sonra \"Reddedildi olarak işaretle\" düğmesine \
         basın.",
        "Teklifi faturaya dönüştürmek için \"Faturaya dönüştür\" düğmesine basın. Düğmelerin \
         altında bir bölüm açılır.",
        "Bölümde fatura tarihini seçin. Sonra \"Taslak faturayı aç\" düğmesine basın.",
        "Açılan taslak satış faturasını kontrol edin. Taslakta teklifin kalemleri vardır. Fatura \
         doğruysa, faturayı kesin.",
    ],
    terms: &[
        (
            "Taslağı sil",
            "Taslağı siler. Dirhem önce onay ister. Silinen taslağı geri getiremezsiniz. Dirhem \
             gönderilen teklifi silmez.",
        ),
        (
            "PDF / Paylaş",
            "\"PDF\" teklifin PDF dosyasını açar. \"Paylaş\" PDF dosyasını telefonun paylaşım \
             menüsüne verir.",
        ),
        (
            "Düzenle",
            "Gönderilen teklifin yeni sürümünü taslak olarak açar. Kalemi çıkarın, fiyatı ya da \
             iskontoyu değiştirin. Yeni sürümü gönderince eski teklif kapanır ve \"reddedildi\" \
             olur.",
        ),
        (
            "Kopyala",
            "Aynı kalemlerle yeni bir taslak açar. Eski teklif değişmez. Başka bir müşteriye \
             benzer teklif için kullanın.",
        ),
        (
            "Proforma",
            "Proformanın tekliften farkı: PDF dosyasında banka hesaplarınız ve IBAN numaraları da \
             yazar.",
        ),
    ],
    notes: &[
        "Dikkat: Teklifi gönderildi olarak işaretlemeden önce kontrol edin. Gönderilen teklif \
         numarasıyla değişmez. Değişiklik için \"Düzenle\" düğmesine basın. Dirhem yeni bir \
         sürüm açar.",
        "Teklif stoğu değiştirmez ve muhasebe kaydı yazmaz. Mal, fatura kesilince stoktan düşer.",
        "Kalemde miktar kutusunun altında stoktaki adet yazar. Miktar stoktan fazlaysa, yazı \
         turuncu olur.",
        NEW_CUSTOMER,
        "Cari sayfasından açılan yeni teklifte müşteri seçili gelir.",
        "Reddedilen bir teklifi faturaya dönüştürmek için önce \"Kabul edildi\" düğmesine basın.",
        "Tekliften açılan faturayı silerseniz ya da iptal ederseniz, teklifi yeniden faturaya \
         dönüştürebilirsiniz.",
        "Kalemler bir faturaya sığmazsa, fazla kalemleri ikinci bir faturaya alın.",
        "Taslağı kaydetmeden başka bir sayfaya geçerseniz, Dirhem önce sorar. Değişiklikleri \
         korumak için önce \"Taslağı kaydet\" düğmesine basın.",
    ],
    related: &[("Teklifler", "/teklifler"), ("Satış faturaları", "/satis")],
};

static COLLECTIONS: Topic = Topic {
    title: "Tahsilatlar",
    about: "Bu sayfa müşterilerden alınan paraları gösterir: havale, nakit ve çek.",
    steps: &[
        "Yeni bir tahsilat için \"Yeni tahsilat\" düğmesine basın.",
        "Bir kaydı açmak için kaydın kartına basın. Taslağı düzenleyebilirsiniz. Kesinleşen kayda \
         yalnız bakabilirsiniz.",
        "Bir kaydı bulmak için kutuya numarasını ya da carinin adını yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin. Durumlar \"Taslaklar\", \
         \"Kesinleşenler\" ve \"İptaller\"dir.",
        "Arama ya da süzgeç bütün kayıtları gizlerse, \"Süzgeci temizle\" düğmesine basın.",
    ],
    terms: &[
        (
            "eşlenmemiş",
            "Tahsilatın henüz bir faturaya bağlanmayan kısmı. Bu kısım müşterinin hesabında avans \
             olarak durur. Kartta tutarın altında yazar.",
        ),
        (
            "taslak / kesinleşti / iptal",
            "Kaydın durumu. Taslak hesapları etkilemez.",
        ),
    ],
    notes: &[
        "Tahsilat kesinleşince numara alır. Taslağın kartında numara yerine \"Taslak\" yazar.",
        "Müşteriden çek alınca, yöntemi \"Çek\" olan bir tahsilat kaydedin. Çeki \"Çekler\" \
         sayfasında izleyin.",
    ],
    related: &[
        ("Çekler", "/cekler"),
        ("Vade ve bakiyeler", "/vade"),
        ("Satış faturaları", "/satis"),
        ("Kasa ve banka", "/kasa-banka"),
    ],
};

static DISBURSEMENTS: Topic = Topic {
    title: "Ödemeler",
    about: "Bu sayfa tedarikçilere yapılan ödemeleri gösterir.",
    steps: &[
        "Yeni bir ödeme için \"Yeni ödeme\" düğmesine basın.",
        "Bir kaydı açmak için kaydın kartına basın. Taslağı düzenleyebilirsiniz. Kesinleşen kayda \
         yalnız bakabilirsiniz.",
        "Bir kaydı bulmak için kutuya numarasını ya da carinin adını yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin. Durumlar \"Taslaklar\", \
         \"Kesinleşenler\" ve \"İptaller\"dir.",
        "Arama ya da süzgeç bütün kayıtları gizlerse, \"Süzgeci temizle\" düğmesine basın.",
    ],
    terms: &[
        (
            "eşlenmemiş",
            "Ödemenin henüz bir alış faturasına bağlanmayan kısmı. Bu kısım tedarikçide avans \
             olarak durur. Kartta tutarın altında yazar.",
        ),
        (
            "taslak / kesinleşti / iptal",
            "Kaydın durumu. Taslak hesapları etkilemez.",
        ),
    ],
    notes: &[
        "Müşteri çekini bir tedarikçiye vermek için \"Çekler\" sayfasında \"Ciro\" düğmesine \
         basın. Ciro bu listede ödeme olarak görünür.",
        "İthalat ön ödemesi için ithalat dosyasında \"Ön ödeme yap\" düğmesine basın.",
        "Maaş ödemeleri bu sayfada değil, \"Personel\" sayfasındadır.",
    ],
    related: &[
        ("Alış faturaları", "/alis"),
        ("İthalat dosyaları", "/ithalat"),
        ("Çekler", "/cekler"),
        ("Kasa ve banka", "/kasa-banka"),
    ],
};

static PAYMENT: Topic = Topic {
    title: "Tahsilat ve ödeme",
    about: "Bu sayfa müşteriden alınan ya da tedarikçiye verilen parayı kaydeder. Paranın hangi \
            faturaları kapattığını da bu sayfada işaretlersiniz.",
    steps: &[
        "Cariyi seçin.",
        "Tarihi yazın.",
        "Yöntemi seçin. Yöntemler havale ve nakittir. Tahsilatta çek de vardır.",
        "Para birimini seçin.",
        "Tutarı yazın.",
        "Paranın girdiği ya da çıktığı hesabı seçin. Listede yalnız o para birimindeki hesaplar \
         vardır: nakitte kasa, havalede banka.",
        "Yöntemi ya da para birimini değiştirirseniz, hesabı yeniden seçin.",
        "Ödemede hesabın bakiyesi yetmiyorsa, \"Çıkan hesap\" kutusunun altındaki \"Para \
         girişi\" bağlantısına basın. \"Kasa ve banka\" sayfası o hesaba para girişinin \
         yollarıyla açılır.",
        "Yöntem çekse, hesap yerine çek numarasını, bankayı ve vadeyi yazın.",
        "\"Kapatılacak belgeler\" bölümünde her faturanın \"Kapatılan\" kutusuna tutar yazın. Bu \
         tutar o faturaya sayılır.",
        "Faturaları kendiniz seçmek için satırdaki \"Kapat\" kutusunu işaretleyin. Dirhem \
         tutardan kalanı o faturaya yazar. İşaretlediğiniz sıra dağıtım sırasıdır.",
        "Tutarları tek tek yazmak istemiyorsanız, \"Vade sırasıyla dağıt\" düğmesine basın. \
         Dirhem tutarı faturalara vade sırasıyla dağıtır. En eski vadeli fatura ilk sıradadır. \
         Başka para birimindeki faturaya Dirhem tutarı çevirme kuruyla dağıtır.",
        "Fatura başka para birimindeyse, \"Çevirme kuru\" kutusunu kontrol edin. Banka başka \
         bir kur uyguladıysa, o kuru yazın.",
        "\"Kesinleştir…\" düğmesine basın. Düğmelerin üstünde bir özet açılır.",
        "Özette cariyi, tutarı, hesabı ve kapanan faturaları kontrol edin.",
        "Özetteki \"Kesinleştir\" düğmesine basın. Kayıt numara alır, faturaların açık tutarı \
         düşer ve hesabın bakiyesi değişir.",
        "Kesinleşen kayıtta kalan kısmı sonradan bağlamak için \"Eşlenmemiş kısmı belgelere \
         eşle\" bölümünde belgenin satırındaki kutuyu işaretleyin. Dirhem eşlenmemiş kısımdan \
         kalanı o belgeye yazar.",
        "\"Eşle\" düğmesine basın.",
    ],
    terms: &[
        (
            "Eşlenmeyen (avans)",
            "Faturalara dağıtılmayan kısım. Bu kısım carinin hesabında avans olarak kalır. Avansı \
             sonradan bir faturaya eşleyebilirsiniz.",
        ),
        (
            "Kapatılan",
            "Faturaya sayılan tutar, faturanın para biriminde. Fatura başka para birimindeyse, \
             kutunun altında ödemedeki karşılığı yazar.",
        ),
        (
            "Kapat",
            "Satırdaki onay kutusu. Kutuyu işaretlerseniz, Dirhem tutardan kalanı faturaya yazar. \
             Tutar boşsa, Dirhem faturanın açık tutarının tamamını yazar ve tutar işaretli \
             faturaların toplamı olur. Tutarın tamamı dağıtıldıysa, Dirhem kutuyu işaretlemez. \
             İşareti kaldırırsanız, Dirhem faturanın tutarını siler. \"Kapatılan\" kutusunda \
             tutarı olan fatura işaretli görünür.",
        ),
        (
            "Toplam açık",
            "Listedeki açık tutarların toplamıdır. Her para biriminin toplamı ayrı satırdadır. \
             Satırın sağında o para biriminde yazdığınız \"Kapatılan\" tutarların toplamı yazar.",
        ),
        (
            "Çevirme kuru",
            "Fatura başka bir para birimindeyse görünür. Örneğin \"1 EUR = 50 TRY\" yazar. Dirhem \
             kutuya ödeme gününün kurunu yazar. Tarihi değiştirirseniz, kur da değişir. Kendi \
             yazdığınız kuru Dirhem değiştirmez.",
        ),
        (
            "Kur farkı",
            "Faturanın kesildiği günkü kur ile ödeme günündeki kur arasındaki TL farkı. Artı değer \
             kâr, eksi değer zarardır.",
        ),
        (
            "Taslağı sil",
            "Taslağı siler. Dirhem önce onay ister. Taslak hesapları etkilemez. Bu yüzden taslağı \
             silmek başka bir kaydı değiştirmez.",
        ),
        (
            "Geri al",
            "Bir faturayla eşleştirmeyi kaldırır. Dirhem önce onay ister. Fatura yeniden açılır \
             ve tutar avansa döner. Dirhem geri almayı bugünün tarihiyle kaydeder.",
        ),
        (
            "İptal et",
            "Kaydın tamamını geri alır. Başlığın altında bir bölüm açılır. İptal nedenini bu \
             bölüme yazın. Kaydın kapattığı faturalar yeniden açılır. İptali geri alamazsınız.",
        ),
    ],
    notes: &[
        "Dikkat: \"Kesinleştir\" düğmesine basmadan önce tutarları ve hesabı kontrol edin. \
         Kesinleşen kaydı değiştiremezsiniz. Kayıt yanlışsa, kaydı iptal edin. Sonra doğrusunu \
         yeniden kaydedin.",
        "\"Taslağı kaydet\" hesapları ve açık tutarları değiştirmez. Bunları yalnız \
         \"Kesinleştir\" değiştirir.",
        "Kaydedilmeyen bir değişiklik varken başka bir sayfaya geçerseniz, Dirhem önce sorar.",
        "Bir alan eksik ya da yanlışsa, Dirhem bütün hataları bir seferde gösterir. Her hata \
         kendi alanının altında yazar. Alttaki kutu kaç yerde düzeltme gerektiğini söyler.",
        "Faturanın sayfasından geldiyseniz, cari ve faturanın açık tutarı hazır gelir.",
        NEW_CUSTOMER,
        NEW_SUPPLIER,
        "Çevirme kuru yokken Dirhem eşlenen tutarı hesaplayamaz. Bu durumda avans kaldığını \
         söylemez. Önce kuru yazın.",
        "Kapatılan tutar faturanın açık tutarını aşamaz. Kapatılan tutarların toplamı da ödeme \
         tutarını aşamaz. Tutar aşarsa, kutuların altında kırmızı bir uyarı çıkar.",
        "Çekle tahsilatta Dirhem kur farkını çek alınınca yazmaz. Kur farkını çek tahsil ya da \
         ciro edilince yazar.",
        "Çek tahsil, ciro ya da karşılıksız olunca portföyden çıkar. Çek portföyden çıktıysa, \
         tahsilatta \"İptal et\" ve \"Geri al\" düğmeleri görünmez.",
        "İthalat ön ödemesinde tedarikçi dosyadan gelir ve değişmez. Ön ödeme fatura kapatmaz. \
         Ön ödeme tedarikçide avans olarak durur. Mal gelince, Dirhem avansı faturaya \
         kendiliğinden sayar. Mal geldikten sonra ön ödemeyi iptal edemezsiniz.",
        "\"Geri al\" ve \"İptal et\" için rolünüzde \"Fatura iptali\" izni gerekir.",
    ],
    related: &[
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
        ("Çekler", "/cekler"),
        ("Vade ve bakiyeler", "/vade"),
    ],
};

static DELIVERIES: Topic = Topic {
    title: "Teslimat",
    about: "Kesilen faturalar mal teslim edilene kadar bu sayfada görünür. Malın hazırlanmasını ve \
            teslimini bu sayfada izlersiniz.",
    steps: &[
        "Teslim bekleyen faturaları görmek için \"Bekleyenler\" sekmesini seçin. En eski fatura \
         en üsttedir.",
        "Malı hazırlamak için \"Hazırlık listesi\" düğmesine basın. Liste hangi üründen, hangi \
         partiden kaç adet alınacağını gösterir.",
        "Listeyi telefonda okuyun ya da kâğıda basın.",
        "Mal teslim edilince, \"Teslim edildi\" düğmesine basın. Bir onay penceresi açılır.",
        "Penceredeki fatura numarasını ve müşteriyi kontrol edin.",
        "Bilgiler doğruysa, \"Teslim edildi olarak işaretle\" düğmesine basın. Dirhem zamanı ve \
         adınızı kaydeder. Fatura \"Teslim edilenler\" sekmesine geçer.",
        "Teslimde para aldıysanız, kartta \"Tahsilat gir\" düğmesine basın. Tahsilat sayfası \
         müşteri ve fatura seçili olarak açılır.",
        "Bir faturayı bulmak için kutuya fatura numarasını, matbu nosunu ya da müşterinin adını \
         yazın.",
        "Arama hiçbir fatura göstermiyorsa, \"Süzgeci temizle\" düğmesine basın.",
    ],
    terms: &[
        ("Hazırlanıyor", "Fatura kesildi. Mal henüz teslim edilmedi."),
        (
            "stoğu bekliyor",
            "Faturanın bir kısmı stok gelmeden kesildi. Mal gelince bu kısmı verirsiniz.",
        ),
    ],
    notes: &[
        "Dikkat: \"Teslim edildi\" düğmesine basmadan önce faturayı kontrol edin. Yanlış teslimi \
         yalnız \"Fatura iptali\" izni olan biri geri alabilir.",
        "\"Bekleyenler\" boşsa, teslim bekleyen fatura yoktur. Kesilen her fatura bu sekmeye \
         kendiliğinden gelir.",
        "\"Teslim edildi\" yalnız izleme içindir. Stoğu ve hesapları değiştirmez. Mal, fatura \
         kesilince stoktan düşer.",
        "Faturada stoğu bekleyen adet varsa, onay penceresi bu adedi yazar. İşaret bütün faturayı \
         teslim edildi yapar.",
        "Fatura bütünüyle ödendiyse, kartta \"Tahsilat gir\" düğmesi görünmez.",
        "Teslimi yanlışlıkla işaretlediyseniz, faturanın sayfasında \"Teslimi geri al\" düğmesine \
         basın. Bu düğme için \"Fatura iptali\" izni gerekir.",
    ],
    related: &[
        ("Satış faturaları", "/satis"),
        ("Stoğu bekleyen satışlar", "/bekleyen"),
        ("Tahsilatlar", "/tahsilat"),
    ],
};

static PICKING: Topic = Topic {
    title: "Hazırlık listesi",
    about: "Bir faturanın mallarını depodan toplamak için liste. Liste hangi üründen, hangi \
            partiden kaç adet alınacağını gösterir.",
    steps: &[
        "Her satırdaki malı depodan alın.",
        "Malı satırda yazan partiden alın. Satırda partinin SKT'si ve varsa lot no yazar, \
         örneğin \"lot 123\".",
        "Aldığınız satırın kutusunu işaretleyin. İşaret yalnız toplarken yardım eder.",
        "Kâğıtla çalışacaksanız, \"İşlemler\" menüsünden \"Yazdır\"ı seçin. Kâğıdın altında hazırlayan, \
         teslim eden ve teslim alan için imza yeri vardır.",
        "Mal teslim edilince, \"İşlemler\" menüsünden \"Teslim edildi\"yi seçin. Bir onay penceresi \
         açılır.",
        "Penceredeki \"Teslim edildi olarak işaretle\" düğmesine basın.",
    ],
    terms: &[
        (
            "Stoğu bekliyor",
            "Bu miktar henüz depoda yoktur. Mal gelince bu miktarı verirsiniz.",
        ),
        ("Hizmet", "Hizmet kalemleri depodan alınmaz."),
    ],
    notes: &[
        "İşaretler yalnız o an ekranda durur. Dirhem işaretleri kaydetmez. Sayfayı yenilerseniz, \
         işaretler silinir. Sayfadaki bir satır da bunu hatırlatır. Bu satır kâğıda basılmaz.",
        "Üstte faturanın numarası ve matbu nosu yazar. \"← Fatura\" bağlantısı faturanın sayfasına \
         döner.",
        "Faturada stoğu bekleyen adet varsa, onay penceresi bu adedi yazar. İşaret bütün faturayı \
         teslim edildi yapar.",
    ],
    related: &[("Teslimat", "/teslimat")],
};

static CHEQUES: Topic = Topic {
    title: "Çekler",
    about: "Müşterilerden alınan çekler. Sayfa portföydeki çekleri, vadelerini ve sonuçlarını \
            gösterir: tahsil, ciro ve karşılıksız.",
    steps: &[
        "Müşteriden çek alınca, \"Tahsilatlar\" sayfasında yöntemi \"Çek\" olan bir tahsilat \
         kaydedin. Çek bu sayfaya kendiliğinden gelir.",
        "Çek paraya çevrilince, çekin kartında \"Tahsil\" düğmesine basın. Kartın altında bir \
         bölüm açılır.",
        "Bölümde tahsil tarihini seçin.",
        "\"Paranın girdiği hesap\" kutusundan hesabı seçin.",
        "\"Tahsil et\" düğmesine basın.",
        "Çeki bir tedarikçiye verdiyseniz, \"Ciro\" düğmesine basın. Kartın altında bir bölüm \
         açılır.",
        "Bölümde tedarikçiyi seçin.",
        "Çekin kapattığı alış faturalarının kutusuna tutarı yazın.",
        "\"Ciro et\" düğmesine basın.",
        "Çek karşılıksız çıktıysa ya da müşteriye geri verildiyse, \"Karşılıksız / iade\" \
         düğmesine basın.",
        "Bölüme nedeni yazın.",
        "Çeki müşteriye geri verdiyseniz, \"Müşteriye iade edildi\" kutusunu işaretleyin. \
         Düğmenin adı \"İade edildi olarak işaretle\" olur.",
        "\"Karşılıksız olarak işaretle\" ya da \"İade edildi olarak işaretle\" düğmesine basın.",
        "Portföy dışındaki çekleri görmek için \"Durum\" kutusundan bir durum seçin.",
        "Çekin alındığı tahsilatı açmak için çekin kartına basın.",
        "Müşterinin sayfasını açmak için müşterinin adına basın.",
    ],
    terms: &[
        (
            "portföyde",
            "Elinizdeki çek. Çek henüz tahsil ya da ciro edilmedi.",
        ),
        ("tahsil edildi", "Çek paraya çevrildi."),
        (
            "ciro edildi",
            "Çek bir tedarikçiye verildi. Ciro \"Ödemeler\" sayfasında ödeme olarak görünür.",
        ),
        (
            "karşılıksız / iade",
            "Çek ödenmedi ya da müşteriye geri verildi. Müşterinin borcu yeniden açıldı.",
        ),
        (
            "Paranın girdiği hesap",
            "Çekin parasının yattığı banka hesabı ya da kasa. Listede yalnız çekin para \
             birimindeki hesaplar vardır.",
        ),
    ],
    notes: &[
        "Dikkat: Tahsili ya da karşılıksız işaretini onaylamadan önce bölümdeki tarihi ve hesabı \
         kontrol edin. Tahsili ve karşılıksız işaretini geri alamazsınız. \"Vazgeç\" düğmesi \
         hiçbir şeyi değiştirmez.",
        "Çek alınınca, müşterinin borcu kapanır. Çek karşılıksız çıkarsa ya da iade edilirse, \
         çekin kapattığı faturalar yeniden açılır.",
        "Dövizli çekte Dirhem kur farkını, çekin tahsil ya da ciro edildiği gün yazar.",
        "Ciroyu geri almak için \"Ödemeler\" sayfasındaki ödeme kaydını iptal edin. Çek portföye \
         döner.",
        "Vadesine 7 gün ya da daha az kalan çekin vadesi kırmızı yazar. Vadesi yaklaşan çekler \
         \"Hatırlatmalar\" sayfasında da görünür.",
        "Bir anda yalnız bir çekin bölümü açıktır. Başka bir çekin düğmesine basarsanız, önceki \
         bölüm kapanır.",
        "\"Karşılıksız / iade\" için rolünüzde \"Fatura iptali\" izni gerekir.",
    ],
    related: &[
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
        ("Hatırlatmalar", "/hatirlatmalar"),
    ],
};

static PENDING_SALES: Topic = Topic {
    title: "Stoğu bekleyen satışlar",
    about: "Stokta yeterli mal yokken kesilen faturaların eksik kısmı. Mal gelince, bu kısmı gelen \
            partiye bu sayfada eşlersiniz.",
    steps: &[
        "Mal geldiğinde, satışın kartında \"Eşle\" düğmesine basın. Kartın altında eşleme bölümü \
         açılır.",
        "Malın verileceği partiyi seçin.",
        "Adedi yazın. Parti yetmiyorsa, bir kısmını şimdi, kalanını sonra eşleyebilirsiniz.",
        "\"Bugünün tarihiyle eşle\" düğmesine basın. Stok o partiden düşer ve Dirhem satışın \
         maliyetini yazar. Tamamı eşlenen satır listeden kalkar.",
    ],
    terms: &[
        (
            "… adet bekliyor",
            "Henüz eşlenmeyen adet. Altında faturadaki toplam miktar yazar.",
        ),
        (
            "Neden",
            "Fatura kesilirken seçilen neden ve onaylayan kişi.",
        ),
    ],
    notes: &[
        "Dikkat: Eşlemeden önce partiyi ve adedi kontrol edin. Eşlemeyi bu sayfada geri \
         alamazsınız. Dirhem eşlemeyi bugünün tarihiyle kaydeder.",
        "Eşleme kendiliğinden olmaz. Mal stoğa girdikten sonra bekleyen satışı bu sayfada eşleyin.",
        "Mal alışla, ödünçle ya da üretimle gelebilir.",
        "SKT'si geçen partiyi seçemezsiniz.",
        "Ürünün stokta partisi yoksa, eşleme bölümünde \"Alış faturası gir\" çıkar. Bu düğme \
         yeni alış faturasını bu ürünün kalemiyle açar.",
        "Liste boşsa, stoğu bekleyen satış yoktur. Yapılacak bir iş kalmamıştır.",
    ],
    related: &[
        ("Satış faturaları", "/satis"),
        ("Alış faturaları", "/alis"),
        ("Üretim", "/uretim"),
        ("Stok durumu", "/stok"),
    ],
};

static LEGACY_INVOICES: Topic = Topic {
    title: "Eski faturalar",
    about: "Eski programdan aktarılan faturaların arşivi. Bu sayfa yalnız bakmak içindir. Aktarım \
            bu faturaları eski tarihleriyle deftere yazar. Bu yüzden faturalar ciroya ve kâr/zarar \
            raporuna girer. Stok ve cari bakiyeleri değişmez.",
    steps: &[
        "Bir faturayı bulmak için kutuya eski numarasını, matbu nosunu ya da müşterinin adını \
         yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin.",
        "Bir tarih aralığı için \"Başlangıç\" ve \"Bitiş\" tarihlerini yazın.",
        "Ayrıntıyı görmek için faturanın kartına basın. Kartta numara, müşteri, tarih, matbu no, \
         tutar ve kalem sayısı yazar.",
        "Bir müşterinin bütün eski faturaları için carinin sayfasında \"Eski faturalar\" düğmesine \
         basın.",
        "Bütün müşterilerin faturalarını yeniden görmek için \"Tüm müşteriler\" düğmesine basın.",
        "Arama ya da süzgeç hiçbir fatura göstermiyorsa, \"Süzgeci temizle\" düğmesine basın.",
    ],
    terms: &[
        (
            "Geçerli / İptaller",
            "\"Durum\" kutusunun seçenekleri. \"Geçerli\" iptal edilmeyen faturaları, \"İptaller\" \
             yalnız iptal edilen faturaları gösterir.",
        ),
        (
            "iptal",
            "Eski programda iptal edilen fatura. Soluk görünür ve toplama girmez.",
        ),
        (
            "Matbu no",
            "Faturanın basıldığı matbu formun üstündeki numara.",
        ),
        (
            "cari kartı eşlenemedi / ürün kartı eşlenemedi",
            "Aktarımda Dirhem'de karşılığı bulunamayan müşteri ya da ürün.",
        ),
    ],
    notes: &[
        "Kalemin birim fiyatı eski programın kaydında yoksa, fiyatın yerinde \"—\" yazar. \
         Faturanın toplamı her zaman vardır.",
        "Alttaki toplam, listedeki iptal edilmeyen faturaların toplamıdır.",
        "Bu sayfadaki faturaları değiştiremez ve iptal edemezsiniz.",
    ],
    related: &[("Satış faturaları", "/satis"), ("Cariler", "/cariler")],
};

// ---------------------------------------------------------------------------------------------
// Alış
// ---------------------------------------------------------------------------------------------

static INCOMING: Topic = Topic {
    title: "Gelen e-Faturalar",
    about: "Tedarikçilerin size kestiği e-Faturalar. Dirhem faturaları 6 saatte bir \
            Maliye'den alır. Kayıt bekleyen fatura varsa, menüde \"Gelen e-Faturalar\" satırında \
            sayısı görünür. Dirhem hiçbir faturayı kendisi kaydetmez: alış ya da masraf olarak \
            siz kaydedersiniz.",
    steps: &[
        "Yeni faturayı beklemeden almak için \"Şimdi denetle\"ye basın.",
        "Faturayı açmak için kartına basın.",
        "Tedarikçiyi kontrol edin. Tedarikçi boşsa, kutudan seçin ya da \"Bu satıcıya tedarikçi kartı aç\"a basın.",
        "\"Fatura nereye yazılacak?\" bölümünde \"Alış\" ya da \"Masraf\" seçin.",
        "Alışta her satırın ürününü seçin ve stoğa girecek adedi yazın.",
        "Üründe SKT takip ediliyorsa, SKT'yi yazın. Aynı satırda iki SKT varsa, \"Başka SKT ekle\"ye basın.",
        "Satır nakliye gibi bir hizmetse, \"Mal değil, masraf\" kutusunu işaretleyin. Sonra kategoriyi seçin.",
        "Masrafta kategoriyi seçin. Peşin ödediyseniz, kasa ya da banka hesabını da seçin.",
        "\"Alışı kaydet\" ya da \"Masrafı kaydet\" düğmesine basın.",
    ],
    terms: &[
        (
            "kayıt bekliyor",
            "Henüz Dirhem'e yazılmamış fatura. Stok ve tedarikçi borcu değişmedi.",
        ),
        (
            "kaydedildi",
            "Alışı ya da masraf fişi olan fatura. Kaydın bağlantısı faturanın sayfasındadır.",
        ),
        (
            "kaydedilmedi",
            "\"Kaydetme\" ile kapatılan fatura. \"Yeniden kayda al\" kararı geri alır.",
        ),
        (
            "tedarikçi iptal etti",
            "Tedarikçi faturayı Maliye'de iptal etti. Fatura Dirhem'de kayıtlıysa, o kaydı siz \
             iptal edersiniz.",
        ),
        (
            "Bu fatura zaten kayıtlı olabilir",
            "Aynı numaralı ya da aynı gün ve aynı tutarlı bir kayıt var. Aynı faturaysa, \"Bu \
             kayda bağla\"ya basın. Değilse, \"Hayır, bu ayrı bir fatura\" kutusunu işaretleyin.",
        ),
        (
            "kod aynı, kontrol edin",
            "Tedarikçinin ürün kodu Dirhem'deki bir ürünün koduyla aynı. Dirhem ürünü bu yüzden \
             seçti. Yanlışsa, \"Ürünü değiştir\"e basın.",
        ),
        (
            "Stoğa girecek adet",
            "Faturadaki 5 kutu stokta 500 adetse, 500 yazın. Dirhem bunu sonraki fatura için \
             hatırlar.",
        ),
    ],
    notes: &[
        "Tutarlar faturadan gelir ve değişmez. Adedi değiştirmek yalnız birim maliyeti değiştirir.",
        "Dirhem seçtiğiniz ürünü ve kategoriyi hatırlar. Aynı tedarikçinin sonraki faturası dolu \
         gelir.",
        "Dirhem KDV oranı başına bir masraf fişi keser. Fişlerin toplamı faturanın toplamıdır.",
        "Tedarikçi faturaya vergi numaranızı yazmadıysa, fatura bu listede görünmez. O faturayı \
         elle girin.",
        "Dirhem yalnız son 55 günün faturalarını alır.",
    ],
    related: &[
        ("Alış faturaları", "/alis"),
        ("Giderler", "/giderler"),
        ("e-Fatura ayarları", "/e-fatura"),
    ],
};

static PURCHASES: Topic = Topic {
    title: "Alış faturaları",
    about: "Tedarikçilerden gelen faturaların listesi. Kesinleşen alış malı stoğa alır ve \
            tedarikçiye borç yazar.",
    steps: &[
        "Yeni fatura için \"Yeni alış\"a basın.",
        "Bir alışı açmak için kartına basın. Taslaklar listenin başındadır.",
        "Bir alışı bulmak için tedarikçinin adını ya da fatura numarasını kutuya yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin.",
    ],
    terms: &[
        (
            "taslak",
            "Malı henüz stoğa girmemiş alış. Taslağı değiştirebilir ve silebilirsiniz.",
        ),
        ("kesinleşti", "Malı stoğa girmiş alış."),
        ("iptal", "İptal edilmiş alış. Malı stoktan çıkmıştır."),
        (
            "ödendi / kalan … / ödenmedi",
            "Kesinleşmiş alışın ödeme durumu. \"kalan\" tedarikçiye henüz ödenmeyen tutardır.",
        ),
        (
            "ithalat",
            "Bir ithalat dosyasına bağlı alış. Bu etikete basınca dosya açılır.",
        ),
        (
            "eski program",
            "Geçişten önceki alış. Aktarım dosyasının \"Geçmiş alışlar\" sayfasından gelir. \
             Yalnız bilgi içindir: stoğu ve tedarikçi borcunu değiştirmez. Geçiş günündeki stok \
             ve borç açılıştadır.",
        ),
    ],
    notes: &[
        "Eski programın alışlarını değiştiremezsiniz. Yanlışsa, aktarım dosyasında düzeltin ve \
         dosyayı yeniden yükleyin.",
        "Yurt dışından ya da Türkiye'den gelen mal için önce ithalat dosyası açın. Faturayı \
         dosyanın içinden ekleyin.",
        "Hizmet ve masraf faturaları bu sayfaya girmez. Onları \"Giderler\" sayfasında kaydedin.",
        "Maliye hesabı yazıldıysa, aramanın üstünde \"Gelen e-Faturalar\" bağlantısı vardır. \
         Tedarikçinin e-Fatura'sını oradan kaydedin.",
    ],
    related: &[
        ("İthalat dosyaları", "/ithalat"),
        ("Ödemeler", "/odemeler"),
        ("Stok durumu", "/stok"),
        ("Giderler", "/giderler"),
    ],
};

static PURCHASE_INVOICE: Topic = Topic {
    title: "Alış faturası",
    about: "Tedarikçinin faturasını önce taslak olarak kaydedersiniz. Kesinleşen alış her kalemi \
            bir parti olarak stoğa alır ve tedarikçiye borç yazar.",
    steps: &[
        "Tedarikçiyi seçin.",
        "Tedarikçinin fatura numarasını ve fatura tarihini yazın.",
        "Mal faturadan başka bir gün geldiyse, \"Malın geldiği gün\"ü yazın. Bu kutu boşsa, \
         Dirhem fatura tarihini alır.",
        "Faturadaki birim fiyatlar KDV dahilse, \"Birim fiyatlar\" kutusunda \"KDV dahil\"i \
         seçin.",
        "Faturadaki her ürün için bir kalem ekleyin.",
        "Her kalemde miktarı, faturadaki birim fiyatı, KDV'yi, SKT'yi ve varsa lot numarasını \
         yazın.",
        "Alttaki \"Genel toplam\"ı faturadaki toplamla karşılaştırın.",
        "\"Taslağı kaydet\"e basın.",
        "İsterseniz, faturanın fotoğrafını ya da PDF'ini \"Belge ekleri\"ne ekleyin.",
        "\"Kesinleştir…\"e basın. Dirhem taslağı kaydeder ve düğmelerin üstünde \"Alışı \
         kesinleştir\" bölümünü açar.",
        "Bu bölümdeki \"Kesinleştir\" düğmesine basın. Mal stoğa girer.",
    ],
    terms: &[
        (
            "Miktar",
            "Adedi yazın. \"5 × 100\" biçiminde de yazabilirsiniz. Ürün kartında kutu içi adet \
             varsa, \"5 kutu\" da yazabilirsiniz.",
        ),
        (
            "Birim fiyatlar",
            "Kutu \"KDV hariç\" ile başlar. Faturadaki birim fiyatların içinde KDV varsa, \"KDV \
             dahil\"i seçin. Dirhem KDV'yi kalem tutarının içinden hesaplar. Böylece genel \
             toplam faturadaki toplamla aynı olur. İthalat dosyası seçiliyse, bu kutu görünmez.",
        ),
        (
            "SKT (zorunlu)",
            "Ürünün SKT takibi varsa, son kullanma tarihini yazın. Tarih yoksa Dirhem kaydı \
             almaz.",
        ),
        (
            "İthalat dosyası",
            "Yerel alışta \"Yok (yerel alış)\" seçili kalır. Dosyaya bağlı fatura bu sayfada \
             kesinleşmez. Onu dosyadaki \"Mal geldi\" adımı kesinleştirir. Dosya seçilince \
             kalemlerin KDV'si %0 gelir, çünkü ithalatın KDV'si gümrükte ödenir.",
        ),
        (
            "son alış …",
            "Ürünün son alış fiyatı, tarihi ve tedarikçisi. Dirhem önce bu tedarikçiden son alışı \
             gösterir. Birim fiyat boşsa ve para birimi aynıysa, Dirhem bu fiyatı kutuya yazar. \
             \"Birim fiyatlar\" kutusu \"KDV dahil\" ise, Dirhem fiyatı KDV dahil gösterir.",
        ),
        (
            "Ödeme gir",
            "Kesinleşmiş alışın ödenmemiş kısmı varsa görünür. Ödeme sayfası bu tedarikçi ve bu \
             fatura seçili açılır.",
        ),
        (
            "Ödenen / Kalan",
            "Alışa eşlenen ödemelerin toplamı ve tedarikçiye henüz ödenmeyen tutar. İthalat \
             dosyasının ön ödemeleri de sayılır.",
        ),
        (
            "Kartı güncelle",
            "Yazdığınız KDV oranı ürün kartındakinden farklıysa, bu düğme görünür. Düğme kartı bu \
             oranla günceller.",
        ),
        (
            "Parti maliyeti",
            "Malın stoğa girdiği birim maliyet. Bu tutar KDV hariçtir.",
        ),
        (
            "Taslağı sil",
            "Taslağı siler ve önce onay ister. Taslak kesinleşmediği için stoğa ve hesaplara \
             etkisi yoktur.",
        ),
        (
            "İptal et",
            "Kesinleşmiş alışı iptal eder. Başlığın altında bir bölüm açılır. İptalin nedenini \
             oraya yazın. Sonra \"Alışı iptal et\" düğmesine basın.",
        ),
    ],
    notes: &[
        "Dikkat: Alışı iptal etmeden önce doğru belgeyi açtığınızı kontrol edin. İptal geri \
         alınamaz. Dirhem partileri stoktan çıkarır ve tedarikçiye yazdığı borcu geri alır.",
        "Kesinleşmiş alışı değiştiremezsiniz. Alış yanlışsa, \"İptal et\" ile iptal edin. Sonra \
         alışı yeniden kaydedin.",
        "Alışın partilerinden mal çıktıysa, alışı iptal edemezsiniz. Satış, hediye, imha ve sayım \
         farkı mal çıkarır. Önce o çıkışları geri alın.",
        "Ürün sayfasındaki \"Alış faturası gir\" düğmesiyle geldiyseniz, o ürün kalem olarak \
         hazırdır.",
        NEW_SUPPLIER,
        "Eksik ya da yanlış alanlar varsa, Dirhem hepsini birden gösterir. Her hata kendi \
         kutusunun altında kırmızı yazar.",
        "Kaydedilmemiş bir değişiklik varken sayfadan çıkarsanız, Dirhem önce sorar.",
        "Aynı tedarikçinin aynı numaralı faturası ikinci kez kesinleşmez.",
        "Bu sayfa yalnız mal alışı içindir. Hizmet ve masraf faturalarını \"Giderler\" sayfasında \
         kaydedin.",
        "İskonto alanı yoktur. Birim fiyata iskontosu düşülmüş tutarı yazın.",
        "İptal için rolünüzde \"Fatura iptali\" izni gerekir.",
    ],
    related: &[
        ("Alış faturaları", "/alis"),
        ("İthalat dosyaları", "/ithalat"),
        ("Ödemeler", "/odemeler"),
        ("Stok durumu", "/stok"),
    ],
};

static IMPORTS: Topic = Topic {
    title: "İthalat dosyaları",
    about: "Yurt dışından ya da Türkiye'den gelen her sevkiyatın bir dosyası vardır. Dosya \
            faturaları, ön ödemeleri ve navlun, gümrük gibi masrafları bir arada tutar. Dosya \
            malın gerçek maliyetini hesaplar.",
    steps: &[
        "Yeni sevkiyat için \"Yeni dosya\"ya basın.",
        "Bir dosyayı açmak için kartına basın.",
        "Bir dosyayı bulmak için dosya numarasını ya da tedarikçinin adını kutuya yazın.",
        "Listeyi daraltmak için \"Durum\" kutusundan bir durum seçin.",
    ],
    terms: &[
        ("açık", "Dosya açıldı. Mal henüz gelmedi."),
        ("ödendi", "Tedarikçiye ön ödeme yapıldı."),
        (
            "mal geldi",
            "Mal stoğa girdi. Sonradan gelen masrafları hâlâ ekleyebilirsiniz.",
        ),
        ("kapandı", "Dosya kapandı. Artık masraf ekleyemezsiniz."),
    ],
    notes: &[
        "Dikkat: Dosyayı açmadan önce tedarikçiyi kontrol edin. Dosya silinemez ve iptal \
         edilemez.",
    ],
    related: &[("Alış faturaları", "/alis"), ("Ödemeler", "/odemeler")],
};

static IMPORT_FILE: Topic = Topic {
    title: "İthalat dosyası",
    about: "Bir sevkiyatın bütün işleri bu dosyadadır. Dirhem masrafları mallara dağıtır. Böylece \
            her partinin gümrüklenmiş maliyeti çıkar.",
    steps: &[
        "Yeni dosyada tedarikçiyi seçin.",
        "Masraf dağıtımını seçin.",
        "\"Dosyayı aç\"a basın.",
        "Tedarikçinin faturasını yazmak için \"Fatura ekle\"ye basın.",
        "Faturayı taslak olarak kaydedin. Fatura bu adımda kesinleşmez.",
        "Tedarikçiye para gönderdiyseniz, ödemeyi \"Ön ödeme yap\" ile kaydedin.",
        "Navlun, gümrük ve nakliye gibi masraflar için \"Masraf ekle\"ye basın. Form \
         \"Masraflar\" bölümünde açılır.",
        "Mal depoya gelince \"Mal geldi…\"ye basın. Bir bölüm açılır.",
        "Bu bölümde malın geldiği günü yazın.",
        "\"Stoğa al\"a basın. Dirhem faturaları kesinleştirir ve malı stoğa alır. Ön ödemeleri \
         faturaya sayar. Masrafları partilere dağıtır.",
        "Sonradan gelen masrafları da \"Masraf ekle\" ile ekleyin.",
        "Bütün masraflar tamamlanınca \"Dosyayı kapat\"a basın.",
        "Kapatmayı onaylayın. Dosya kapanır.",
    ],
    terms: &[
        (
            "Bilgileri düzenle",
            "Mal gelene kadar tedarikçiyi, açılış tarihini, masraf dağıtımını ve notu \
             değiştirebilirsiniz. Form kutunun altında açılır.",
        ),
        (
            "Masraf dağıtımı",
            "\"Değere göre\" masrafı malların tutarı oranında paylaştırır. \"Miktara göre\" \
             masrafı adet oranında paylaştırır.",
        ),
        (
            "taslak / dağıtıldı",
            "Masrafın durumu. Mal gelmeden yazdığınız masraf taslak kalır ve silinebilir. Mal \
             gelince Dirhem bu masrafı dağıtır. Mal geldikten sonra yazdığınız masraf hemen \
             dağıtılır.",
        ),
        (
            "Partiler ve gümrüklenmiş maliyet",
            "Stoğa giren partiler ve masraf payı eklenmiş birim maliyetleri.",
        ),
        (
            "Cariye borç / Kasadan ya da bankadan ödendi",
            "Masrafın nasıl ödendiği. \"Cariye borç\" masrafı nakliyeciye ya da gümrükçüye borç \
             yazar. Öteki seçenek masrafı ödendiği hesaptan düşer. Listede yalnız masrafın para \
             birimindeki hesaplar vardır.",
        ),
    ],
    notes: &[
        "Dikkat: Dosyayı kapatmadan önce bütün masrafların eklendiğini kontrol edin. \"Dosyayı \
         kapat\" onay ister ve geri alınamaz. Kapanan dosya yeniden açılamaz. Kapanan dosyaya \
         masraf eklenemez.",
        "Mal geldikten sonra dosyanın bilgileri ve masraf dağıtımı değişmez. Yeni ön ödeme de \
         kaydedemezsiniz.",
        "Yalnız taslak masrafı silebilirsiniz. \"Sil\" önce onay ister. Dağıtılmış masraf \
         silinemez.",
        "Dosyada fatura ya da ön ödeme varsa, tedarikçiyi değiştiremezsiniz.",
        "Ön ödeme faturayla aynı para birimindeyse, mal gelince Dirhem ödemeyi kendiliğinden \
         faturaya sayar.",
        "Dağıtım anında partiden satılmış adet varsa, Dirhem o adede düşen payı doğrudan satılan \
         malın maliyetine yazar.",
        "İthalatta ödenen KDV'nin indirilip indirilmeyeceğini \"Firma ayarları\" belirler.",
    ],
    related: &[
        ("İthalat dosyaları", "/ithalat"),
        ("Alış faturaları", "/alis"),
        ("Ödemeler", "/odemeler"),
    ],
};

// ---------------------------------------------------------------------------------------------
// Stok
// ---------------------------------------------------------------------------------------------

static PRODUCTS: Topic = Topic {
    title: "Ürünler",
    about: "Satılan mal ve hizmetlerin kartları. Her kartta eldeki stok da görünür.",
    steps: &[
        "Bir ürünü bulmak için adını, markasını ya da stok kodunu kutuya yazın.",
        "Ürünün stoğunu ve partilerini görmek için adına basın.",
        "Mal geldiyse, \"İşlemler\" menüsünden \"Alış faturası gir\"i seçin. Yeni alış faturası açılır.",
        "Ürünün kartı yoksa, önce \"İşlemler\" menüsünden \"Yeni ürün\"ü seçin. Kart formu açılır.",
        "Kartı kaydettikten sonra ürünü alış faturasına ekleyin.",
        "Kartı değiştirmek için sağdaki kaleme basın.",
    ],
    terms: &[
        ("Stok: … adet", "Eldeki toplam miktar."),
        (
            "kritik stok altında",
            "Eldeki miktar, kartta yazılan kritik stok seviyesinin altına inmiş.",
        ),
        (
            "hizmet",
            "Stoğu tutulmayan kalem, örneğin nakliye ya da kurulum.",
        ),
        ("pasif", "Kullanılmayan ürün. Yeni belgelerde çıkmaz."),
    ],
    notes: &[
        "Ürün silinmez. Ürünü artık kullanmayacaksanız, kartında \"Aktif\" işaretini kaldırın.",
        "Ürün stoğa faturayla girer. Stoğu bu sayfada değiştiremezsiniz. Stoğu alış, üretim, \
         sayım ve satış değiştirir.",
        "Liste en çok 500 ürün gösterir. Aradığınız ürün yoksa, aramayı daraltın.",
    ],
    related: &[
        ("Stok durumu", "/stok"),
        ("Alış faturaları", "/alis"),
        ("Sayım", "/sayim"),
    ],
};

static PRODUCT: Topic = Topic {
    title: "Ürün sayfası",
    about: "Bir ürünün eldeki stoğu, partileri ve kart bilgileri.",
    steps: &[
        "Toplam miktarı ve partileri görmek için \"Stok\" kutusuna bakın. SKT'si en yakın parti \
         üsttedir.",
        "Ürünü stok listesinde görmek için \"Stok durumu →\"na basın. Liste yalnız bu ürünle \
         açılır.",
        "Bu üründen almak için \"Alış faturası gir\"e basın. Yeni alış faturası bu ürünün \
         kalemiyle açılır.",
        "Faturada tedarikçiyi seçin.",
        "Miktarı ve fiyatı yazın.",
        "\"Taslağı kaydet\"e basın.",
        "Kartı değiştirmek için \"Düzenle\"ye basın.",
    ],
    terms: &[
        (
            "Parti / lot …",
            "Aynı girişle gelen ve aynı SKT'yi taşıyan mal. Giriş bir alış, üretim ya da sayım \
             olabilir. Üreticinin lot numarası varsa, Dirhem \"lot 123\" yazar. Lot numarası \
             yoksa, \"Parti\" yazar.",
        ),
        ("Giriş", "Partinin stoğa girdiği gün."),
        (
            "Alış faturası / Üretim / Sayım",
            "Partiyi açan kayıt. Adına basınca o kaydın sayfası açılır.",
        ),
        (
            "maliyet …",
            "Partinin birim maliyeti. Bunu yalnız \"Maliyet ve kârı görme\" izni olanlar görür.",
        ),
        ("SKT … gün", "Son kullanma tarihi ve kalan gün."),
        (
            "SKT yakın / SKT yaklaşıyor / SKT geçti",
            "Partinin son kullanma tarihi firma ayarlarındaki uyarı eşiklerine girmiş ya da \
             geçmiştir. \"Stok durumu\" sayfası aynı eşikleri ve aynı sözleri kullanır.",
        ),
        ("Geçmiş", "Kartı kimin, ne zaman değiştirdiği."),
    ],
    notes: &["Satışta başka parti seçilmezse, Dirhem malı SKT'si en yakın partiden düşer."],
    related: &[("Ürünler", "/urunler"), ("Stok durumu", "/stok")],
};

static PRODUCT_FORM: Topic = Topic {
    title: "Ürün kartı",
    about: "Bu sayfada yeni ürün kartı açarsınız ya da var olan kartı değiştirirsiniz. Yeni \
            belgeler KDV oranını ve liste fiyatını bu karttan alır.",
    steps: &[
        "Stok kodunu ve ürün adını yazın. Her ürünün stok kodu farklı olmalıdır.",
        "\"Mal (stoklu)\" ya da \"Hizmet (stoksuz)\" türünü seçin.",
        "KDV oranını kontrol edin. Yeni kartta en çok kullanılan oran seçili gelir.",
        "İsterseniz, liste fiyatını ve para birimini yazın.",
        "Ürün malsa, kutu içi adedi ve kritik stok seviyesini yazın.",
        "Ürün malsa ve SKT'si izlenecekse, \"Partilerde SKT takip edilsin\"i işaretleyin.",
        "\"Kaydet\"e basın.",
    ],
    terms: &[
        (
            "Kutu içi adet",
            "Alışta \"5 kutu\" yazdığınızda Dirhem kutuyu bu sayıyla adede çevirir.",
        ),
        (
            "Kritik stok (adet)",
            "Eldeki miktar bunun altına inince ana sayfada ve ürün listesinde uyarı çıkar.",
        ),
        (
            "Partilerde SKT takip edilsin",
            "İşaretliyse, alışta ve üretimde SKT yazmak zorunludur.",
        ),
        (
            "Liste fiyatı",
            "Faturada önerilen fiyat. Dirhem bu fiyatı yalnız müşteriye özel ya da daha önce \
             kesilmiş bir fiyat yoksa önerir.",
        ),
        (
            "Aktif",
            "İşareti kaldırılan ürün pasif olur. Pasif ürün listelerde ve yeni belgelerde \
             görünmez.",
        ),
    ],
    notes: &[
        "Ürün silinmez. Ürünü kullanmayacaksanız, pasife alın.",
        "Hizmetin stoğu tutulmaz. Hizmet alış faturasına yazılmaz ve üretilemez.",
        "Kart açmak ve değiştirmek için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir.",
    ],
    related: &[("Ürünler", "/urunler")],
};

static STOCK_ENTRY: Topic = Topic {
    title: "Stok girişi",
    about: "Stoğa mal eklemenin yolları. Stok elle değişmez. Her giriş bir kayda dayanır. Kaydın \
            türü malın nereden geldiğine bağlıdır.",
    steps: &[
        "Mal tedarikçiden geldiyse, \"Alış faturası gir\"e basın.",
        "Mal yurt dışından geldiyse, önce \"İthalat dosyaları\" sayfasında dosyasını açın.",
        "Malı kendiniz ürettiyseniz ya da hazırladıysanız, \"Üretim girişi\"ne basın.",
        "Malın faturası yoksa, alttaki formu doldurun. Örneğin sayımda bulunan ya da devirden \
         kalan malın faturası yoktur.",
        "Formda ürünü seçin.",
        "Giriş tarihini, SKT'yi, adedi ve birim maliyeti yazın.",
        "\"Stoğa ekle\"ye basın. Eksik ya da yanlış alan varsa, Dirhem hepsini kutularının \
         altında gösterir. Yoksa onay ister.",
        "Girişi onaylayın. Mal yeni bir parti olarak stoğa girer ve \"Stok durumu\" sayfasında \
         görünür.",
    ],
    terms: &[
        (
            "Birim maliyet",
            "Malın bir adedinin size maliyeti. Bu tutar sizin tahmininizdir. Tutarı EUR ya da TL \
             cinsinden yazın. Alttaki satır öteki para birimindeki karşılığı gösterir. Dirhem \
             giriş gününün kurunu kullanır.",
        ),
        (
            "SKT",
            "Son kullanma tarihi. SKT takibi olan üründe zorunludur.",
        ),
        (
            "Faturası olmayan mal",
            "Tedarikçiye borç yazılmadan stoğa giren mal.",
        ),
    ],
    notes: &[
        "Dikkat: Faturası olan malı bu formla eklemeyin. Bu form tedarikçiye borç yazmaz.",
        "Faturasız giriş hemen kesinleşir. Giriş \"Sayım\" sayfasında tek satırlık bir sayım \
         olarak görünür. Dirhem partinin maliyetini \"tahmini\" diye işaretler.",
        "Yanlış bir girişi sayımla geri alın. Yeni bir sayımda o partinin sayılan miktarını \
         düzeltin.",
        "Giriş tarihinde EUR kuru yoksa, Dirhem kaydı almaz. Kuru \"Kurlar\" sayfasında yazın.",
        "Hizmet kalemleri stok tutmaz. Formda yalnız stoklu ürün seçilebilir.",
    ],
    related: &[
        ("Stok durumu", "/stok"),
        ("Alış faturaları", "/alis"),
        ("Üretim", "/uretim"),
        ("Sayım", "/sayim"),
    ],
};

static STOCK: Topic = Topic {
    title: "Stok durumu",
    about: "Eldeki malın partilere göre listesi. Her partinin SKT'si, giriş günü, miktarı ve \
            maliyeti görünür. Mal eklemek için \"Stok ekle\" düğmesine basın.",
    steps: &[
        "Bir ürünü bulmak için adını, markasını ya da stok kodunu kutuya yazın.",
        "Ürünün partilerini görmek için ürünün altındaki satırlara bakın. SKT'si en yakın parti \
         üsttedir.",
        "Tükenmiş partileri de görmek için \"Biten partileri de göster\"i işaretleyin.",
        "Ürünün sayfasını açmak için ürünün adına basın.",
        "Stoğa mal eklemek için \"Stok ekle\"ye basın. Açılan sayfada alış faturası, üretim ve \
         faturasız giriş yolları vardır.",
        "Bu yollardan malınıza uygun olanı seçin.",
    ],
    terms: &[
        (
            "lot …",
            "Üreticinin lot numarası, örneğin \"lot 123\". Lot numarası olmayan partide \"Parti\" \
             yazar.",
        ),
        (
            "SKT geçti",
            "Son kullanma tarihi geçmiş parti. Bu parti satılamaz. Onu \"Hediye ve imha\" \
             sayfasından imha olarak çıkarın.",
        ),
        (
            "SKT yakın / SKT yaklaşıyor",
            "Son kullanma tarihi firma ayarlarındaki uyarı eşiklerine girmiş parti.",
        ),
        (
            "(tahmini)",
            "Maliyeti açılışta ya da sayımda tahminle yazılmış parti.",
        ),
        (
            "Birim maliyet",
            "Partinin birim maliyeti. Bu sütunu yalnız \"Maliyet ve kârı görme\" izni olanlar görür.",
        ),
    ],
    notes: &[
        "Listedeki miktarları elle değiştiremezsiniz. Partileri alış, ithalat, üretim, sayım ve \
         açılış oluşturur. Satış, hediye, imha ve sayım partileri azaltır.",
        "Satışta başka parti seçilmezse, Dirhem malı bu sıradaki ilk partiden düşer.",
        "Depodaki miktar buradakinden farklıysa, farkı \"Sayım\" ile düzeltin.",
    ],
    related: &[
        ("Stok girişi", "/stok/giris"),
        ("Ürünler", "/urunler"),
        ("Sayım", "/sayim"),
        ("Hediye ve imha", "/stok-cikis"),
        ("Alış faturaları", "/alis"),
    ],
};

static STOCK_COUNTS: Topic = Topic {
    title: "Sayım",
    about: "Depodaki malı sayarsınız ve Dirhem sayımı kayıttaki stokla karşılaştırır. Sayım \
            kesinleşince Dirhem farkları stoğa işler.",
    steps: &[
        "\"Yeni sayım\"a basın. Başlığın altında bir bölüm açılır.",
        "Bu bölümde sayım tarihini seçin.",
        "Yalnız bazı ürünleri sayacaksanız, o ürünleri seçin. Seçim boşsa, eldeki bütün partiler \
         sayıma gelir.",
        "\"Sayımı başlat\"a basın. Açılan sayfada sayılan miktarları yazarsınız.",
        "Yarım kalan ya da geçmiş bir sayımı açmak için listede kartına basın.",
    ],
    terms: &[
        ("… satır", "Sayımdaki parti sayısı."),
        (
            "… satırda fark / fark yok",
            "Sayılan miktarı kayıttakinden farklı çıkan satır sayısı.",
        ),
    ],
    notes: &[
        "Dikkat: Sayımı kesinleştirmeden önce miktarları kontrol edin. Kesinleşen sayım \
         değiştirilemez ve iptal edilemez. Hatayı yeni bir sayımla düzeltin.",
    ],
    related: &[("Stok durumu", "/stok")],
};

static STOCK_COUNT: Topic = Topic {
    title: "Sayım sayfası",
    about: "Bu sayfada her partinin sayılan miktarını yazarsınız. Sayım kesinleşince Dirhem eksik \
            ve fazlaları stoğa düzeltme olarak işler.",
    steps: &[
        "Her satırda \"Sayılan\" kutusuna depoda saydığınız miktarı yazın. Kutu kayıttaki \
         miktarla dolu gelir.",
        "Miktarı farklı olan satırları düzeltin.",
        "Bir satırı bulmak için ürünün adını, kodunu ya da lot numarasını arama kutusuna yazın.",
        "Yalnız miktarı değişen satırları görmek için \"Farklı\"ya basın.",
        "Kayıtta olmayan bir parti bulduysanız, ürünü ekleyin.",
        "Yeni partinin SKT'sini, adedini ve birim maliyetini yazın.",
        "Ara vermek için \"Taslağı kaydet\"e basın. Sayım taslak olarak durur.",
        "Sayım bitince \"Kesinleştir…\"e basın. Düğmelerin üstünde bir bölüm açılır. Bölüm kaç \
         satırda eksik, kaç satırda fazla olduğunu gösterir.",
        "Bu bölümdeki \"Kesinleştir\" düğmesine basın. Dirhem farkları stoğa işler.",
    ],
    terms: &[
        ("kayıtta …", "Dirhem'in o partide beklediği miktar."),
        ("lot …", "Üreticinin lot numarası."),
        (
            "Tümü / Farklı / Yeni parti",
            "Görünen satırlar. \"Farklı\" sayılan miktarı kayıttakinden farklı satırları \
             gösterir. \"Yeni parti\" sayımda bulunan partileri gösterir.",
        ),
        ("−n / +n", "Satırdaki eksik ya da fazla adet."),
        (
            "Sayımda bulunan yeni parti",
            "Kayıtta olmayan ama sayımda çıkan mal. Bu mal, yazdığınız maliyetle yeni parti olur.",
        ),
    ],
    notes: &[
        "Dikkat: Kesinleştirmeden önce sayılan miktarları kontrol edin. Kesinleşen sayım \
         değiştirilemez ve iptal edilemez. Hatayı yeni bir sayımla düzeltin.",
        "Dikkat: Taslağı silmeden önce doğru sayımı açtığınızı kontrol edin. \"Taslağı sil\" onay \
         ister. Silinen taslak ve yazılan miktarlar geri gelmez.",
        "Beklenen miktar, kesinleşme anındaki stoktur. Sayımdan sonra kesilen faturalar da bu \
         miktardan düşülür.",
        "Sayım tarihi sonradan değiştirilemez.",
        "Kaydedilmemiş bir değişiklik varken sayfadan çıkarsanız, Dirhem önce sorar.",
    ],
    related: &[("Sayım", "/sayim"), ("Stok durumu", "/stok")],
};

static PRODUCTION: Topic = Topic {
    title: "Üretim",
    about: "İşletmenin kendi ürettiği ya da hazırladığı mal stoğa yeni bir parti olarak girer.",
    steps: &[
        "\"Yeni üretim\"e basın. Yeni üretim sayfası açılır.",
        "Bu sayfada üretimin bilgilerini yazın.",
        "\"Kaydet ve stoğa al\"a basın.",
        "Bir girişin ayrıntısını görmek ya da girişi iptal etmek için kartına basın.",
    ],
    terms: &[
        (
            "Malzeme",
            "Kullanılan malzemeler. Malzeme seçilmediyse \"maliyet elle girildi\" yazar.",
        ),
        (
            "birim maliyet",
            "Malzemelerin toplam maliyetinin üretilen miktara bölümü ya da elle yazılan tutar. \
             Bunu yalnız \"Maliyet ve kârı görme\" izni olanlar görür.",
        ),
        (
            "taslak",
            "Kaydedilmiş ama kesinleşmemiş giriş. Partisi stoğa girmemiştir. Kartındaki \
             \"Kesinleştir\" partiyi stoğa alır. Kartındaki \"Sil\" önce onay ister, sonra taslağı \
             siler.",
        ),
        (
            "kesinleşti / iptal",
            "Partisi stoğa girmiş giriş ve iptal edilmiş giriş.",
        ),
    ],
    notes: &[
        "Reçete tutulmaz. Kullanılan malzemeyi her üretimde elle seçin.",
        "Stoğu bekleyen satışları üretilen partiyle \"Stoğu bekleyen satışlar\" sayfasında \
         eşleyin.",
        "Bir üretimi geri almak için girişin sayfasındaki \"İptal et\"e basın. Bunun için \
         rolünüzde \"Fatura iptali\" izni gerekir.",
    ],
    related: &[
        ("Stoğu bekleyen satışlar", "/bekleyen"),
        ("Stok durumu", "/stok"),
    ],
};

static PRODUCTION_NEW: Topic = Topic {
    title: "Yeni üretim",
    about: "Üretilen ya da hazırlanan malı bu sayfaya yazarsınız. Kaydedince mal stoğa yeni bir \
            parti olarak girer.",
    steps: &[
        "Üretim tarihini yazın.",
        "Üretilen ürünü seçin.",
        "Üretilen miktarı ve SKT'yi yazın.",
        "\"Malzeme stoktan düşülsün\" ya da \"Maliyeti elle gir\" yöntemini seçin.",
        "\"Malzeme stoktan düşülsün\" seçiliyse, kullanılan her malzemeyi seçin.",
        "Her malzemenin partilerinden kaç adet kullanıldığını yazın.",
        "\"Maliyeti elle gir\" seçiliyse, birim maliyeti yazın.",
        "\"Kaydet ve stoğa al\"a basın. Üretilen parti stoğa girer ve seçilen malzemeler stoktan \
         düşer. Sonra sayfa listeye döner.",
    ],
    terms: &[
        (
            "Üretilen ürün",
            "Bu kutu ürünü arar. Bulunan ürünü seçin. \"Değiştir\" seçimi kaldırır.",
        ),
        (
            "Malzeme maliyeti … · birim maliyet yaklaşık …",
            "Seçilen malzemelerden hesaplanan ön izleme. Bunu yalnız \"Maliyet ve kârı görme\" izni olanlar \
             görür.",
        ),
    ],
    notes: &[
        "Reçete tutulmaz. Kullanılan malzemeyi her üretimde elle seçin.",
        "SKT'si geçmiş malzeme kullanılamaz. SKT takibi olan üründe SKT zorunludur.",
        "Dirhem kaydı alır ama malı stoğa alamazsa, sayfa nedenini yazar. Örneğin malzeme \
         partisinde o kadar mal olmayabilir. Hatayı düzeltin ve düğmeye yeniden basın. Sayfadan \
         çıkarsanız, giriş listede taslak olarak durur.",
        "Kaydedilmemiş bir değişiklik varken sayfadan çıkarsanız, Dirhem önce sorar.",
    ],
    related: &[("Üretim", "/uretim"), ("Stok durumu", "/stok")],
};

static PRODUCTION_ENTRY: Topic = Topic {
    title: "Üretim girişi",
    about: "Bir üretim girişinin ayrıntısı: üretilen parti, kullanılan malzeme, maliyet ve geçmiş.",
    steps: &[
        "Sayfanın üstünde ürüne ve duruma bakın.",
        "Altta tarihe, miktara, SKT'ye ve partide kalan adede bakın.",
        "Yanlış girilen üretimi geri almak için \"İptal et\"e basın. Başlığın altında bir bölüm \
         açılır.",
        "Bu bölümde iptalin nedenini yazın.",
        "\"Üretimi iptal et\"e basın.",
        "Giriş taslaksa, partiyi stoğa almak için \"İşlemler\" menüsünden \"Kesinleştir\"i seçin.",
        "Taslağı silmek için \"İşlemler\" menüsünden \"Taslağı sil\"i seçin.",
    ],
    terms: &[
        (
            "Partide kalan",
            "Üretilen partinin bugünkü miktarı. Satış ve eşleme bu miktarı azaltır.",
        ),
        (
            "Birim maliyet",
            "Üretilen partinin EUR ve TL birim maliyeti. Bunu yalnız \"Maliyet ve kârı görme\" izni olanlar \
             görür.",
        ),
        (
            "Kullanılan malzeme",
            "Stoktan düşülen malzeme partileri. Malzeme seçilmediyse, maliyet elle yazılmıştır.",
        ),
        (
            "Geçmiş",
            "Girişi kimin, ne zaman kaydettiği ve iptal ettiği.",
        ),
    ],
    notes: &[
        "Dikkat: Üretimi iptal etmeden önce doğru girişi açtığınızı kontrol edin. İptal geri \
         alınamaz. Üretilen parti stoktan çıkar ve malzemeler partilerine geri döner.",
        "Üretilen partiden mal çıktıysa, üretimi iptal edemezsiniz. Satış, eşleme, hediye, imha \
         ve sayım farkı mal çıkarır. Önce o işlemleri geri alın.",
        "İptal için rolünüzde \"Fatura iptali\" izni gerekir.",
        "\"Taslağı sil\" onay ister. Taslak kesinleşmediği için stoğa etkisi yoktur.",
    ],
    related: &[
        ("Üretim", "/uretim"),
        ("Stok durumu", "/stok"),
        ("Stoğu bekleyen satışlar", "/bekleyen"),
    ],
};

static STOCK_ISSUES: Topic = Topic {
    title: "Hediye ve imha",
    about: "Bu sayfa hediye, numune ve imha çıkışlarını tutar. Hediye ve numune müşteriye bedelsiz \
            verilen maldır. İmha, SKT'si geçen ya da bozulan malı stoktan çıkarır.",
    steps: &[
        "\"Yeni çıkış\"a basın. Yeni çıkış sayfası açılır.",
        "Bu sayfada çıkan malı seçin.",
        "\"Kaydet ve stoktan düş\"e basın.",
        "Yanlış bir çıkışı geri almak için kartındaki \"İptal et\"e basın. Kartın altında bir \
         bölüm açılır.",
        "Bu bölümde iptalin nedenini yazın.",
        "\"Çıkışı iptal et\"e basın.",
    ],
    terms: &[
        (
            "Hediye / numune",
            "Bir müşteriye bedelsiz verilen mal. Malın kime verildiği kayda yazılır.",
        ),
        (
            "İmha",
            "SKT'si geçen, bozulan ya da kırılan malın stoktan çıkarılması.",
        ),
        (
            "taslak",
            "Kaydedilmiş ama stoktan düşülememiş çıkış. Taslak stoğu etkilemez. Kartındaki \
             \"Stoktan düş\" yeniden dener. Yine olmazsa, nedenini yazar.",
        ),
    ],
    notes: &[
        "Dikkat: Çıkışı iptal etmeden önce doğru kartı seçtiğinizi kontrol edin. İptal geri \
         alınamaz. İptal edilen çıkışın malı aynı partilere döner.",
        "Kayıt hemen kesinleşir. Dirhem malı partinin maliyetiyle gidere yazar.",
        "İptal için rolünüzde \"Fatura iptali\" izni gerekir.",
        "Satılan malı bu sayfadan çıkarmayın. Satılan mal satış faturasıyla çıkar.",
    ],
    related: &[("Stok durumu", "/stok"), ("Sayım", "/sayim")],
};

static STOCK_ISSUE_NEW: Topic = Topic {
    title: "Yeni çıkış",
    about: "Hediye, numune ya da imha için stoktan çıkan malı partisiyle yazarsınız. Kaydedince \
            mal hemen stoktan düşer.",
    steps: &[
        "\"Hediye / numune\" ya da \"İmha\" türünü seçin.",
        "Tarihi yazın.",
        "Çıkış hediyeyse, malın kime verildiğini seçin.",
        "\"Çıkan mal\" bölümünde ürünü seçin. Ürünün partileri listelenir.",
        "Hangi partiden kaç adet çıktığını yazın.",
        "\"Kaydet ve stoktan düş\"e basın. Mal hemen stoktan çıkar ve sayfa listeye döner.",
    ],
    terms: &[
        (
            "Kime verildi",
            "Hediyenin ya da numunenin verildiği müşteri. İmhada bu kutu sorulmaz.",
        ),
        (
            "SKT geçti",
            "Son kullanma tarihi geçmiş parti. Bu parti hediye edilemez. Onu imha olarak çıkarın.",
        ),
        (
            "en çok …",
            "Partideki adet. Daha fazlasını yazarsanız, Dirhem kaydı almaz ve hatayı kutunun \
             altında yazar.",
        ),
    ],
    notes: &[
        "Dirhem malı partinin maliyetiyle gidere yazar.",
        "Dirhem kaydı alır ama malı stoktan düşemezse, sayfa nedenini yazar. Örneğin partide o \
         kadar mal olmayabilir. Hatayı düzeltin ve düğmeye yeniden basın. Sayfadan çıkarsanız, \
         çıkış listede taslak olarak durur.",
        "Kaydedilmemiş bir değişiklik varken sayfadan çıkarsanız, Dirhem önce sorar.",
    ],
    related: &[("Hediye ve imha", "/stok-cikis"), ("Stok durumu", "/stok")],
};

// ---------------------------------------------------------------------------------------------
// Vade, kasa ve banka
// ---------------------------------------------------------------------------------------------

static DUES: Topic = Topic {
    title: "Vade ve bakiyeler",
    about: "Bu sayfa kimin ne kadar borçlu olduğunu ve vadeleri gösterir: açık faturalar, cari \
            bakiyeleri, cari ekstresi ve hesap bildirisi. Sayfa hiçbir kaydı değiştirmez.",
    steps: &[
        "Ödenmemiş faturaları görmek için \"Vade listesi\"ni seçin. Liste faturaları vade \
         sırasıyla gösterir.",
        "\"Yön\" kutusundan \"Alacaklar (müşteri)\" ya da \"Borçlar (tedarikçi)\" seçin.",
        "Yalnız günü gelmiş faturaları görmek için \"Yalnızca vadesi gelen ve geçenler\"i \
         işaretleyin.",
        "Carilerin bakiyesini görmek için \"Bakiye listesi\"ni seçin. Liste her carinin bakiyesini \
         para birimine göre gösterir.",
        "Bir carinin hareketlerini görmek için \"Cari ekstresi\"ni seçin.",
        "Cariyi seçin. Ekstre iki tarih arasındaki bütün hareketleri ve bakiyeyi gösterir.",
        "Carinin bugün açık faturalarını görmek için \"Açık faturalar\"a basın. Liste her \
         faturanın kalanını, bekleme gününü ve durumunu gösterir.",
        "Bütün hareketlere dönmek için \"Hareketler\"e basın.",
        "Müşteriye gönderilecek ekstre ya da hesap bildirisi için \"PDF olarak aç\"a basın.",
    ],
    terms: &[
        (
            "Açık tutar",
            "Faturanın tahsil edilmemiş ya da ödenmemiş kısmı.",
        ),
        (
            "Artı / eksi bakiye",
            "Artı bakiye, cari bize borçlu demektir. Eksi bakiye, biz cariye borçluyuz demektir.",
        ),
        ("Bekleme", "Faturanın tarihinden bugüne geçen gün."),
        (
            "Borç / Alacak",
            "Ekstrede borç, carinin bize borcunu artırır. Örneğin fatura borçtur. Alacak, carinin \
             borcunu azaltır. Örneğin tahsilat alacaktır.",
        ),
        ("Devir", "Ekstrenin başlangıç tarihinden önceki bakiye."),
        (
            "Geçiş öncesi",
            "Eski programdaki faturalar ve aktarım dosyasındaki tahsilatlar. Bu satırlar bilgi \
             içindir ve bakiyeye girmez. Geçiş günündeki borç açılış kalemleridir.",
        ),
        (
            "Durum",
            "Bekleme gününe göre yazar: 0–30 gün BEKLİYOR, 31–60 gün DİKKAT, 61–90 gün GECİKMİŞ, \
             91 gün ve üstü KRİTİK.",
        ),
        (
            "Eşlenmemiş tahsilat",
            "Faturaya eşlenmemiş tahsilat. Dirhem bu tutarı toplam açıktan düşer ve net bakiyeyi \
             yazar.",
        ),
        ("EUR karşılığı", "Bakiyenin bugünkü kurla EUR tutarı."),
        (
            "Gecikme",
            "Vadeden bu yana geçen gün. Vadesi gelmemiş faturada gecikme yazmaz.",
        ),
        (
            "Hesap bildirisi",
            "\"Açık faturalar\" görünümünün PDF'i. Eski programdaki hesap bildirisinin yerini alır.",
        ),
    ],
    notes: &[
        "Vade listesinde kırmızı satırların vadesi geçmiştir.",
        "Açık faturalarda satırın rengi durumu gösterir: DİKKAT sarı, GECİKMİŞ turuncu, KRİTİK \
         kırmızı.",
        "\"PDF olarak aç\" seçili görünümün PDF'ini açar. \"Açık faturalar\" seçiliyse, PDF hesap \
         bildirisidir.",
        "Ekstrenin PDF'i açıklama yazmaz. Her belgenin numarasını, vadesini ve bekleme gününü \
         yazar. Açılış kalemi eski faturanın tarihiyle görünür. Tablonun altındaki satır en eski \
         ödenmemiş belgeyi gösterir.",
        "Ekstrenin ve hesap bildirisinin PDF'i satış faturasını matbu no ile gösterir. Müşterinin \
         elindeki faturada bu numara yazar. Ekrandaki listeler Dirhem'in fatura numarasını \
         gösterir.",
        "Liste boşsa, ödenmemiş fatura yoktur. \"Yalnızca vadesi gelen ve geçenler\" işaretliyken \
         liste boşsa, \"Süzgeci temizle\"ye basın. Liste vadesi ileride olan faturaları da \
         gösterir.",
        "Ekstre carinin her para birimini ayrı bölümde gösterir. PDF de aynı bölümleri gösterir. \
         Yalnız bir para birimini görmek için \"Para birimi\" kutusundan o birimi seçin.",
        "Telefonda her satır bir karttır. Ekstrede artı tutar carinin borcunu artırır, eksi \
         tutar azaltır.",
        "Tahsilat ya da ödeme kaydetmek için \"Tahsilatlar\" ya da \"Ödemeler\" sayfasını açın. \
         Carinin sayfasındaki düğmeler de aynı işi yapar.",
    ],
    related: &[
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
        ("Cariler", "/cariler"),
        ("Hatırlatmalar", "/hatirlatmalar"),
    ],
};

static MONEY_ACCOUNTS: Topic = Topic {
    title: "Kasa ve banka",
    about: "Bu sayfa kasa ve banka hesaplarını, bakiyelerini ve hesaplar arasındaki para \
            hareketlerini gösterir.",
    steps: &[
        "Yeni kasa ya da banka hesabı için \"Yeni hesap\"a basın. Hesabın formu kendi sayfasında \
         açılır.",
        "Bir hesabın hareketlerini görmek için hesabın kartına basın.",
        "Bir hesaba giren parayı kaydetmek için hesabın kartındaki \"Para girişi\" düğmesine \
         basın. Kartın altında her yol için bir düğme açılır.",
        "Para hesaba hangi yoldan girdiyse, o yolun düğmesine basın. Form o hesap seçili açılır.",
        "Bir hesaptan ötekine para aktarmak ya da döviz bozdurmak için \"Virman / bozdurma\"ya \
         basın. Form düğmenin altında açılır.",
        "İşletme sahibi kasadan para aldıysa ya da kasaya para koyduysa, \"Kasaya koy / kasadan \
         al\"a basın.",
        "Bir hesabın adını ya da IBAN'ını değiştirmek için kartındaki kalem simgesine basın.",
        "Yanlış bir virmanı ya da sahip hareketini geri almak için \"Son işlemler\"de \"İptal et\"e \
         basın. Satırın altında bir bölüm açılır.",
        "Bölümdeki \"Neden\" kutusuna iptal nedenini yazın.",
        "Bölümdeki \"İptal et\"e basın.",
        "Yeni açtığınız hesapta şu an para varsa, listenin üstündeki \"Açılış bakiyesini \
         yazın →\" bağlantısına basın. Açılış sayfası açılır.",
    ],
    terms: &[
        (
            "Virman",
            "Aynı para birimindeki iki hesap arasında aktarma.",
        ),
        (
            "Bozdurma",
            "Farklı para birimindeki iki hesap arasında aktarma. Bankanın verdiği tutarı siz \
             yazarsınız. Aradaki fark kur farkı olur.",
        ),
        (
            "Kasaya koy / kasadan al",
            "İşletme sahibinin kendi parasının hareketi. Bu hareket gider ya da gelir değildir.",
        ),
        (
            "Para girişi",
            "Hesaba para girmesinin yollarını açar: \"Açılış bakiyesi gir\", \"Tahsilat gir\", \
             \"Virman / bozdurma\" ve \"Kasaya koy\". Düğmeye yeniden basarsanız, yollar kapanır.",
        ),
        (
            "TL karşılığı",
            "Dövizli hesabın bakiyesinin kayıtlı TL değeri. Dirhem bu değeri bugünkü kurla \
             hesaplamaz.",
        ),
        (
            "Son işlemler",
            "Son virmanlar, bozdurmalar ve sahip hareketleri. Yanlış bir işlemi \"İptal et\" \
             düğmesi geri alır.",
        ),
        (
            "pasif",
            "\"Aktif\" işareti kaldırılmış hesap. Pasif hesabı yeni belgelerde seçemezsiniz.",
        ),
    ],
    notes: &[
        "Dikkat: Bir işlemi iptal etmeden önce doğru satırda olduğunuzu kontrol edin. İptal geri \
         alınamaz.",
        "Virman ve sahip hareketi hemen kesinleşir. Yanlış bir işlemi düzeltmek için işlemi iptal \
         edin. Sonra doğrusunu yeniden kaydedin.",
        "Her hesabın kartında türü, para birimi, IBAN'ı ve bakiyesi yazar.",
        "Kasa eksi bakiye veremez. Bir çıkış kasayı herhangi bir gün eksiye düşürürse, Dirhem o \
         çıkışı kaydetmez. Önce kasaya giren parayı kaydedin: tahsilat, bankadan çekilen para ya \
         da işletme sahibinin koyduğu para. Banka hesabında bu kural yoktur.",
        "Bakiyesi eksi olan kasanın kartında kırmızı bir uyarı çıkar. Uyarıda \"Para girişi\" \
         yolları açıktır: \"Açılış bakiyesi gir\", \"Tahsilat gir\", \"Virman / bozdurma\" ve \
         \"Kasaya koy\". Para kasaya hangi yoldan girdiyse, o düğmeye basın. Siz kasaya giren \
         parayı kaydedince, uyarı kalkar.",
        "\"Tahsilat gir\" düğmesi yeni tahsilat formunu o hesapla açar. Yöntem ve para birimi \
         hesaba göre seçilidir.",
        "Formlardaki \"Para girişi\" bağlantısı bu sayfayı o hesabın yolları açık getirir.",
        "Her hesap tek para birimindedir. Hesabın türünü ve para birimini sonradan \
         değiştiremezsiniz. Her para birimi için ayrı hesap açın.",
        "Hesabı silemezsiniz. Hesap kullanılmayacaksa, formunda \"Aktif\" işaretini kaldırın. \
         Pasif hesap yalnız \"Pasifleri de göster\" işaretliyken listede görünür.",
        "Bu sayfa tahsilat, ödeme ve gider için değildir. Müşteriden gelen parayı \"Tahsilatlar\" \
         sayfasına kaydedin. Tedarikçiye giden parayı \"Ödemeler\" sayfasına kaydedin. Giderleri \
         \"Giderler\" sayfasına kaydedin.",
        "Hesap açmak ve hesabı değiştirmek için rolünüzde \"Kart ekleme ve değiştirme\" izni \
         gerekir. İptal için \"Fatura iptali\" izni gerekir.",
        "\"Açılış bakiyesini yazın →\" bağlantısı ve \"Açılış bakiyesi gir\" düğmesi yalnız \
         \"Firma ayarları\" izni olanlarda görünür.",
    ],
    related: &[
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
        ("Giderler", "/giderler"),
        ("Kurlar", "/kurlar"),
    ],
};

static MONEY_ACCOUNT_FORM: Topic = Topic {
    title: "Kasa/banka hesabı formu",
    about: "Bu sayfada yeni kasa ya da banka hesabı açarsınız. Var olan hesabın adını, IBAN'ını \
            ve \"Aktif\" işaretini de burada değiştirirsiniz.",
    steps: &[
        "\"Tür\" kutusundan banka ya da kasa seçin.",
        "\"Para birimi\"ni seçin.",
        "\"Hesap adı\" kutusuna \"İş Bankası EUR\" ya da \"Kasa TL\" gibi bir ad yazın. Listeler \
         ve hesap seçim kutuları bu adı gösterir.",
        "Banka hesabıysa, isterseniz IBAN'ı yazın.",
        "\"Kaydet\"e basın. Sayfa \"Kasa ve banka\" listesine döner.",
    ],
    terms: &[
        (
            "Aktif",
            "Hesabın kullanımda olduğunu gösterir. İşareti kalkan hesap pasif olur. Pasif hesabı \
             yeni belgelerde seçemezsiniz. Hesabın eski kayıtları ve bakiyesi kalır.",
        ),
        (
            "Muhasebe ayrıntısı",
            "Hesabın hesap planındaki kodunu gösterir. Dirhem bu kodu hesap açılırken kendisi \
             verir. Kod müşavir içindir.",
        ),
        (
            "Geçmiş",
            "Hesabın kartını kimin, ne zaman ve nasıl değiştirdiği.",
        ),
    ],
    notes: &[
        "Dikkat: Kaydetmeden önce \"Tür\" ve \"Para birimi\" seçimini kontrol edin. Hesap \
         açıldıktan sonra ikisini de değiştiremezsiniz.",
        "Her hesap tek para birimindedir. Her para birimi için ayrı hesap açın.",
        "Aynı adla ikinci bir hesap açamazsınız.",
        "Hesap seçim kutusunun altındaki \"hesabı açın\" bağlantısından geldiyseniz, tür ve \
         para birimi hazır gelir.",
        "Hesabı silemezsiniz. Hesap kullanılmayacaksa, \"Aktif\" işaretini kaldırın.",
        "\"Vazgeç\" düğmesi hiçbir şeyi kaydetmeden geri döner.",
        "Bu sayfa için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir.",
    ],
    related: &[
        ("Kasa ve banka", "/kasa-banka"),
        ("Tahsilatlar", "/tahsilat"),
        ("Ödemeler", "/odemeler"),
    ],
};

static ACCOUNT_MOVEMENTS: Topic = Topic {
    title: "Hesap hareketleri",
    about: "Bu sayfa bir kasa ya da banka hesabının dökümünü gösterir: giren para, çıkan para ve \
            her hareketten sonraki bakiye.",
    steps: &[
        "Dönemi seçmek için \"Başlangıç\" ve \"Bitiş\" tarihlerini yazın. Başlangıç boşsa, sayfa \
         bütün hareketleri gösterir.",
        "Bir hareketin kaynağını açmak için hareketin açıklamasına basın. Kaynak tahsilat, masraf \
         fişi ya da virman gibi bir kayıttır.",
        "Banka ekstresiyle karşılaştırmak için \"Bakiye\" sütununa bakın.",
    ],
    terms: &[
        ("Devir", "Başlangıç tarihinden önceki bakiye."),
        ("Kapanış", "Dönem sonundaki bakiye."),
        (
            "TL bakiye",
            "Bakiyenin kayıtlı TL değeri. Bu sütun geniş ekranda görünür.",
        ),
        (
            "Düzenle",
            "Hesabın formunu açar. Formda hesabın adı, IBAN'ı ve \"Aktif\" işareti vardır. Düğme \
             yalnız \"Kart ekleme ve değiştirme\" izni olanlarda görünür.",
        ),
    ],
    notes: &[
        "Bu sayfada kayıt ekleyemez ve kayıt değiştiremezsiniz. Bir hareketi düzeltmek için \
         hareketin kendi kaydını iptal edin.",
        "İptal edilen kayıt iki satırda görünür: kaydın kendisi ve iptal satırı.",
        "Seçilen dönemde hareket yoksa, yalnız devir ve kapanış satırları görünür. \"Süzgeci \
         temizle\" düğmesi tarihleri boşaltır.",
    ],
    related: &[("Kasa ve banka", "/kasa-banka")],
};

// ---------------------------------------------------------------------------------------------
// Raporlar ve ay sonu
// ---------------------------------------------------------------------------------------------

static REPORTS: Topic = Topic {
    title: "Raporlar",
    about: "Satış, kârlılık, nakit, stok ve muhasebe raporları. Raporlar yalnız bilgi gösterir ve \
            hiçbir kaydı değiştirmez.",
    steps: &[
        "Bakmak istediğiniz raporun adına basın. Adın altındaki satır raporun ne gösterdiğini \
         söyler.",
        "Açılan raporda dönemi ve öteki seçenekleri seçin.",
        "Raporu Excel dosyasına indirmek için \"Excel\"e basın.",
        "Raporu yazıcıya göndermek için \"Yazdır\"a basın.",
    ],
    terms: &[
        (
            "Satış",
            "Ciro, cironun müşterilere dağılımı ve en çok satan ürünler.",
        ),
        ("Kârlılık", "Kâr ve zarar, brüt kâr marjı ve giderler."),
        (
            "Kur ve nakit",
            "Kur farkı, nakit akışı, beklenen tahsilatlar, alacak ve borç yaşlandırma.",
        ),
        (
            "Stok",
            "Stok değeri, devir hızı ve uzun süredir satılmayan mallar.",
        ),
        (
            "Muhasebe",
            "Mali müşavire verilen dökümler: mizan, KDV, fatura, alış ve gider listeleri.",
        ),
    ],
    notes: &[
        "Kâr ve maliyet gösteren raporları yalnız \"Maliyet ve kârı görme\" izni olanlar görür.",
        "Raporlar tutarları EUR ile gösterir. Çoğu raporda tutarları TL'ye çevirebilirsiniz. \
         Muhasebe raporları TL'dir.",
    ],
    related: &[
        ("Haftalık özet", "/haftalik-ozet"),
        ("KDV ve dönem kilidi", "/kdv"),
        ("Müşavir paketi", "/musavir-paketi"),
    ],
};

static REPORT: Topic = Topic {
    title: "Rapor",
    about: "Seçtiğiniz raporun tablosu. Bir seçeneği değiştirince tablo kendiliğinden yenilenir.",
    steps: &[
        "Dönem için \"Başlangıç\" ve \"Bitiş\" tarihlerini yazın.",
        "Hazır bir dönem için \"Bu ay\", \"Geçen ay\" ya da \"Bu yıl\" düğmesine basın.",
        "Raporda \"Para birimi\" kutusu varsa, EUR ya da TL seçin.",
        "Raporda \"Kırılım\" kutusu varsa, tablonun neye göre ayrılacağını seçin. Örneğin aya, \
         müşteriye ya da ürüne göre ayırabilirsiniz.",
        "Belirli bir müşteriye, tedarikçiye, ürüne ya da markaya bakmak için süzgeçlerden onu \
         seçin.",
        "\"Gider dağılımı\" raporunda bir tutarın belgelerini görmek için satırın adına basın. \
         \"Gider dökümü\" raporu açılır.",
        "\"Gider dökümü\" raporunda bir belgeyi açmak için açıklamasına basın.",
        "Tabloyu Excel dosyasına indirmek için \"Excel\"e basın.",
        "Tabloyu yazıcıya göndermek için \"Yazdır\"a basın.",
    ],
    terms: &[
        (
            "Gider dökümü",
            "Giderleri belge belge listeler. Toplam, \"Gider dağılımı\" raporundaki tutara \
             eşittir. \"Kategori\" ve \"Hesap\" kutuları listeyi daraltır.",
        ),
        (
            "Kırılım",
            "Tablonun satırlara neye göre ayrıldığı. Örneğin aya, müşteriye, ürüne, markaya ya da \
             belgeye göre.",
        ),
        (
            "Gösterilen müşteri",
            "Müşteri yoğunlaşması raporunda listelenen müşteri sayısı: ilk 5, 10, 20 ya da tümü.",
        ),
        (
            "Sıralama",
            "En çok satan ürünler raporunda sıranın ölçüsü: ciro ya da adet. Gider dökümü \
             raporunda tarih ya da tutar.",
        ),
        (
            "Çıkışsız geçen süre",
            "Ölü stok raporu, bu kadar gündür çıkışı olmayan ürünleri listeler.",
        ),
        (
            "Satılan malın maliyeti",
            "Satışların parti maliyetidir. Stok devir hızı raporu bu tutarı ortalama stok \
             değerine böler.",
        ),
        ("Kırmızı sayılar", "Eksi tutarlar."),
        (
            "Tablonun altındaki notlar",
            "Raporun nasıl hesaplandığını açıklar.",
        ),
    ],
    notes: &[
        "Bazı raporlar tek bir güne göredir. Bu raporlarda tarih aralığı yerine \"Gün\" kutusu \
         vardır.",
        "Bazı raporlarda \"Kırılım\" kutusunun adı başkadır: \"Gösterilen müşteri\", \"Sıralama\" \
         ya da \"Çıkışsız geçen süre\". Kutunun adı neyi seçtirdiğini söyler.",
        "Tablodaki belge ve cari adlarına basabilirsiniz. Ad o kaydı açar.",
        "Açtığınız kayıttan tarayıcının geri düğmesiyle dönün. Rapor aynı dönem ve seçeneklerle \
         açılır.",
        "Telefonda geniş tablo yana kayar. Tablonun üstündeki satır bunu söyler. İlk sütun yerinde \
         kalır. Yaşlandırma raporları telefonda kart olarak dizilir.",
        "Rapor EUR tutarları her işlemin kendi günündeki kurla hesaplar. Rapor bugünkü kurla \
         çevirmez.",
        "Rapor hiçbir kaydı değiştirmez. Seçenekleri istediğiniz kadar deneyebilirsiniz.",
        "\"Bu seçimde kayıt yok.\" yazıyorsa, dönemi genişletin ya da süzgeçleri kaldırın.",
        "Kırmızı \"Rapor hazırlanamadı\" kutusu bir sorunu söyler. Sorun seçeneklerde bir yanlış \
         olabilir, örneğin başlangıçtan önceki bir bitiş tarihi. Sorun bir bağlantı sorunu da \
         olabilir. Bu kutu tablonun boş olduğunu söylemez.",
    ],
    related: &[("Raporlar", "/raporlar")],
};

static WEEKLY: Topic = Topic {
    title: "Haftalık özet",
    about: "Dirhem her pazartesi sabahı geçen haftanın özetini kendiliğinden hazırlar. Özette \
            ciro, tahsilat, vadesi geçen ve bu hafta dolacak alacaklar, SKT uyarıları ve kritik \
            stok vardır. İptaller, bekleyen satışlar, yedek ve disk durumu da özettedir.",
    steps: &[
        "Önceki bir haftanın özetini görmek için \"Geçmiş haftalar\"dan o haftayı seçin. Sayfa \
         ilk açıldığında en son özeti gösterir.",
        "Bir kaydı açmak için kartlardaki fatura numarasına basın.",
        "Özeti bugünkü durumla yeniden hazırlamak için \"Şimdi üret\"e basın.",
    ],
    terms: &[
        (
            "Ciro (KDV hariç)",
            "Geçen hafta kesilen faturaların EUR toplamı. Altında cironun para birimlerine \
             dağılımı yazar.",
        ),
        (
            "Brüt kâr",
            "Bu satırı yalnız \"Maliyet ve kârı görme\" izni olanlar görür.",
        ),
        (
            "Bu hafta vadesi dolacak alacaklar",
            "Bu hafta tahsil edilmesi beklenen faturalar ve vadesi dolan çekler.",
        ),
        (
            "Disk",
            "Yedeklerin, kayıtların ve belge eklerinin durduğu diskin boş yeri. Boş yer %20'nin \
             altına inerse, satır kırmızı olur. Bu durumda geliştiriciye haber verin.",
        ),
    ],
    notes: &[
        "\"Şimdi üret\" yalnız bu haftanın özetini yeniler. Geçmiş haftaları yeniden \
         üretemezsiniz. Düğmeyi yalnız firma ayarları izni olanlar görür.",
        "\"Gösterilecek özet yok.\" yazıyorsa, Dirhem henüz hiç özet hazırlamamıştır. İlk özet \
         pazartesi sabahı kendiliğinden gelir.",
        "Özet hazır olunca ana sayfada bir bant çıkar.",
    ],
    related: &[("Ana sayfa", "/"), ("Raporlar", "/raporlar")],
};

static VAT: Topic = Topic {
    title: "KDV ve dönem kilidi",
    about: "Bu sayfa seçilen dönemin hesaplanan ve indirilecek KDV'sini TL ile gösterir. Dönem \
            kilidi de bu sayfadadır.",
    steps: &[
        "Dönemi seçin. Sayfa geçen ayla açılır. Dirhem'in ilk ayında sayfa bu ayla açılır.",
        "Satışların KDV'si için \"Hesaplanan\" tablosunu kontrol edin.",
        "Alış, ithalat ve masraf fişlerinin KDV'si için \"İndirilecek\" tablosunu kontrol edin.",
        "Alttaki \"Ödenecek KDV\" ya da \"Devreden KDV\" tutarını kontrol edin.",
        "Ayın verileri mali müşavire gittiyse, \"Kilit tarihi\" kutusunu kontrol edin. Kutu geçen \
         ayın son günüyle dolu gelir.",
        "\"Kilitle\"ye basın.",
        "Kilidi açmak gerekirse, \"Kilidi kaldır\"a basın.",
        "Çıkan soruyu onaylayın.",
    ],
    terms: &[
        (
            "Hesaplanan",
            "Kesilen satış faturalarının orana göre KDV'si.",
        ),
        (
            "İndirilecek",
            "Alış, ithalat masrafı ve giderlerde ödenen KDV.",
        ),
        (
            "Dönem kilidi",
            "Kilit, yazılan tarihe ve öncesine yeni kayıt eklenmesini engeller. O dönemdeki \
             belgelerin iptalini de engeller.",
        ),
        (
            "Kilitle",
            "Bugüne ya da daha önceki bir tarihe kilidi hemen koyar. Tarih bugünden sonraysa ya da \
             kilit geriye alınıyorsa, düğme önce sorar. Soru neyin engelleneceğini ya da \
             açılacağını söyler.",
        ),
        (
            "Kilidi kaldır",
            "Yalnız kilit varken görünür. Basınca onay ister. Onaylarsanız kilit açılır ve Dirhem \
             kaldırmayı değişiklik geçmişine yazar.",
        ),
    ],
    notes: &[
        "Dikkat: Kilit tarihini yazmadan önce kontrol edin. Kilit tarihi bugünden sonraysa, bugün \
         dahil o güne kadar fatura kesemezsiniz. Tahsilat, ödeme ve masraf fişi de \
         yazamazsınız.",
        "İptal edilen faturalar dökümde yoktur.",
        "Kilidi yalnız \"Dönem kilidi\" izni olanlar değiştirebilir.",
        "Kilit koymadan önce \"Firma ayarları\"nı kaydedin. Ayarlar kaydedilmediyse, \"Kilitle\" \
         kapalıdır ve nedeni düğmenin altında yazar.",
        "Dönem Dirhem'deki ilk kayıttan önceyse, sayfa sıfır göstermez. O dönemin KDV'si önceki \
         programdadır.",
        "Yıl kapandıktan sonra kilidi o yılın son gününden geriye alamazsınız.",
        "Dökümün Excel dosyası için \"Raporlar\"daki \"KDV listesi\"ni ya da \"Müşavir \
         paketi\"ni açın.",
    ],
    related: &[
        ("Müşavir paketi", "/musavir-paketi"),
        ("Raporlar", "/raporlar"),
        ("Dönem sonu", "/donem-sonu"),
    ],
};

static ACCOUNTANT_PACKAGE: Topic = Topic {
    title: "Müşavir paketi",
    about: "Bir ayın mali müşavire verilecek bütün dökümleri tek Excel dosyasında. Dosyadaki \
            tutarlar TL'dir.",
    steps: &[
        "Ayı seçin. Sayfa geçen ayla açılır. Dirhem'in ilk ayında sayfa bu ayla açılır.",
        "Bir dökümü ekranda görmek isterseniz, \"İçindekiler\"de o dökümün adına basın.",
        "\"Paketi indir (Excel)\"e basın. Dirhem dosyayı hazırlar ve dosya iner.",
        "Dosyayı mali müşavire gönderin.",
        "Paket indikten sonra çıkan kutudaki düğmeye basın. Düğme dönemi ayın son gününe kadar \
         kilitler.",
    ],
    terms: &[
        (
            "İçindekiler",
            "Dosyadaki sayfalar: firma bazında ödemeler, aylık firma durumu, fatura listesi, KDV \
             listesi, alış ve ithalat listesi, gider listesi ve mizan.",
        ),
        (
            "Dönem kilidi önerisi",
            "Yalnız paket indiyse çıkar. Öneri, o aya artık kayıt eklenmemesi içindir. Kilidi \
             \"KDV ve dönem kilidi\" sayfasında kaldırabilirsiniz. Ay henüz bitmediyse, düğme \
             kilitlemeden önce sorar.",
        ),
    ],
    notes: &[
        "Tutarlar defterdeki TL tutarlardır.",
        "Seçilen ay Dirhem'deki ilk kayıttan önceyse, sayfa bunu söyler. O ayın dökümleri önceki \
         programdadır.",
        "Paket inmezse, nedeni düğmenin altındaki kırmızı kutuda yazar. Bu durumda dosya \
         inmemiştir.",
        "Paketi indirmek için \"Maliyet ve kârı görme\" izni gerekir. Kilitlemek için \"Dönem \
         kilidi\" izni gerekir.",
    ],
    related: &[("KDV ve dönem kilidi", "/kdv"), ("Raporlar", "/raporlar")],
};

static PERIOD_END: Topic = Topic {
    title: "Dönem sonu",
    about: "Ay sonunda dövizli bakiyelerin kur değerlemesi ve yıl sonunda yılın kapatılması bu \
            sayfadadır. İkisini de önce ön izlersiniz. Siz onaylamadan Dirhem kayıt yazmaz.",
    steps: &[
        "Bu işlemlerden önce mali müşavirinizle konuşun. Değerlemeye ve değerlemenin kuruna \
         müşavir karar verir.",
        "Kur değerlemesi için \"Değerleme ayı\"nı seçin. Tablo her dövizli bakiyenin ay sonu \
         kuruyla TL değerini gösterir. Tablo defterdeki TL ile farkı da gösterir.",
        "Tablo doğruysa, \"Kesinleştir…\"e basın. Düğmenin altında bir bölüm açılır.",
        "Bölümde ne yazılacağını okuyun.",
        "\"Değerlemeyi yaz\"a basın. Dirhem farkı kur farkı kârına ya da zararına yazar. Ertesi \
         günün tarihiyle ters kaydı da yazar.",
        "Yıl sonu kapanışı için \"Yıl\"ı seçin. Ön izleme kapatılacak gelir ve gider hesaplarını \
         gösterir. Dönem kârını ya da zararını ve yeni yıla devreden bakiyeleri de gösterir.",
        "Her şey doğruysa, \"Yılı kapat…\"a basın. Düğmenin altında bir bölüm açılır.",
        "Bölümde \"Kapanışın geri alınamayacağını anladım.\" kutusunu işaretleyin.",
        "Bölümdeki \"Yılı kapat\"a basın.",
    ],
    terms: &[
        (
            "Kur değerlemesi",
            "Dövizli kasa, banka, cari, çek ve kredi bakiyelerinin TL değerini ay sonu kuruna \
             getirir. Döviz bakiyeleri ve EUR raporları değişmez.",
        ),
        (
            "Ters kayıt",
            "Değerlemeyi ertesi gün geri alan kayıt. Bu sayede sonraki tahsilat ve ödemelerde \
             Dirhem kur farkını faturanın kendi kuruna göre hesaplar.",
        ),
        (
            "Değerlemeyi iptal et",
            "Değerlemeyi ters kayıtla geri alır. Basınca onay ister. Düğme yalnız gün kilitli \
             değilse ve yıl kapanmadıysa çalışır.",
        ),
        (
            "Yılı kapat…",
            "Yılın gelir ve gider hesaplarını kapatır. Dönemi yılın son gününe kadar kilitler. \
             Onay düğmenin altında açılan bölümdedir.",
        ),
        (
            "Kırmızı, sarı ve gri kutular",
            "Kırmızı kutu işlemi engelleyen bir sorunu söyler. Sarı kutu işlemi engellemeyen bir \
             uyarıdır. Gri kutu bilgidir: yapılacak bir şey yoktur. Örneğin değerlenecek dövizli \
             bakiye yoktur.",
        ),
        (
            "Muhasebe ayrıntısı (müşavir için)",
            "Kayıtların hangi hesaplara yazıldığını gösteren satır. Satıra basınca ayrıntı açılır.",
        ),
    ],
    notes: &[
        "Dikkat: Yılı kapatmadan önce ön izlemeyi kontrol edin. Yıl kapanışı geri alınamaz. \
         Kapanan yıla kayıt ekleyemez, o yılın faturasını iptal edemezsiniz. O yılın kilidini de \
         geri alamazsınız.",
        "Yıl sonu için kur değerlemesi gerekiyorsa, değerlemeyi kapanıştan önce yapın.",
        "\"Kesinleştir…\" düğmesine basamıyorsanız, nedeni üstte yazar. Dönem kilitliyse ya da kur \
         eksikse, neden kırmızı kutudadır. Değerlenecek bakiye ya da fark yoksa, neden gri \
         kutudadır.",
        "Yılları sırayla kapatın. Önceki yıl kapanmadan sonraki yılı kapatamazsınız.",
        "Vergi karşılığını mali müşavir ayırır. Dirhem bilanço kapanış ve açılış kayıtlarını \
         yazmaz.",
        "Kapanış, yeni yılın ilk gününe bir devir kaydı da yazar. Dönemin kârı 590'dan 570 \
         Geçmiş Yıllar Kârları'na, zararı 591'den 580 Geçmiş Yıllar Zararları'na geçer.",
        "Bu sayfayı yalnız \"Dönem kilidi\" izni olanlar görür.",
    ],
    related: &[
        ("KDV ve dönem kilidi", "/kdv"),
        ("Kurlar", "/kurlar"),
        ("Müşavir paketi", "/musavir-paketi"),
    ],
};

static FORMS: Topic = Topic {
    title: "Matbu formlar",
    about: "Matbu fatura formlarının numara takibi. Sayfa hangi numaraların kullanıldığını ve \
            hangilerinin açıklanmadan boş kaldığını gösterir.",
    steps: &[
        "Fatura keserken önerilecek numaraya \"Sıradaki matbu no\" bölümünde bakın.",
        "Yeni ofiste formlar 1'den başlamıyorsa, ilk boş formun numarasını \"İlk matbu no\" \
         kutusuna yazın. Sonra \"Kaydet\"e basın.",
        "\"Açıklanmayan boşluklar\"a bakın. Bunlar hiçbir faturada geçmeyen form numaralarıdır. \
         Boşa gittikleri de kayıtlı değildir.",
        "Bozulan, yanlış basılan ya da atılan bir form için numarasına basın. Numarayı \"Form \
         no\" kutusuna da yazabilirsiniz.",
        "\"Neden\" kutusuna nedeni yazın.",
        "\"Boşa çıkar…\"a basın.",
        "Çıkan soruyu onaylayın.",
        "Açıklanmayan boşluk kalmayana kadar bu adımları tekrarlayın.",
    ],
    terms: &[
        (
            "Sıradaki matbu no",
            "Faturayı keserken Dirhem'in önerdiği matbu numaradır. Numara, kullanılan en büyük \
             matbu numaranın bir fazlasıdır. İlk matbu no daha büyükse, Dirhem onu önerir.",
        ),
        (
            "İlk matbu no",
            "Elinizdeki ilk boş formun numarasıdır. Kullanılmış bir numaradan küçük olamaz. Bu \
             kutuyu yalnız \"Firma ayarları\" izni olan kullanıcı görür.",
        ),
        (
            "Açıklanmayan boşluklar",
            "İncelenen aralıktaki numaralardan hiçbir faturada geçmeyenler. Kesilen, iptal edilen \
             ve eski programdan gelen faturaların hiçbirinde bu numaralar yoktur.",
        ),
        (
            "Boşa çıkar…",
            "Form numarasını ve nedeni yazınca basılabilir olur. Basınca numarayı söyleyerek onay \
             ister. Onaylarsanız Dirhem kaydı yazar.",
        ),
        (
            "Boşa giden formlar",
            "Nedeniyle kaydedilmiş, kullanılamayan formlar.",
        ),
        (
            "Tekrar eden numaralar",
            "Eski arşivde birden çok faturada geçen numaralar. Bu liste bilgi içindir.",
        ),
    ],
    notes: &[
        "Dikkat: Onaylamadan önce numarayı kontrol edin. Boşa giden form kaydı geri alınamaz. O \
         numarayla bir daha fatura kesemezsiniz.",
        "Bir numarayı ikinci kez kaydedemezsiniz. Ekranda \"Bu numara zaten boşa çıkarılmış.\" \
         yazar ve ilk neden değişmez.",
        "Kesilmiş bir faturada geçen numarayı boşa çıkaramazsınız. Önce faturayı iptal edin.",
        "Fatura keserken Dirhem sıradaki matbu numarayı buradaki kayıtlara göre önerir.",
    ],
    related: &[
        ("Satış faturaları", "/satis"),
        ("Baskı denemesi", "/baski-denemesi"),
    ],
};

// ---------------------------------------------------------------------------------------------
// Ayarlar
// ---------------------------------------------------------------------------------------------

static SETUP: Topic = Topic {
    title: "Kurulum sihirbazı",
    about: "Sihirbaz yeni kurulan Dirhem'i firmanıza göre ayarlar. Altı adımı vardır: firma, logo, \
            kurallar, fatura numarası, kasa ve banka, son olarak sonraki işler.",
    steps: &[
        "\"Firma\" adımında unvanı ve iletişim bilgilerini yazın. Sonra \"Kaydet ve devam\"a basın.",
        "Logonuz varsa, \"Logo seç\" düğmesine basın. Logonuz yoksa, \"Devam\"a basın.",
        "Kur ve KDV kurallarını mali müşavirinize sorun.",
        "\"Kurallar\" adımında kur türünü ve hangi günün kurunu seçin.",
        "\"Fatura no\" adımında fatura önekini yazın. Dirhem önek olarak unvanın baş harflerini önerir.",
        "Elinizdeki ilk boş matbu formun numarasını yazın.",
        "\"Kasa, banka\" adımında açılacak kasaları işaretleyin.",
        "Banka hesabını açmak için hesabın adını, para birimini ve IBAN'ı yazın.",
        "Son adımda sonraki işlerin listesine bakın.",
    ],
    terms: &[
        (
            "Adım çubuğu",
            "Sayfanın üstündeki numaralı düğmelerdir. Bir numaraya basarsanız, o adım açılır. \
             Bitmiş adımda ✓ işareti görünür.",
        ),
        (
            "Kaydet ve devam",
            "Adımı kaydeder ve sonraki adımı açar. Dirhem her adımı ayrı kaydeder.",
        ),
        (
            "Fatura öneki",
            "Satış faturası numarasının başıdır. Önek KM ise, numara KM-2026-00001 olur.",
        ),
        (
            "İlk boş matbu formun numarası",
            "Elinizdeki matbu formların en küçük numarasıdır. Dirhem faturayı keserken bu \
             numarayı önerir.",
        ),
    ],
    notes: &[
        "Dikkat: Kuralları kesin bilmiyorsanız, önerilen değerlerle devam edin. Bütün ayarları \
         sonra \"Firma ayarları\" sayfasında değiştirebilirsiniz.",
        "Önce firma bilgilerini kaydedin. Unvan girilmeden kurallar ve fatura numarası \
         kaydedilmez.",
        "Sihirbazı yarıda bırakırsanız, kaydedilen adımlar kalır. Sihirbaz ana sayfadaki \
         \"Kuruluş adımları\" kartından ya da \"Firma ayarları\" sayfasından yeniden açılır.",
        "Eski programınızda bu yıl fatura kestiyseniz, son numarayı \"Açılış\" sayfasında \
         devralın.",
        "Kasa ya da banka hesabı zaten açıldıysa, adım yalnız hesapların listesini gösterir.",
    ],
    related: &[
        ("Firma ayarları", "/ayarlar"),
        ("Açılış", "/acilis"),
        ("Kasa ve banka", "/kasa-banka"),
        ("Kullanıcılar", "/kullanicilar"),
    ],
};

static E_INVOICE: Topic = Topic {
    title: "e-Fatura",
    about: "Dirhem satış faturasını Maliye'nin e-Fatura sistemine kesebilir. Bu sayfada Maliye \
            hesabını yazarsınız ve e-Fatura kesmeyi açarsınız. Matbu form kullanılmaya devam \
            eder.",
    steps: &[
        "Vergi Dairesi'nden e-Fatura hesabı isteyin. Dirhem için ayrı bir kullanıcı isteyin.",
        "\"Gerçek ortam\" bölümüne kullanıcı adını ve parolayı yazın.",
        "\"Hesabı kaydet\"e basın.",
        "\"Bağlantıyı dene\"ye basın. Dirhem firma bilgisini, şubeleri ve pul bakiyesini okur.",
        "Şubeyi seçin. Dirhem için ayrı bir şube yoksa, \"Yeni şube aç\"a basın.",
        "KDV kodunu ve adedin birim kodunu kontrol edin.",
        "\"Hesap henüz hazır değil\" kutusu varsa, kutudaki eksikleri giderin.",
        "\"e-Fatura kesmeyi aç\"a basın. Artık \"Faturayı kes\" bölümünde e-Fatura seçeneği vardır.",
        "Önce denemek istiyorsanız, \"Test ortamı\" hesabını yazın. Sonra \"Deneme faturası gönder\"e \
         basın.",
    ],
    terms: &[
        (
            "Gerçek ortam",
            "Maliye'nin resmî sistemi. Bu hesapla kesilen fatura resmîdir.",
        ),
        (
            "Test ortamı",
            "Maliye'nin deneme sistemi. Buraya giden fatura resmî değildir ve pul harcamaz.",
        ),
        (
            "Şube",
            "Fatura numarasında yazan kod. Maliye her şube için numaraları sırayla ister.",
        ),
        (
            "Pul",
            "Maliye her e-Fatura için hesaptaki puldan düşer. Pul biterse e-Fatura kesilemez. \
             Pulu Maliye'nin sitesinden alın.",
        ),
        (
            "Deneme faturası",
            "Seçilen faturanın kopyası. Test ortamına gider. Stok, cari hesap ve fatura \
             numaraları değişmez.",
        ),
    ],
    notes: &[
        "Dikkat: Dirhem'in şubesinden Maliye'nin sitesinde elle fatura kesmeyin. Elle kesilen \
         fatura sıradaki numarayı kullanır.",
        "Parola şifreli saklanır. Dirhem parolayı göstermez ve yedeğe açık yazmaz.",
        "Yedek başka bir cihaza yüklenirse, parolayı bu sayfaya yeniden yazın.",
        "Pul azalınca ana sayfada uyarı çıkar.",
        "Hesabı silerseniz, kesilmiş e-Faturalar kalır. Dirhem onları Maliye'de iptal edemez.",
        "Bu sayfa için rolünüzde \"Firma ayarları\" izni gerekir.",
    ],
    related: &[
        ("Firma ayarları", "/ayarlar"),
        ("Satış faturaları", "/satis"),
        ("Cariler", "/cariler"),
    ],
};

static SETTINGS: Topic = Topic {
    title: "Firma ayarları",
    about: "Firmanın bilgileri ve Dirhem'in genel kuralları bu sayfadadır: kur, uyarı eşikleri, \
            fatura kalem sınırı ve vade hatırlatmaları.",
    steps: &[
        "\"Firma\" bölümünde unvanı, vergi bilgilerini, telefonu, adresi ve e-postayı yazın. Bu \
         bilgiler teklif, ekstre ve fatura çıktılarının başlığında görünür.",
        "Menüde kısa bir ad görmek için \"Kısa ad\" kutusuna yazın.",
        "Logo eklemek için \"Logo seç\" düğmesine basın. Dirhem logoyu hemen kaydeder.",
        "\"Fatura numarası\" bölümünde \"Fatura öneki\"ni yazın.",
        "Kur kuralını mali müşavirinize sorun.",
        "\"Kur\" bölümünde \"Kur türü\"nü ve \"Hangi günün kuru\"nu seçin. Kur türü alış ya da \
         satış kurudur.",
        "\"Uyarılar ve fatura\" bölümünde SKT uyarı eşiklerini ve matbu forma sığan kalem sayısını \
         yazın.",
        "\"Vade hatırlatmaları\" bölümünde hatırlatmanın kaç gün kala başlayacağını ve kaç günde \
         bir yineleneceğini yazın.",
        "\"Kaydet\"e basın. Bu tek düğme bütün bölümleri kaydeder. Telefonda düğme ekranın \
         altında durur.",
    ],
    terms: &[
        (
            "Kısa ad",
            "Menüde, giriş ekranında ve sekme başlığında görünen addır. Kutu boşsa unvan görünür.",
        ),
        (
            "Logo",
            "Teklifin, ekstrenin ve fatura suretinin başında, menüde ve giriş ekranında görünür. \
             Logo yoksa, çıktılarda Dirhem'in logosu görünür. Matbu faturaya logo basılmaz.",
        ),
        (
            "Fatura öneki",
            "Satış faturası numarasının başıdır. Önek KM ise, numara KM-2026-00001 olur. Bu yıl \
             fatura kesildiyse, önek yıl içinde değişmez.",
        ),
        (
            "SKT uyarı eşikleri (gün)",
            "Son kullanma tarihine kaç gün kala uyarı çıkacağını söyler. Birden çok sayıyı \
             virgülle ayırın, örneğin 180, 90.",
        ),
        (
            "Faturada en çok kalem",
            "Bir matbu forma sığan satır sayısı. Fatura bu sayıdan çok satır alamaz.",
        ),
        (
            "İthalatta ödenen KDV indirilir",
            "İşaret yoksa, ithalatta ödenen KDV malın maliyetine eklenir. Bu işareti mali \
             müşavirinize sorun.",
        ),
        (
            "Dönem kilidi",
            "Bu sayfa dönem kilidini yalnız gösterir. Kilidi \"KDV ve dönem kilidi\" sayfasında \
             değiştirin.",
        ),
        (
            "Vadesi geçince kaç günde bir",
            "Dirhem vadesi geçen alacağı bu aralıkla yeniden hatırlatır. 0 yazarsanız, alacak \
             yeniden hatırlatılmaz.",
        ),
    ],
    notes: &[
        "Kur kuralı değişirse, kesilmiş belgelerin kuru değişmez.",
        "Hatırlatma kuralı değişirse, \"Hatırlatıldı\" ya da \"Ertele\" ile önceden kaydedilen \
         günler değişmez.",
        "Ayarları yalnız \"Firma ayarları\" izni olan kullanıcı değiştirebilir. Öteki kullanıcılar \
         ayarları yalnız görür. Onlar için alanlar kapalıdır ve \"Kaydet\" düğmesi yoktur. \
         Sayfanın başı bunun nedenini yazar.",
        "Her alanın altındaki gri satır, alanın ne işe yaradığını söyler.",
        "Kaydetmeden başka bir sayfaya geçerseniz, Dirhem önce sorar.",
        "Logo \"Kaydet\" düğmesini beklemez. Dirhem logoyu seçildiği anda kaydeder.",
    ],
    related: &[
        ("Kurulum sihirbazı", "/kurulum"),
        ("Kurlar", "/kurlar"),
        ("Hatırlatmalar", "/hatirlatmalar"),
        ("KDV ve dönem kilidi", "/kdv"),
        ("Baskı denemesi", "/baski-denemesi"),
    ],
};

static USERS: Topic = Topic {
    title: "Kullanıcılar",
    about: "Bu sayfada Dirhem'e giren kişileri yönetirsiniz. Kullanıcı açar, parolasını verir ve \
            rolünü seçersiniz. İşten ayrılan kişiyi pasife alırsınız.",
    steps: &[
        "Yeni kullanıcı için \"Yeni kullanıcı\"ya basın. Kullanıcı kartı kendi sayfasında açılır.",
        "Görünen adı, kullanıcı adını ve parolayı yazın.",
        "Rolü seçin.",
        "\"Kaydet\"e basın.",
        "Parolayı kullanıcıya siz iletin.",
        "Bir kullanıcıyı değiştirmek için kartına basın. Kart kendi sayfasında açılır.",
        "Kullanıcı parolasını unuttuysa, kartına basın. \"Yeni parola\" alanına yeni parolayı \
         yazın. \"Kaydet\"e basın.",
        "Kişi işten ayrıldıysa, kartına basın. \"Aktif\" işaretini kaldırın. \"Kaydet\"e basın. \
         Kişi erişimini hemen yitirir.",
    ],
    terms: &[
        (
            "Kullanıcı kartı",
            "Görünen adı, kullanıcı adını, rolü ve son görülme zamanını gösterir. Kartın her yerine \
             basabilirsiniz.",
        ),
        (
            "Rol",
            "Kullanıcının yapabileceği işleri belirler. Rollerin izinleri \"Roller ve izinler\" \
             sayfasındadır.",
        ),
        ("pasif", "Giriş yapamayan kullanıcı. Kartı soluk görünür."),
        (
            "kilitli",
            "Art arda yanlış parola hesabı geçici olarak kilitler. Süre dolunca kilit kendiliğinden \
             açılır. Yeni parola verirseniz, kilit hemen açılır.",
        ),
        (
            "son görülme",
            "Kullanıcının Dirhem'i en son kullandığı zaman. Kullanıcı hiç girmediyse, \"hiç giriş \
             yapmadı\" yazar.",
        ),
    ],
    notes: &[
        "Parola en az 10 karakter olmalıdır.",
        "Kullanıcı kendi parolasını değiştiremez. Parolayı, kullanıcıları yönetebilen biri verir.",
        "Yeni parola verirseniz, kullanıcının açık oturumları kapanır.",
        "5 kez üst üste yanlış parola hesabı 15 dakika kilitler.",
        "Kullanıcıyı silemezsiniz. Kullanıcının yaptığı işlemlerin kaydı durur.",
        "Kendi hesabınızı pasife alamazsınız. Kullanıcıları yönetebilen en az 1 aktif kullanıcı \
         her zaman kalır.",
    ],
    related: &[
        ("Roller ve izinler", "/roller"),
        ("Değişiklik geçmişi", "/gecmis"),
    ],
};

static USER_FORM: Topic = Topic {
    title: "Kullanıcı kartı",
    about: "Kullanıcının adı, kullanıcı adı, rolü ve parolası bu sayfadadır. Bu sayfada yeni \
            kullanıcı açar ya da var olan kullanıcıyı düzenlersiniz.",
    steps: &[
        "\"Görünen ad\"ı yazın.",
        "\"Kullanıcı adı\"nı yazın. Kullanıcı girişte bu adı yazar.",
        "\"Rol\"ü seçin. Kullanıcının yapabildikleri, rolünün izinlerinden gelir.",
        "Parolayı yazın. Parola en az 10 karakterdir.",
        "Parolayı kullanıcıya siz iletin.",
        "\"Kaydet\"e basın. Kullanıcı listesi açılır.",
    ],
    terms: &[
        ("Görünen ad", "Ekranda ve değişiklik geçmişinde görünen ad."),
        (
            "Kullanıcı adı",
            "Girişte yazılan ad. 3 ile 32 karakter arasıdır. Adı küçük harf, rakam, nokta, tire ve alt çizgiyle yazın. Türkçe harf yazmayın.",
        ),
        (
            "Parola / Yeni parola",
            "Parolayı yalnız bu sayfada verebilirsiniz. Düzenlerken alanı boş bırakırsanız, parola \
             değişmez. Alana yazarsanız, parola değişir. Kilit de açılır ve kullanıcının açık \
             oturumları kapanır.",
        ),
        (
            "Aktif",
            "Bu işaret yalnız düzenlerken görünür. İşareti kaldırırsanız, kullanıcı pasif olur. \
             Pasif kullanıcı giriş yapamaz. Açık oturumları hemen kapanır.",
        ),
        (
            "Sarı kilit uyarısı",
            "Hesap art arda yanlış parola yüzünden kilitliyse görünür. Yeni parola verirseniz, kilit \
             hemen açılır.",
        ),
    ],
    notes: &[
        "Kullanıcı kendi parolasını değiştiremez. Parolayı, kullanıcıları yönetebilen biri bu \
         sayfada verir.",
        "Kullanıcı adı başka bir kullanıcıda varsa, Dirhem kaydetmez. Nedeni alanın altında yazar.",
        "Kendi hesabınızı pasife alamazsınız. Kullanıcıları yönetebilen en az 1 aktif kullanıcı \
         her zaman kalır.",
        "Kullanıcıyı silemezsiniz. Kullanıcının yaptığı işlemlerin kaydı durur.",
        "\"Vazgeç\" düğmesi hiçbir şeyi değiştirmez ve kullanıcı listesine döner.",
        "Her kullanıcı satış faturası, teklif, tahsilat, ödeme, masraf fişi ve kasa hareketi \
         girebilir. Bu işler için izin gerekmez. Sayfanın başındaki mavi kutu bunu söyler.",
    ],
    related: &[
        ("Kullanıcılar", "/kullanicilar"),
        ("Roller ve izinler", "/roller"),
    ],
};

static ROLES: Topic = Topic {
    title: "Roller ve izinler",
    about: "Her rol bir izin kümesidir. Kullanıcının yapabildikleri, rolünün izinlerinden gelir.",
    steps: &[
        "Değiştirmek istediğiniz rolün kartında izinleri işaretleyin ya da işaretlerini kaldırın.",
        "Aynı kartın altındaki \"Kaydet\"e basın. Her kart yalnız kendi rolünü kaydeder.",
        "Yeni rol için \"Yeni rol\"e basın. Yeni bir kart açılır.",
        "Yeni kartta \"Rol adı\"nı yazın.",
        "Yeni rolün izinlerini işaretleyin.",
        "Yeni kartın altındaki \"Kaydet\"e basın.",
        "Rolü kullanıcıya \"Kullanıcılar\" sayfasında verin.",
    ],
    terms: &[
        (
            "Kart ekleme ve değiştirme",
            "Bu izinle ürün, cari, kasa ve banka ile demirbaş kartlarını açar ve değiştirirsiniz. \
             Anlaşmalı fiyatları da değiştirirsiniz.",
        ),
        (
            "Maliyet ve kârı görme",
            "Bu izinle parti maliyetlerini, kâr raporlarını, kredileri ve müşavir paketini \
             görürsünüz.",
        ),
        (
            "Fatura iptali",
            "Bu izinle kesinleşmiş bütün kayıtları iptal eder ve geri alırsınız: fatura, tahsilat, \
             masraf fişi, çek ve teslim.",
        ),
        (
            "Stokta olmayan malı satma izni",
            "Bu izinle stoğu yetmeyen satırı onaylarsınız. Satır \"stoğu bekleyen satış\" olur.",
        ),
        (
            "Dönem kilidi",
            "Bu izinle dönemi kilitler ve \"Dönem sonu\" işlemlerini yaparsınız.",
        ),
        (
            "Firma ayarları",
            "Bu izinle ayarları, gider kategorilerini ve baskı düzenini değiştirirsiniz. Açılış \
             sayfasını da kullanırsınız.",
        ),
        (
            "hazır rol",
            "Dirhem'le gelen \"Yönetici\" ve \"Çalışan\" rolleri. Adlarını değiştiremezsiniz. \
             İzinlerini değiştirebilirsiniz.",
        ),
        (
            "aktif kullanıcı",
            "Rol adının yanındaki sayı. Bu sayı, o rolde giriş yapabilen kullanıcıların sayısıdır.",
        ),
    ],
    notes: &[
        "Dikkat: Sayfadan çıkmadan önce her kartı kendi \"Kaydet\" düğmesiyle kaydedin. Sayfadan \
         çıkarsanız, kaydedilmemiş işaretler kaybolur.",
        "Kaydettiğiniz değişiklik hemen geçerli olur. Kullanıcının yeniden giriş yapması gerekmez.",
        "Bir kartı kaydetmek, öteki kartlardaki kaydedilmemiş işaretleri silmez. Değişen ama \
         kaydedilmemiş kartta \"Kaydedilmemiş değişiklik var.\" yazar.",
        "Listeleri görmek için izin gerekmez. Rolde hiçbir izin işaretli olmasa da, her kullanıcı \
         satış faturası, teklif, tahsilat, ödeme, çek, masraf fişi, virman ve kasa hareketi \
         girebilir. Alış, ithalat, sayım ve stok işlemleri de izin istemez.",
        "İzinler iptal, kart, maliyet ve kâr, kur, dönem kilidi, personel, ayar ve kullanıcı \
         işleri içindir.",
        "Rolü silemezsiniz.",
    ],
    related: &[("Kullanıcılar", "/kullanicilar")],
};

static AUDIT: Topic = Topic {
    title: "Değişiklik geçmişi",
    about: "Bu sayfa Dirhem'de kimin, ne zaman, neyi değiştirdiğini gösterir. Bu kayıtları kimse \
            silemez ve değiştiremez.",
    steps: &[
        "Üstteki süzgeçlerde kullanıcıyı, kayıt türünü, işlemi ve tarih aralığını seçin. Liste \
         daralır.",
        "Değişen kaydı açmak için kaydın özetine basın.",
        "Daha eski kayıtları görmek için alttaki \"Daha eski kayıtlar\"a basın.",
    ],
    terms: &[
        (
            "Neden",
            "İptal gibi işlemlerde kullanıcının yazdığı açıklama.",
        ),
        (
            "Sistem",
            "Bu işlemi bir kullanıcı değil, Dirhem kendiliğinden yaptı.",
        ),
    ],
    notes: &[
        "Her kayıt tarihi, kullanıcıyı, özeti ve değişen alanları gösterir. Değişen alan, eski ve \
         yeni değeriyle yazar: eski → yeni.",
        "Bir kartın ya da belgenin geçmişini, o kaydın altındaki \"Geçmiş\" kutusunda da \
         görebilirsiniz.",
        "Sayfada \"Bu süzgeçlere uyan kayıt yok.\" yazıyorsa, \"Süzgeci temizle\"ye basın. Bu \
         düğme bütün süzgeçleri kaldırır.",
        "Dirhem parolaları geçmişe yazmaz. Parola değişikliği yalnız \"Parola sıfırlama\" diye \
         görünür.",
        "Bu sayfayı yalnız \"Değişiklik geçmişini görme\" izni olanlar görür.",
    ],
    related: &[("Kullanıcılar", "/kullanicilar")],
};

static TRANSFER: Topic = Topic {
    title: "Aktarım",
    about: "Bu sayfa eski programdaki veriyi tek bir Excel dosyasıyla Dirhem'e taşır. Dosyada \
            kartlar, açılış bakiyeleri, açık kalemler, stok ve geçmiş belgeler vardır. Dirhem \
            dosyayı denetler ve hataları sayfa, satır ve sütunla gösterir.",
    steps: &[
        "\"Boş şablonu indir\"e basın. Tarayıcı Excel dosyasını kaydeder.",
        "Dosyayı Excel'de açın. Önce \"Açıklama\" sayfasını okuyun.",
        "Bilgi sayfasına geçiş gününü yazın.",
        "Eski programdaki veriyi sayfalara yazın. Boş bıraktığınız sayfa atlanır.",
        "\"Dosya seç\"e basın. Sonra doldurduğunuz dosyayı seçin.",
        "Hata çoksa, \"Hataları dosyada işaretle\"ye basın. Tarayıcı hataları işaretli dosyayı \
         kaydeder.",
        "\"Hatalar\" listesindeki her hatayı dosyada düzeltin. Sonra dosyayı yeniden seçin.",
        "\"Yazılacaklar\" tablosunu ve \"Uyarılar\" listesini kontrol edin.",
        "\"Aktar…\"a basın. Sonra onay penceresinde \"Aktar\"a basın.",
    ],
    terms: &[
        (
            "Boş şablonu indir",
            "Dirhem'in aktarım dosyasını boş olarak verir. Her sayfa bir kayıt türüdür.",
        ),
        (
            "Örnek dosyayı indir",
            "Sahte bir firmanın verisiyle dolu dosyayı verir. Bir sayfanın nasıl doldurulduğunu \
             görmek için açın.",
        ),
        (
            "Dosya seç",
            "Dirhem dosyayı okur, denetler ve ne yazılacağını gösterir. Dosya seçmek hiçbir şey \
             yazmaz. Yalnız \"Aktar…\" yazar.",
        ),
        (
            "Hatalar",
            "Dosyada hata varken hiçbir şey yazılmaz. Her hatanın yeri sayfa, satır ve sütundur. \
             Altındaki cümle ne yapılacağını söyler.",
        ),
        (
            "Yeni / Değişen / Aynı / Yazılmayan",
            "Yeni kayıt Dirhem'de yoktu. Değişen kayıt Dirhem'de vardı ve dosyadaki değer onun \
             yerine yazılır. Aynı kayıt değişmez. Yazılmayan kaydın nedeni \"Uyarılar\" \
             listesindedir.",
        ),
        (
            "Değişen alanlar",
            "Dirhem'de var olan kayıtların değişecek alanları. Eski değer okun solunda, yeni değer \
             sağındadır.",
        ),
        (
            "Kontrol",
            "Dosyanın Kontrol sayfasındaki toplamları Dirhem'in yazdığı toplamlarla karşılaştırır. \
             Tutmayan satırın farkı \"Uyarılar\" listesindedir.",
        ),
        (
            "Uyarılar",
            "Uyarı aktarımı durdurmaz. Kaydın doğru olduğunu kontrol edin.",
        ),
        (
            "Hataları dosyada işaretle",
            "Seçtiğiniz dosyayı geri verir. Hatalı hücre kırmızı, uyarı sarıdır. Hücrenin notu ne \
             yapılacağını söyler. İlk sayfa bütün sorunların listesidir.",
        ),
        (
            "Tüm verimi indir",
            "Dirhem'deki veriyi aktarım dosyasının biçiminde verir. Geçiş günü yarındır. Dosya \
             yalnız boş bir Dirhem kurulumuna yüklenir.",
        ),
        (
            "Sonraki işler",
            "Aktarımdan sonra görünür. Açılış kayıtlarını kontrol edin, deneme baskısı alın ve ilk \
             faturayı kesin.",
        ),
    ],
    notes: &[
        "Dikkat: İşaretli dosyada renkler, formüller ve açılır listeler kaybolur. Asıl dosyanızı \
         saklayın.",
        "Aynı dosyayı yeniden seçerseniz kayıtlar ikinci kez eklenmez. Düzelttiğiniz dosya \
         yalnız farkı yazar.",
        "Dosyadaki boş hücre Dirhem'deki değeri silmez.",
        "Geçmiş satışlar ve geçmiş giderler kendi tarihleriyle kâr ve zarar raporuna girer. \
         Kasa, banka, cari ve stok bakiyeleri bunlarla değişmez.",
        "Geçmiş satışlar yalnız Bilgi sayfasında \"Geçmiş satışlar deftere\" satırına \"evet\" \
         yazılırsa deftere girer.",
        "Bakiyeler, açık kalemler, stok, çekler, krediler ve diğer bakiyeler geçiş günü tarihli \
         açılış kayıtlarıdır. Çekler Çekler sayfasında, krediler Krediler sayfasında görünür.",
        "Düzelttiğiniz dosya bir açılışı değiştirirse, Dirhem eski açılışı ters kayıtla geri alır \
         ve yenisini yazar.",
        "Açık kaleme tahsilat girildiyse, partiden mal çıktıysa, çek tahsil edildiyse ya da \
         krediye ödeme girildiyse, o sayfanın açılışı değişmez. Düzeltmeyi Dirhem'de yapın.",
        "Başlığı * ile biten sütun zorunludur. Başlığın notu sütunu anlatır.",
        "Sayfa ve sütun adlarını değiştirmeyin. Sütunların sırası serbesttir.",
        "Sayfalar birbirine kodla bağlanır. Açık kalemler sayfası cariyi cari koduyla ya da \
         unvanıyla söyler. Stok sayfası ürünü ürün koduyla söyler.",
        "Tarihi gg.aa.yyyy biçiminde yazın. Ondalık için virgül kullanın. Örnek: 1.250,50.",
        "Geçmiş tarihlerin kurları Dirhem'de yoksa, kurları Kurlar sayfasına yazın.",
        "Bu sayfayı yalnız \"Firma ayarları\" izni olanlar kullanabilir.",
    ],
    related: &[
        ("Açılış (geçiş günü)", "/acilis"),
        ("Eski programdan aktarım", "/eski-program"),
        ("Kurlar", "/kurlar"),
    ],
};

static OLD_PROGRAM: Topic = Topic {
    title: "Eski programdan aktarım",
    about: "Bu sihirbaz eski programın yedeğini Dirhem'e aktarır. Sonra açılışı adım adım yazar. \
            Ürünler, cariler, eski faturalar, banka hesapları, demirbaşlar, maaşlar, primler ve \
            giderler yedekten gelir.",
    steps: &[
        "Eski programdan yedeği alın. Dosyanın adı \".dump\" ile biter.",
        "Birinci adımda \"Dosya seç\"e basın. Sonra yedek dosyasını seçin. Dirhem dosyayı okur \
         ve ikinci adımı açar.",
        "İkinci adımda \"Yazılacaklar\" tablosunu ve \"Kontrol edin\" listesini okuyun.",
        "Rakamlar doğruysa, \"Aktar…\"a basın. Sonra onay penceresinde \"Aktar\"a basın.",
        "\"İleri\"ye basın. Üçüncü adım kasa ve banka bakiyelerini gösterir.",
        "Her hesabın geçiş günü akşamındaki bakiyesini yazın. Sonra \"Bakiyeleri aç…\"a basın.",
        "Dördüncü adımda ödenmemiş faturaları kontrol edin. Kutu yedekten dolar. Sonra \"Kalemleri \
         aç…\"a basın.",
        "Beşinci adımda stok satırlarını sayımla karşılaştırın. Kutu yedekten dolar.",
        "\"Dağıtımı göster\"e basın. Sonra \"Açılış stoğunu gir…\"e basın.",
        "Yapmayacağınız adımda \"Bu adımı atla\"ya basın.",
        "Bir adıma dönmek için \"Geri\"ye ya da üstteki adım numarasına basın.",
        "\"Kontrol edin\" listesindeki her kaydı bağlantının açtığı sayfada düzeltin.",
    ],
    terms: &[
        (
            "Adım numaraları",
            "Sayfanın üstündeki altı numaradır. Yapılan adımda ✓ vardır. Bir numaraya basınca o \
             adım açılır.",
        ),
        (
            "Dosya seç",
            "Dirhem dosyayı okur ve ne yazılacağını gösterir. Dosya seçmek hiçbir şey yazmaz. \
             Yalnız \"Aktar…\" yazar.",
        ),
        (
            "Yeni / Tamamlanan / Değişmeyen / Aktarılmayan",
            "Yeni kayıt Dirhem'de yoktu. Tamamlanan kaydın boş alanları dolar. Değişmeyen kayıt \
             zaten aynıdır. Aktarılmayan kaydın nedeni \"Kontrol edin\" ya da \"Bilgi\" listesindedir.",
        ),
        (
            "Açılış önerisi",
            "Ödenmemiş faturalar, ödenmemiş alışlar ve stoktaki partiler. Dirhem bunları yedekten \
             hesaplar. Dördüncü ve beşinci adımın kutuları bu öneriyle dolar.",
        ),
        (
            "Kontrol edin",
            "Eski programdaki eksik ya da tutarsız kayıtlar. Her satırın sonundaki bağlantı \
             düzeltme sayfasını açar.",
        ),
        (
            "Bu adımı atla",
            "Adım yapılmadıysa \"İleri\" yerine bu düğme çıkar. Düğme hiçbir şey yazmaz. Adımı \
             sonra yapabilirsiniz.",
        ),
        (
            "Bir açılış daha gir",
            "Adım yapıldıysa kutunun formu kapanır. Bu düğme formu yeniden açar. Düğmeyi yalnız \
             eksik kalan kayıtlar için kullanın.",
        ),
    ],
    notes: &[
        "Dikkat: Yedeği geçiş günü alın. Eski programa sonradan girilen kayıt Dirhem'e gelmez.",
        "Dikkat: Her açılış adımını bir kez yapın. Açılış kayıtlarını geri alamaz ve iptal \
         edemezsiniz.",
        "Aktarım, Dirhem'e girdiğiniz satış, alış, tahsilat ve ödemeleri değiştirmez.",
        "Aynı yedeği ya da daha yeni bir yedeği yeniden yükleyebilirsiniz. Dirhem var olan kaydı \
         ikinci kez eklemez. Var olan kartın yalnız boş alanlarını doldurur.",
        "Yeni bir yedeği aktarınca, yazılmamış açılış kutuları o yedekle yeniden dolar. Aynı yedeği \
         yeniden aktarmak kutudaki düzeltmeleri silmez.",
        "Sihirbaz açılınca yapılmamış ilk adıma gider.",
        "Eski program kasa bakiyesi tutmaz. Bu yüzden aktarım kasa hesabı açmaz. Kasa hesabını \
         \"Kasa ve banka\" sayfasında açın.",
        "Eski satışlar, maaşlar, sigorta ve ihtiyat sandığı primleri ve giderler eski tarihleriyle \
         deftere girer. Karşı hesap 500 Sermaye hesabıdır. Kasa, banka, cari, stok ve personel \
         bakiyeleri değişmez.",
        "Eski satışlarda satılan malın maliyeti tahminidir. Dirhem maliyeti satışın bir yüzdesi \
         olarak yazar. Yüzde \"Bilgi\" listesinde yazar. Hizmet satışının maliyeti yoktur.",
        "Eski programda sonradan iptal edilen faturanın kaydını Dirhem yeni yedekle geri alır.",
        "Geçiş günü ve sonrasındaki maaş, prim ve giderler aktarılmaz. Bunları Dirhem'de girin. \
         Eski programda ödenmemiş maaş ve primler de aktarılmaz.",
        "Dirhem tahsilat ve ödeme geçmişini ve alış belgelerini aktarmaz. Ödenmemiş fatura ve \
         alışlar açılış önerisine girer.",
        "Eski faturaların kalem fiyatları da gelir. Fatura keserken fiyat önerisi müşterinin eski \
         fiyatını gösterir.",
        "Eski programda tedarikçi ödemeleri eksik olabilir. Borçları tedarikçinin ekstresiyle \
         karşılaştırın.",
        "Bu sayfayı yalnız \"Firma ayarları\" izni olanlar kullanabilir.",
    ],
    related: &[
        ("Açılış (geçiş günü)", "/acilis"),
        ("Kasa ve banka", "/kasa-banka"),
        ("Eski faturalar", "/eski-faturalar"),
        ("Ürünler", "/urunler"),
        ("Cariler", "/cariler"),
    ],
};

static OPENING_ITEM: Topic = Topic {
    title: "Açılış kalemi",
    about: "Bu sayfa geçiş gününde devralınan bir açık alacağı ya da borcu gösterir. Kalem \
            yanlışsa, bu sayfada düzeltirsiniz ya da silersiniz.",
    steps: &[
        "Kalemin carisini, türünü ve açık tutarını üstteki kutuda kontrol edin.",
        "Para birimi yanlışsa, \"Para birimi\" kutusundan doğrusunu seçin.",
        "Tutar yanlışsa, \"Tutar\" kutusuna doğru tutarı yazın.",
        "Belge numarası, belge tarihi ya da vade yanlışsa, doğrusunu yazın.",
        "\"Kaydet\"e basın. Carinin sayfası açılır ve hesap kutuları yeni bakiyeyi gösterir.",
        "Kalem hiç olmamalıysa, \"Kalemi sil\"e basın. Dirhem önce onay ister.",
    ],
    terms: &[
        (
            "Tür",
            "\"Alacağımız\" yazıyorsa, cari bize borçludur. \"Borcumuz\" yazıyorsa, biz cariye \
             borçluyuz.",
        ),
        (
            "Açık tutar",
            "Kalemin henüz kapanmamış kısmıdır. Tahsilat ya da ödeme bu tutarı düşürür.",
        ),
        (
            "Açılış günü",
            "Geçiş günüdür. Dirhem kalemi bu günün kuruyla değerler.",
        ),
        (
            "Bu kalemi kapatan kayıtlar",
            "Kaleme eşlenen tahsilat ya da ödemelerdir. Kayda basarsanız, kaydın sayfası açılır.",
        ),
        (
            "Kalemi sil",
            "Kalemi siler. Carinin bakiyesi kalemin tutarı kadar değişir. Silme geri alınmaz.",
        ),
        ("Geçmiş", "Kalemi kimin, ne zaman değiştirdiğini gösterir."),
    ],
    notes: &[
        "Dikkat: Para birimini ya da tutarı değiştirmeden önce eski belgeye bakın. Değişiklik \
         carinin bakiyesini değiştirir.",
        "Kalem bir tahsilat ya da ödemeyle kapatıldıysa, para birimi ve tutar değişmez. Önce o \
         kaydın eşleştirmesini geri alın.",
        "Bir tahsilat ya da ödeme kaydında geçen kalemi silemezsiniz.",
        "Cari ya da tür yanlışsa, kalemi silin. Sonra doğru kalemi \"Açılış\" sayfasında yazın.",
        "Açılış günü kilitli bir dönemdeyse, Dirhem para birimini ve tutarı değiştirmez.",
        "Kalemi düzeltmek ve silmek için \"Firma ayarları\" izni gerekir. İzniniz yoksa, alanları \
         yalnız okuyabilirsiniz.",
    ],
    related: &[
        ("Cariler", "/cariler"),
        ("Vade ve bakiyeler", "/vade"),
        ("Açılış", "/acilis"),
    ],
};

static OPENING: Topic = Topic {
    title: "Açılış (geçiş günü)",
    about: "Eski programdan Dirhem'e geçerken bu sayfayı bir kez kullanırsınız. Burada fatura \
            numarasını devralırsınız. Kasa ve banka bakiyelerini, ödenmemiş faturaları ve sayılan \
            stoğu yazarsınız.",
    steps: &[
        "Her rakamı göndermeden önce eski programdaki rakamla karşılaştırın.",
        "Sayfanın başındaki \"Açılış adımları\" listesine bakın. Liste hangi adımın yapıldığını \
         söyler. \"Kutuya git\" o adımın bölümünü açar.",
        "Sayfanın başındaki \"Geçiş günü\" kutusunda geçiş gününü seçin.",
        "Önceki programda bu yıl fatura kestiyseniz, \"Fatura numarasının devri\" bölümüne son \
         numarayı yazın.",
        "\"Devral…\"a basın. Sıradaki fatura bir sonraki numarayı alır.",
        "Kasa ve banka hesaplarını önce \"Kasa ve banka\" sayfasında açın.",
        "\"Kasa ve banka bakiyeleri\" bölümünde her hesabın geçiş günü akşamındaki bakiyesini \
         yazın.",
        "\"Bakiyeleri aç…\"a basın.",
        "Eski programdan aktarım yaptıysanız, kutulardaki satırları kontrol edin. Dirhem kutuları \
         yedekten kendiliğinden doldurur.",
        "Önerinin sarı notlu satırlarını kontrol edin. Ödenmiş ya da yanlış satırı silin.",
        "\"Açık kalemler\" bölümünde ödenmemiş her fatura için bir satır doldurun. Satır eklemek \
         için \"Satır ekle\"ye basın.",
        "Her satırda cariyi, türü ve para birimini seçin. Tür alacak ya da borçtur.",
        "Her satıra belge numarasını, tarihi, vadeyi ve tutarı yazın.",
        "\"Kalemleri aç…\"a basın.",
        "\"Açılış stoğu\" bölümünde sayım gününü ve toplam bedeli yazın.",
        "Sayılan her ürün için bir satırda ürünü seçin. Ürünün SKT'sini ve adedini yazın.",
        "Bir ürünün SKT'si ya da maliyeti farklı partileri varsa, her partiye ayrı bir satır \
         doldurun. Bu satırları birleştirmeyin. Her satır bir partidir.",
        "Ürünün birim maliyetini biliyorsanız, \"Birim maliyet (EUR)\" kutusuna yazın.",
        "\"Dağıtımı göster\"e basın. Sonra maliyetleri kontrol edin.",
        "Altında kırmızı yazı olan bütün satırları düzeltin. Sonra \"Dağıtımı göster\"e \
         yeniden basın.",
        "Dağıtım tablosu çıkınca \"Açılış stoğunu gir…\"e basın.",
        "Bir adım yapıldıysa ve eksik kayıt kaldıysa, kutudaki \"Bir açılış daha gir\"e basın.",
        "Her adımda açılan onay penceresini okuyun. Pencere ne yazılacağını gösterir: hesap ya da \
         kalem sayısı ve toplamlar.",
        "Bilgiler doğruysa, onaylayın. Doğru değilse, \"Vazgeç\"e basın.",
    ],
    terms: &[
        (
            "Açılış adımları",
            "Dört adımın listesidir. Yapılan adımın yanında ✓ ve günü vardır. Fatura numarasının \
             devri yalnız gerekirse yapılır.",
        ),
        (
            "Geçiş günü",
            "Sayfanın tek günüdür. Kasa ve banka bakiyeleri ile açık kalemler bu günle yazılır. \
             Açılış daha önce yazıldıysa, kutu o günle açılır.",
        ),
        (
            "Yazılan açılışlar",
            "Şimdiye kadar yazılan açılış kayıtları. Her kayıt günü, kaydın ne olduğunu ve \
             tutarları kendi para birimlerinde gösterir. Gri satır kimin yazdığını ve TL \
             karşılığını gösterir.",
        ),
        (
            "Açılış bakiyesi",
            "Hesabın satırının altındaki gri yazıdır. Bu hesaba yazılan açılış bakiyesini ve \
             gününü gösterir.",
        ),
        (
            "Bu adım … tarihinde yapıldı",
            "Kutunun başındaki yeşil bilgi. Bu adım yazılmıştır ve kutunun formu kapanır. Böylece \
             aynı tutarlar ikinci kez gönderilmez.",
        ),
        (
            "Bir açılış daha gir",
            "Yapılan adımın formunu yeniden açar. Bilgi o zaman sarı uyarıya döner. Yeniden \
             gönderirseniz, Dirhem öncekinin üstüne ikinci bir açılış yazar.",
        ),
        (
            "Yazıldı",
            "Fatura numarası devralınınca kutuda çıkan yeşil satır. Satır az önce ne yazıldığını \
             gösterir.",
        ),
        (
            "Alacak / Borç",
            "Alacak, bir müşterinin bize ödemediği faturadır. Borç, bizim bir tedarikçiye \
             ödemediğimiz faturadır.",
        ),
        (
            "Dağıtımı göster",
            "Toplam bedelin ürünlere nasıl dağıldığını gösterir. \"Açılış stoğunu gir…\" tam olarak \
             gösterilen satırları yazar. Form değişirse, dağıtımı yeniden göstermeniz gerekir.",
        ),
        (
            "Satırın altındaki kırmızı yazı",
            "Satırda bir sorun var. Örnek: SKT boş ya da maliyet ve tipik fiyat boş. Satırı \
             düzeltince yazı kaybolur.",
        ),
        (
            "Açılış stoğu ve açık kalem formları",
            "Dirhem bu formları tarayıcıda saklar. Sayfayı yenilerseniz ya da kapatırsanız, \
             yazdıklarınız kaybolmaz. Gönderilen form boşalır. Yeni bir yedek aktarılınca, \
             yazılmamış form o yedekle yeniden dolar.",
        ),
        (
            "Tipik fiyat (EUR)",
            "Toplam bedel ürünlere \"adet × tipik fiyat\" oranında dağılır. Tipik fiyat boşsa, \
             Dirhem ürünün EUR liste fiyatını kullanır.",
        ),
        (
            "Birim maliyet (EUR)",
            "Bilinen maliyet. Bu kutusu dolu satır toplam bedelden pay almaz. Bütün satırlarda \
             maliyet varsa, toplam bedeli boş bırakın.",
        ),
        (
            "Eski programdan doldur",
            "Kutuyu eski programın yedeğinden hesaplanan öneriyle yeniden doldurur. Kutudaki \
             değişiklikler silinir. Düğme yalnız eski programdan aktarım yapıldıysa görünür. Düğme \
             hiçbir şey yazmaz.",
        ),
        (
            "Bu form bir yedekle eşleşmiyor",
            "Form elle yazıldı ya da önceki bir sürümde dolduruldu. Dirhem bu formu kendiliğinden \
             silmez. Son yedeğin satırları için \"Eski programdan doldur\"a basın.",
        ),
        (
            "tahmini maliyet",
            "Maliyet tahmindir. Toplam bedelden pay alan satır tahminidir. Öneri de bazı \
             maliyetleri aynı ürünün başka bir alışından tahmin eder. Dirhem bu partileri \
             \"tahmini maliyet\" diye işaretler.",
        ),
    ],
    notes: &[
        "Dikkat: Rakamları göndermeden önce eski programla karşılaştırın. Açılış kayıtlarını geri \
         alamaz ve iptal edemezsiniz.",
        "Dikkat: Her adımı bir kez yapın. Aynı tutarları ikinci kez gönderirseniz, Dirhem ikinci \
         bir açılış kaydı yazar. Bakiyeler de iki kez sayılır. Bir adım yapıldıysa, kutusu ve onay \
         penceresi bunu söyler.",
        "Dikkat: Geçiş gününde ya da öncesinde Dirhem'e girilmiş bir hareket varsa, bakiyeyi o \
         hareketlerden önceki tutarla yazın. Yoksa hareket iki kez sayılır. Onay penceresi bu \
         hesapları söyler.",
        "Açık kalemleri ve stoğu birkaç seferde yazabilirsiniz. Her gönderim ayrı bir açılış \
         kaydıdır.",
        "Ondalık için virgül kullanın. Örnek: 1.250,50. Nokta binlik ayırıcıdır. Okunamayan \
         tutarın nedeni hesabın ya da satırın altında yazar.",
        "Bakiyesi yazılmamış tutar varken sayfadan çıkarsanız, Dirhem önce sorar.",
        "Dirhem boş satırları göndermez. Onay penceresi ve dağıtımın altı, kaç satırın atlandığını \
         yazar. Ürünü ya da carisi seçilmemiş dolu bir satır varsa, Dirhem göndermeden önce sorar.",
        "Açık kalemler, öteki faturalar gibi tahsilat ve ödemeyle kapanır.",
        "Fatura numarasını küçültemezsiniz.",
        "SKT takibi olan üründe SKT zorunludur.",
        "Bu sayfayı yalnız \"Firma ayarları\" izni olanlar kullanabilir.",
    ],
    related: &[
        ("Eski programdan aktarım", "/eski-program"),
        ("Kasa ve banka", "/kasa-banka"),
        ("Cariler", "/cariler"),
        ("Ürünler", "/urunler"),
        ("Stok durumu", "/stok"),
    ],
};

static UPDATE: Topic = Topic {
    title: "Güncelleme",
    about: "Dirhem'in yeni sürümleri bu cihaza internetten kendiliğinden gelir. Bu sayfa kurulu \
            sürümü ve son denetimin sonucunu gösterir. Bu sayfada yeni sürümü beklemeden \
            denetleyebilir ya da size gönderilen güncelleme dosyasını kurabilirsiniz.",
    steps: &[
        "Yeni sürüm çıktıysa ve geceyi beklemek istemiyorsanız, \"Şimdi denetle\"ye basın. Dirhem yarım dakika kadar kapanır. Sonra sayfa kendiliğinden yenilenir.",
        "İnternet yoksa, size gönderilen güncelleme dosyasını bu cihaza ya da telefonunuza indirin. \
         Dosyanın adı \"dirhem-\" ile başlar ve \".tar\" ile biter.",
        "\"Dosya seç\"e basın. İndirdiğiniz dosyayı seçin.",
        "\"Yükle ve kur\"a basın.",
        "Sonuç için \"Son denetim\" ve \"Sonuç\" satırlarına bakın.",
    ],
    terms: &[
        (
            "Kurulu sürüm",
            "Şu anda çalışan sürüm. Sürümün adı, hazırlandığı tarih ve saattir.",
        ),
        ("Güncel", "Yeni sürüm yok. Hiçbir şey değişmedi."),
        ("Kuruldu", "Yeni sürüm kuruldu ve çalışıyor."),
        (
            "Kurulamadı",
            "Yeni sürüm açılmadı. Dirhem kendiliğinden eski sürüme ve güncelleme öncesindeki \
             kayıtlara döndü. Çalışmaya devam edebilirsiniz. Durumu destek veren kişiye bildirin.",
        ),
        (
            "Denetlenemedi",
            "Dirhem yeni sürüm olup olmadığına bakamadı. Bunun nedeni çoğunlukla internetin \
             olmamasıdır. Dirhem çalışmaya devam eder ve ertesi gece yeniden dener.",
        ),
        (
            "Son güncellemenin günlüğü",
            "Güncelleme sırasında yapılan işlerin dökümü. Bir sorun olursa, günlüğü kopyalayın ve \
             destek veren kişiye gönderin.",
        ),
    ],
    notes: &[
        "Dikkat: Gündüz \"Şimdi denetle\"ye basmadan önce açık faturaları kaydedin. Çalışanlara da \
         haber verin. Güncelleme sırasında kimse kayıt yapamaz.",
        "Güncelleme için bir şey yapmanız gerekmez. Cihaz her gece 03:15 sularında yeni sürüme \
         bakar ve varsa kurar. Cihaz o saatte kapalıysa, açılınca bakar.",
        "Dirhem her güncellemeden önce kayıtların yedeğini alır.",
        "Dirhem yalnız imzası doğrulanan güncelleme dosyasını kurar. Başka bir dosya yüklerseniz, \
         Dirhem değişmez.",
        "Güncelleme 1 hafta boyunca denetlenemezse ya da kurulamazsa, ana sayfada uyarı çıkar.",
        "Bu sayfayı \"Firma ayarları\" izni olanlar görür.",
    ],
    related: &[("Ana sayfa", "/"), ("Değişiklik geçmişi", "/gecmis")],
};

static BACKUP: Topic = Topic {
    title: "Yedek",
    about: "Bu sayfa kayıtların yedeğini indirir. Cihaz her gece de yedek alır. Gece yedeği \
            cihazın kartında durur. Cihaz bozulursa, gece yedeği de gider.",
    steps: &[
        "\"Yedeği indir\"e basın. Tarayıcı dosyayı birkaç saniye içinde kaydeder.",
        "Dosyayı USB belleğe ya da başka bir bilgisayara kopyalayın.",
        "Bu işi her hafta en az bir kez yapın. Eski dosyaları birkaç hafta saklayın.",
    ],
    terms: &[
        (
            "Yedek dosyası",
            "Bütün kayıtların bir kopyası. Dosyanın adı \"dirhem-\" ile başlar, indirme tarihini \
             ve saatini içerir ve \".dump\" ile biter.",
        ),
        (
            "Gece yedeği",
            "Cihaz her gece 02:30'da kendiliğinden alır. Dirhem gece yedeklerini 30 gün saklar.",
        ),
    ],
    notes: &[
        "Dikkat: Dosyada maaşlar, cariler ve kullanıcılar vardır. Dosyayı kimseyle paylaşmayın.",
        "Dosyayı Dirhem'e geri yüklemek için destek veren kişiye verin. Geri yükleme bu sayfada \
         yapılmaz.",
        "Belge ekleri, yani fatura fotoğrafları ve PDF'ler, bu dosyada yoktur. Onlar gece yedeğindedir.",
        "Her indirme değişiklik geçmişine yazılır.",
        "Bu sayfayı \"Firma ayarları\" izni olanlar görür.",
    ],
    related: &[
        ("Güncelleme", "/guncelleme"),
        ("Değişiklik geçmişi", "/gecmis"),
    ],
};

static ERROR_LOG: Topic = Topic {
    title: "Hata kayıtları",
    about: "Bu sayfa Dirhem'in beklenmeyen hatalarını listeler. Her kaydın 6 haneli bir kodu \
            vardır. Hatayı gören kullanıcının ekranındaki kırmızı kutuda aynı kod yazar.",
    steps: &[
        "Kullanıcının bildirdiği kodu \"Hata kodu\" kutusuna yazın. Liste o kaydı gösterir.",
        "\"Kaydı kopyala\"ya basın. Dirhem kaydı panoya kopyalar.",
        "Kaydı destek veren kişiye mesajla gönderin.",
    ],
    terms: &[
        (
            "Hata kodu",
            "Hatanın adıdır. Kırmızı hata kutusunda ve bu sayfada aynı kod yazar.",
        ),
        (
            "İstek",
            "Hatanın çıktığı işin adresidir. Destek veren kişi bu satıra bakar.",
        ),
        (
            "Ayrıntı",
            "Hatanın teknik açıklamasıdır. Destek veren kişi nedeni bu satırdan bulur.",
        ),
        (
            "Kaydı kopyala",
            "Kodu, zamanı, sürümü, isteği ve ayrıntıyı tek metin olarak kopyalar.",
        ),
    ],
    notes: &[
        "Dikkat: Kaydı yalnız destek veren kişiye gönderin. Kayıtta teknik bilgi vardır.",
        "Dirhem en yeni 200 kaydı saklar. Daha eski kayıtlar kendiliğinden silinir.",
        "Kırmızı kutudaki \"Hata kaydını aç\" düğmesi bu sayfayı o kod aranmış olarak açar.",
        "Aynı hata sık çıkıyorsa, önce \"Güncelleme\" sayfasında yeni sürüm olup olmadığına bakın.",
        "Bu sayfayı \"Firma ayarları\" izni olanlar görür.",
    ],
    related: &[("Güncelleme", "/guncelleme"), ("Yedek", "/yedek")],
};

static ERASE: Topic = Topic {
    title: "Verileri sil",
    about: "Bu sayfa Dirhem'deki bütün kayıtları siler. Kullanıcılar ve firma ayarları kalır. \
            Dirhem silmeden hemen önce yedek alır. Sonra aktarım dosyasıyla baştan başlayabilirsiniz.",
    steps: &[
        "\"Silinecek kayıtlar\" listesine bakın.",
        "\"Yedeği indir\"e basın. Tarayıcı dosyayı kaydeder.",
        "Dosyayı USB belleğe kopyalayın.",
        "Kutuya \"sil\" yazın.",
        "Parolanızı yazın.",
        "\"Bütün verileri sil\"e basın. Dirhem yedek alır ve kayıtları siler.",
        "Kayıtları yeniden yüklemek için, \"Aktarıma git\"e basın.",
    ],
    terms: &[
        (
            "Silinecek kayıtlar",
            "Cariler, ürünler, faturalar, tahsilat ve ödemeler, stok, krediler ve demirbaşlar. \
             Açılış, belge ekleri ve değişiklik geçmişi de silinir. Fatura numaraları baştan başlar.",
        ),
        (
            "Kalanlar",
            "Kullanıcılar ve roller, firma ayarları ve logo, baskı hizası, gider kategorileri ve \
             kurlar.",
        ),
        (
            "Silmeden önceki yedek",
            "Dirhem silmeden hemen önce bütün kayıtların yedeğini alır. Yedeğin adı \
             \"dirhem-silmeden-once-\" ile başlar. Dirhem son 10 yedeği cihazda saklar.",
        ),
    ],
    notes: &[
        "Dikkat: Silmeden önce yedeği indirin. Bu sayfa silinen kayıtları geri getirmez.",
        "Yedeğe geri dönmek için, destek veren kişiye haber verin.",
        "Dirhem yedek alamazsa, hiçbir kaydı silmez.",
        "Değişiklik geçmişinde yalnız silme kaydı kalır. Bu kayıt silen kişiyi ve yedeğin adını \
         gösterir.",
        "Bu sayfayı \"Firma ayarları\" ve \"Kullanıcı ve rol yönetimi\" izni olanlar kullanır.",
    ],
    related: &[
        ("Yedek", "/yedek"),
        ("Aktarım", "/aktarim"),
        ("Değişiklik geçmişi", "/gecmis"),
    ],
};

static PRINT_TRIAL: Topic = Topic {
    title: "Baskı denemesi",
    about: "Bu sayfa, faturanın matbu formda doğru yere basılması için hizayı ayarlar. Örnek \
            faturayı düz kâğıda basarsınız ve boş formun üstüne tutarsınız.",
    steps: &[
        "Örnek faturalardan birinin \"Cetvelli PDF\"ini açın.",
        "Yazdırma ayarlarında ölçeği %100 yapın. \"sayfaya sığdır\" seçeneğini kapatın.",
        "PDF'i düz A4 kâğıda basın.",
        "Çıktıyı boş matbu formun üstüne tutun.",
        "Yazıların formdaki kutulardan ne kadar kaydığını cetvelle milimetre olarak ölçün.",
        "Kayan yazının ölçüsünü \"Form düzeni\" bölümünde kayma kadar düzeltin.",
        "\"Kaydet\"e basın.",
        "Yazılar yerine oturana kadar bu adımları tekrarlayın.",
    ],
    terms: &[
        (
            "PDF / Cetvelli PDF",
            "Örnek fatura. Cetvelli PDF'in kenarlarında milimetre cetveli vardır.",
        ),
        (
            "Üst yarı / Alt yarı başlangıcı",
            "Formun üst ve alt yarısındaki yazıların kâğıdın üst kenarına uzaklığı. Birimi \
             milimetredir.",
        ),
        (
            "Sol boşluk",
            "Yazının kâğıdın sol kenarına uzaklığı. Birimi milimetredir.",
        ),
        (
            "Satır yüksekliği",
            "Kalem satırları arasındaki aralık. Birimi milimetredir.",
        ),
        (
            "Varsayılana dön",
            "Bütün ölçüleri ilk değerlerine döndürür. Basınca onay ister. Kaydettiğiniz ölçüler \
             silinir ve geri gelmez.",
        ),
    ],
    notes: &[
        "Dikkat: \"Varsayılana dön\"e yalnız kaydettiğiniz ölçüleri silmek istiyorsanız basın. \
         Silinen ölçüler geri gelmez.",
        "Kaydettiğiniz düzen, bundan sonra basılan bütün faturalarda geçerlidir.",
        "Formdaki kalem satırı sayısı, \"Firma ayarları\" sayfasındaki \"Faturada en çok kalem\" \
         alanından gelir.",
        "Düzeni yalnız \"Firma ayarları\" izni olanlar değiştirebilir. Örnekleri herkes basabilir.",
    ],
    related: &[("Firma ayarları", "/ayarlar"), ("Matbu formlar", "/matbu")],
};
