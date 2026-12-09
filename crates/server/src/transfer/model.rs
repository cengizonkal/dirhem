//! Aktarım dosyasının tipli hali ve sayfa tanımları.
//!
//! Her sayfa `sheet!` ile bir kez tanımlanır: yapı, sütun başlıkları, açıklamalar, okuma ve
//! yazma buradan üretilir. Şablon (`template`), okuyucu (`read`) ve Açıklama sayfası aynı
//! tanımı kullanır; sütun eklemek bir satırdır. Başlığı `*` ile biten sütun zorunludur (alanın
//! türü `Option` değil).

use dirhem_domain::Currency;
use time::Date;

use super::cells::{Cell, Field, Kind, Money, Percent, Period, Price, Rate, choice};
use super::problems::Problems;
use super::read::RawRow;

/// Bir sütun.
#[derive(Debug, Clone, Copy)]
pub struct Column {
    pub header: &'static str,
    pub note: &'static str,
    pub required: bool,
    pub kind: Kind,
}

/// Bir sayfanın satırı.
pub trait SheetRow: Sized {
    const TITLE: &'static str;
    const ABOUT: &'static str;
    const COLUMNS: &'static [Column];
    /// Satırı okur. Okunamayan hücreler `problems`e yazılır ve satır `None` olur.
    fn read(row: &RawRow, problems: &mut Problems) -> Option<Self>;
    fn cells(&self) -> Vec<Cell>;
    /// Excel'deki satır numarası (başlık 1).
    fn row(&self) -> u32;
    fn set_row(&mut self, row: u32);
}

/// Satırları dosyadaki sırasıyla numaralar (ilk veri satırı 2).
pub fn numbered<T: SheetRow>(mut rows: Vec<T>) -> Vec<T> {
    for (index, row) in rows.iter_mut().enumerate() {
        row.set_row(u32::try_from(index).unwrap_or(u32::MAX - 2) + 2);
    }
    rows
}

macro_rules! sheet {
    (
        $(#[$meta:meta])*
        $name:ident = $title:literal, $about:literal {
            $( $field:ident : $ty:ty => $header:literal, $note:expr; )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name {
            /// Excel'deki satır numarası (başlık 1, ilk veri 2). Yazarken kullanılmaz.
            pub row: u32,
            $( pub $field: $ty, )+
        }

        impl SheetRow for $name {
            const TITLE: &'static str = $title;
            const ABOUT: &'static str = $about;
            const COLUMNS: &'static [Column] = &[$(
                Column {
                    header: $header,
                    note: $note,
                    required: <$ty as Field>::REQUIRED,
                    kind: <$ty as Field>::KIND,
                }
            ),+];

            fn read(row: &RawRow, problems: &mut Problems) -> Option<Self> {
                $( let $field = row.field::<$ty>($title, $header, problems); )+
                Some(Self { row: row.number, $( $field: $field?, )+ })
            }

            fn cells(&self) -> Vec<Cell> {
                vec![$( Field::cell(&self.$field) ),+]
            }

            fn row(&self) -> u32 {
                self.row
            }

            fn set_row(&mut self, row: u32) {
                self.row = row;
            }
        }
    };
}

choice! {
    ProductKind {
        Goods => "mal" | "ürün" | "ticari mal",
        Service => "hizmet",
    }
}

choice! {
    SupplierOrigin {
        Abroad => "yurt dışı" | "yurtdisi" | "ithalat",
        Turkey => "Türkiye" | "TR",
        Trnc => "KKTC" | "yurt içi" | "yurtici",
    }
}

choice! {
    MoneyKind {
        Cash => "kasa",
        Bank => "banka",
    }
}

choice! {
    /// Açık kalemin yönü.
    Direction {
        Receivable => "alacak" | "müşteri" | "satış",
        Payable => "borç" | "tedarikçi" | "alış",
    }
}

choice! {
    PaymentDirection {
        Collection => "tahsilat" | "tahsil",
        Payment => "ödeme" | "tediye",
    }
}

choice! {
    ExpenseKind {
        Expense => "gider" | "masraf",
        Salary => "maaş" | "ücret",
        SocialSecurity => "sigorta primi" | "sgk" | "sosyal sigorta",
        Provident => "ihtiyat sandığı" | "ihtiyat",
    }
}

choice! {
    ControlItem {
        Receivables => "Alacak toplamı",
        Payables => "Borç toplamı",
        Money => "Kasa ve banka toplamı",
        Stock => "Stok bedeli",
        Cheques => "Portföydeki çekler",
        Loans => "Kredi kalan anaparası",
    }
}

const PARTY: &str = "Cari kodu ya da unvanı (Cariler sayfasındaki ya da Dirhem'deki).";

sheet! {
    Product = "Ürünler", "Ürün ve hizmet kartları. Ürün kodu Dirhem'deki stok kodudur; öteki sayfalar ürünü bu kodla söyler." {
        code: String => "Kod", "Stok kodu. Her ürünün kodu ayrıdır.";
        name: String => "Ad", "Ürünün adı.";
        brand: Option<String> => "Marka", "";
        kind: Option<ProductKind> => "Tür", "mal ya da hizmet. Boşsa mal.";
        category: Option<String> => "Kategori", "";
        vat: Percent => "KDV %", "Satışın KDV oranı: 0, 5 ya da 16 gibi. Dirhem'de tanımlı bir oran olmalı.";
        currency: Currency => "Para birimi", "Satış fiyatının para birimi.";
        list_price: Option<Price> => "Liste fiyatı", "KDV hariç satış fiyatı.";
        expiry_tracked: Option<bool> => "SKT takibi", "evet ya da hayır. Boşsa malda evet, hizmette hayır.";
        units_per_box: Option<u32> => "Kutu içi adet", "Alışta kutuyla gelen malın kutusundaki adet.";
        reorder_level: Option<u32> => "Kritik stok", "Bu adedin altına inince uyarı.";
        active: Option<bool> => "Aktif", "evet ya da hayır. Boşsa evet.";
    }
}

sheet! {
    Party = "Cariler", "Müşteri ve tedarikçi kartları. Cari kodu eski programdaki koddur; öteki sayfalar cariyi bu kodla ya da unvanıyla söyler." {
        code: Option<String> => "Cari kodu", "Eski programdaki kod. Boşsa cari unvanıyla bulunur.";
        name: String => "Unvan", "Firmanın unvanı ya da kişinin adı soyadı.";
        customer: Option<bool> => "Müşteri", "evet ya da hayır.";
        supplier: Option<bool> => "Tedarikçi", "evet ya da hayır. Müşteri ya da tedarikçiden biri evet olmalı.";
        tax_office: Option<String> => "Vergi dairesi", "";
        tax_no: Option<String> => "Vergi no", "";
        address: Option<String> => "Adres", "";
        phone: Option<String> => "Telefon", "";
        email: Option<String> => "E-posta", "";
        currency: Option<Currency> => "Para birimi", "Carinin olağan para birimi.";
        term_days: Option<u32> => "Vade (gün)", "Faturanın olağan vadesi: 30, 60 gibi.";
        discount: Option<Percent> => "İskonto %", "Olağan iskonto.";
        origin: Option<SupplierOrigin> => "Tedarikçi yeri", "yurt dışı, Türkiye ya da KKTC.";
        iban: Option<String> => "IBAN", "";
        swift: Option<String> => "SWIFT", "";
        note: Option<String> => "Not", "";
    }
}

sheet! {
    Employee = "Personel", "Personel kartları." {
        code: Option<String> => "Personel kodu", "Eski programdaki kod. Boşsa personel adıyla bulunur.";
        name: String => "Ad soyad", "";
        national_id: Option<String> => "Kimlik no", "";
        title: Option<String> => "Görev", "";
        hired_on: Option<Date> => "İşe giriş", "";
        net_salary: Money => "Net maaş", "Aylık net maaş.";
        salary_currency: Option<Currency> => "Maaş para birimi", "Boşsa TRY.";
    }
}

sheet! {
    MoneyAccount = "Kasa ve banka", "Kasa ve banka hesapları ve geçiş günü başındaki bakiyeleri. Her para birimi ayrı bir hesaptır." {
        name: String => "Ad", "Dirhem'deki adı: \"Kasa TL\", \"İş Bankası EUR\" gibi.";
        kind: MoneyKind => "Tür", "kasa ya da banka.";
        currency: Currency => "Para birimi", "";
        iban: Option<String> => "IBAN", "";
        opening_balance: Option<Money> => "Açılış bakiyesi", "Geçiş günü başındaki bakiye, hesabın para biriminde. Eksi olabilir (kredili hesap).";
    }
}

sheet! {
    OpenItem = "Açık kalemler", "Geçiş gününde ödenmemiş satış faturaları (alacak) ve ödenmemiş alışlar (borç). Kısmen ödenmiş belgede kalan tutar yazılır." {
        party: String => "Cari", PARTY;
        direction: Direction => "Yön", "alacak (müşteri bize borçlu) ya da borç (biz tedarikçiye borçluyuz).";
        doc_no: Option<String> => "Belge no", "Eski fatura numarası.";
        doc_date: Date => "Belge tarihi", "";
        due_date: Date => "Vade", "";
        currency: Currency => "Para birimi", "";
        amount: Money => "Kalan tutar", "Ödenmemiş kısım.";
        doc_amount: Option<Money> => "Belge tutarı", "Belgenin tamamı. Bilgi içindir.";
    }
}

sheet! {
    StockLine = "Stok", "Geçiş günü sayılan stok. Aynı ürünün her partisi (SKT ya da maliyeti farklı) ayrı satırdır." {
        product: String => "Ürün kodu", "Ürünler sayfasındaki ya da Dirhem'deki kod.";
        expiry: Option<Date> => "SKT", "Son kullanma tarihi. SKT takibi olan üründe zorunlu.";
        lot_no: Option<String> => "Lot no", "Üreticinin lot numarası.";
        quantity: u32 => "Miktar", "Adet.";
        unit_cost: Option<Price> => "Birim maliyet", "Bir adedin maliyeti. Boşsa Bilgi sayfasındaki toplu stok bedelinden pay alır.";
        cost_currency: Option<Currency> => "Maliyet para birimi", "Boşsa EUR. Başka para birimi geçiş günü kuruyla EUR'ya çevrilir.";
        estimated: Option<bool> => "Tahmini maliyet", "evet: maliyet tahmindir. Dirhem partiyi \"tahmini maliyet\" diye işaretler.";
        typical_price: Option<Price> => "Tipik satış fiyatı", "EUR. Toplu bedelin dağıtımında kullanılır. Boşsa ürünün liste fiyatı.";
    }
}

sheet! {
    Cheque = "Çekler", "Geçiş gününde portföyde duran müşteri çekleri. Tahsil ya da ciro edilmiş çek yazılmaz." {
        party: String => "Cari", PARTY;
        cheque_no: String => "Çek no", "";
        bank: String => "Banka", "Çekin bankası.";
        drawer: Option<String> => "Keşideci", "Çeki yazan, müşteriden başkaysa.";
        due_date: Date => "Vade", "";
        currency: Currency => "Para birimi", "";
        amount: Money => "Tutar", "";
    }
}

sheet! {
    Loan = "Krediler", "Geçiş gününde devam eden banka kredileri." {
        name: String => "Kredi adı", "Dirhem'deki adı: \"İş Bankası işletme kredisi\" gibi. Kredi taksitleri sayfası krediyi bu adla söyler.";
        lender: String => "Banka", "";
        reference: Option<String> => "Kredi no", "Bankanın kredi numarası.";
        account: String => "Hesap", "Kredinin bağlı olduğu banka hesabı: Kasa ve banka sayfasındaki ya da Dirhem'deki ad.";
        currency: Currency => "Para birimi", "";
        principal: Money => "İlk anapara", "Kullandırılan tutar.";
        remaining: Money => "Kalan anapara", "Geçiş günü ödenmemiş anapara.";
        interest_rate: Option<Percent> => "Yıllık faiz %", "Bilgi içindir.";
        disbursed_on: Date => "Kullandırım tarihi", "";
    }
}

sheet! {
    LoanInstallment = "Kredi taksitleri", "Kredilerin geçiş gününden sonraki taksitleri. Anaparaların toplamı kredinin kalan anaparasıdır." {
        loan: String => "Kredi adı", "Krediler sayfasındaki ad.";
        due_date: Date => "Vade", "";
        principal: Money => "Anapara", "";
        interest: Money => "Faiz", "";
        charges: Option<Money> => "Masraf", "BSİV ve öteki masraflar.";
    }
}

sheet! {
    FixedAsset = "Demirbaşlar", "Demirbaş listesi. Dirhem demirbaşı yalnız listeye yazar; muhasebe kaydı ve amortisman müşavirdedir." {
        code: Option<String> => "Demirbaş kodu", "Eski programdaki kod. Boşsa ad ve alış tarihiyle bulunur.";
        name: String => "Ad", "";
        acquired_on: Date => "Alış tarihi", "";
        currency: Currency => "Para birimi", "";
        cost: Money => "Bedel", "Alış bedeli. Sıfırdan büyük olmalı.";
        supplier: Option<String> => "Tedarikçi", "Cari kodu ya da unvanı. Bulunamazsa nota yazılır.";
        doc_no: Option<String> => "Belge no", "";
        serial: Option<String> => "Seri no", "";
        location: Option<String> => "Yer", "";
        note: Option<String> => "Not", "";
    }
}

sheet! {
    OtherBalance = "Diğer bakiyeler", "Öteki sayfalarda olmayan bilanço hesaplarının geçiş günü bakiyeleri: müşavirin mizanından. Kasa, banka, çek, cari, stok ve kredi hesapları burada yazılmaz." {
        account: String => "Hesap kodu", "Dirhem'in hesap planındaki kod: 191, 360 gibi.";
        account_name: Option<String> => "Hesap adı", "Bilgi içindir.";
        debit: Option<Money> => "Borç", "Borç bakiyesi. Borç ya da alacaktan yalnız biri yazılır.";
        credit: Option<Money> => "Alacak", "Alacak bakiyesi.";
        currency: Option<Currency> => "Para birimi", "Boşsa TRY.";
        description: Option<String> => "Açıklama", "";
    }
}

sheet! {
    CustomerPrice = "Müşteri fiyatları", "Müşteriye özel fiyatlar." {
        party: String => "Cari", PARTY;
        product: String => "Ürün kodu", "";
        currency: Currency => "Para birimi", "";
        price: Price => "Fiyat", "KDV hariç birim fiyat.";
    }
}

sheet! {
    PastInvoice = "Geçmiş faturalar", "Geçiş öncesi satış faturaları. Dirhem bunları salt okunur arşive yazar; değiştirilmez ve iptal edilmez." {
        doc_no: String => "Belge no", "Eski fatura numarası. Her fatura için ayrı.";
        form_no: Option<u32> => "Matbu no", "Matbu formun numarası.";
        party: String => "Cari", "Cari kodu ya da unvanı. Bulunamazsa fatura unvanla arşive girer.";
        date: Date => "Tarih", "Geçiş gününden önce olmalı.";
        currency: Currency => "Para birimi", "";
        net: Money => "KDV hariç", "";
        vat: Money => "KDV", "";
        gross: Option<Money> => "Toplam", "KDV dahil. Yazılırsa KDV hariç ile KDV'nin toplamı olmalı.";
        cancelled: Option<bool> => "İptal", "evet: fatura iptal edilmiş.";
        cancel_reason: Option<String> => "İptal nedeni", "";
    }
}

sheet! {
    PastInvoiceLine = "Geçmiş fatura kalemleri", "Geçmiş faturaların kalemleri." {
        doc_no: String => "Belge no", "Geçmiş faturalar sayfasındaki numara.";
        product: Option<String> => "Ürün kodu", "Boşsa ürün adıyla bulunur. Bulunamazsa kalem adıyla arşive girer.";
        product_name: String => "Ürün adı", "";
        quantity: i32 => "Miktar", "";
        unit_price: Option<Price> => "Birim fiyat", "KDV hariç, faturanın para biriminde.";
        vat: Option<Percent> => "KDV %", "";
        unit_cost: Option<Price> => "Birim maliyet", "Faturanın para biriminde. Geçmiş satışın maliyeti bununla hesaplanır.";
    }
}

sheet! {
    PastPurchase = "Geçmiş alışlar", "Geçiş öncesi alış faturaları. Dirhem bunları yalnız listede göstermek için salt okunur arşive yazar; muhasebe kaydı ve stok hareketi yazılmaz. Geçiş günündeki stok ve tedarikçi borcu açılış sayfalarındadır." {
        party: String => "Tedarikçi", "Cari kodu ya da unvanı. Bulunamazsa alış arşive unvanla girer.";
        doc_no: Option<String> => "Belge no", "Tedarikçinin fatura numarası.";
        date: Date => "Tarih", "Geçiş gününden önce olmalı.";
        currency: Currency => "Para birimi", "";
        net: Money => "KDV hariç", "";
        vat: Option<Money> => "KDV", "";
        gross: Option<Money> => "Toplam", "KDV dahil. Yazılırsa KDV hariç ile KDV'nin toplamı olmalı.";
        description: Option<String> => "Açıklama", "";
    }
}

sheet! {
    PastExpense = "Geçmiş giderler", "Geçiş öncesi giderler, maaşlar ve primler. Kâr ve zarar kuruluştan beri görünsün diye eski tarihleriyle yazılır." {
        record_no: Option<String> => "Kayıt no", "Eski programdaki numara. Yeniden yüklemede satırı bulur.";
        date: Date => "Tarih", "Geçiş gününden önce olmalı.";
        kind: ExpenseKind => "Tür", "gider, maaş, sigorta primi ya da ihtiyat sandığı.";
        category: Option<String> => "Kategori", "Gider kategorisi: kira, elektrik gibi. Giderde zorunlu. Dirhem'de yoksa açılır.";
        employee: Option<String> => "Personel", "Personel kodu ya da adı. Maaş ve primde zorunlu.";
        period: Option<Period> => "Dönem", "Maaş ve primin ayı: 10.2026 gibi.";
        description: Option<String> => "Açıklama", "";
        currency: Currency => "Para birimi", "";
        amount: Money => "Tutar", "KDV hariç tutar.";
        vat: Option<Money> => "KDV", "";
    }
}

sheet! {
    PastPayment = "Geçmiş tahsilat ve ödemeler", "Geçiş öncesi tahsilat ve ödemeler. Yalnız carinin geçmişini göstermek içindir; muhasebe kaydı yazılmaz." {
        party: String => "Cari", PARTY;
        date: Date => "Tarih", "Geçiş gününden önce olmalı.";
        direction: PaymentDirection => "Yön", "tahsilat ya da ödeme.";
        currency: Currency => "Para birimi", "";
        amount: Money => "Tutar", "";
        doc_no: Option<String> => "Belge no", "";
        description: Option<String> => "Açıklama", "";
    }
}

sheet! {
    Control = "Kontrol", "Eski programın geçiş günündeki rapor toplamları. Dirhem aktardıklarını bunlarla karşılaştırır." {
        item: ControlItem => "Alan", "Karşılaştırılacak toplam.";
        currency: Currency => "Para birimi", "";
        amount: Money => "Tutar", "Eski programın raporundaki toplam.";
    }
}

sheet! {
    RateRow = "Kurlar", "Geçmiş tarihlerin döviz kurları: geçmiş belgelerin ve demirbaşların TL ve EUR karşılığı için. Dirhem'de o günün kuru varsa dosyadaki kur kullanılmaz." {
        date: Date => "Tarih", "";
        currency: Currency => "Para birimi", "EUR ya da USD.";
        rate: Rate => "Kur", "Bir birimin TL karşılığı: 38,5124 gibi.";
    }
}

/// Bilgi sayfasının bir alanı (Alan, Değer, Açıklama).
#[derive(Debug, Clone, Copy)]
pub struct InfoField {
    pub label: &'static str,
    pub note: &'static str,
    pub kind: Kind,
}

macro_rules! info {
    ( $( $field:ident : $ty:ty => $label:literal, $note:literal; )+ ) => {
        /// Bilgi sayfası: geçiş günü, numara devri ve seçenekler.
        #[derive(Debug, Clone, Default, PartialEq, Eq)]
        pub struct Info {
            $( pub $field: Option<$ty>, )+
        }

        impl Info {
            pub const TITLE: &'static str = "Bilgi";
            pub const ABOUT: &'static str = "Geçiş günü ve aktarımın seçenekleri. Her satır bir alandır; değer B sütunundadır.";
            pub const FIELDS: &'static [InfoField] = &[$(
                InfoField { label: $label, note: $note, kind: <$ty as super::cells::Value>::KIND }
            ),+];

            /// Alanları okur: `value` alanın adına göre hücreyi verir.
            pub fn read(
                value: impl Fn(&'static str) -> Option<(u32, calamine::Data)>,
                problems: &mut Problems,
            ) -> Self {
                let mut info = Self::default();
                $(
                    if let Some((row, cell)) = value($label) {
                        match <Option<$ty> as Field>::read(&cell) {
                            Ok(parsed) => info.$field = parsed,
                            Err(message) => problems.error(
                                super::problems::At::cell(Self::TITLE, row, $label)
                                    .with_value(&super::cells::text_of(&cell)),
                                message,
                            ),
                        }
                    }
                )+
                info
            }

            /// Alanların değerleri, `FIELDS` sırasıyla.
            pub fn cells(&self) -> Vec<Cell> {
                vec![$( Field::cell(&self.$field) ),+]
            }
        }
    };
}

info! {
    transition_day: Date => "Geçiş günü", "Zorunlu. Açılış bakiyelerinin günü. Önerilen: ayın ilk günü.";
    source: String => "Kaynak program", "Bilgi içindir: \"Logo Tiger\" gibi.";
    company: String => "Firma unvanı", "Firma ayarlarındaki unvanla karşılaştırılır.";
    last_invoice_no: u32 => "Son fatura no", "Bu yıl eski programda kesilen son faturanın sıra numarası. Dirhem sıradakinden devam eder.";
    last_form_no: u32 => "Son matbu no", "Yazıcıdaki formun son kullanılan numarası.";
    stock_cost_eur: Price => "Toplu stok bedeli (EUR)", "Stok sayfasında birim maliyeti boş satırlara dağıtılır.";
    post_past_sales: bool => "Geçmiş satışlar deftere", "evet: ciro ve kâr/zarar kuruluştan beri görünür. Boşsa hayır.";
    cost_ratio: Percent => "Maliyet oranı (%)", "Geçmiş satışın maliyeti bilinmiyorsa satışın bu yüzdesi maliyet sayılır.";
    prepared_by: String => "Hazırlayan", "";
    note: String => "Not", "";
}

/// Dosyanın tamamı.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transfer {
    pub info: Info,
    pub products: Vec<Product>,
    pub parties: Vec<Party>,
    pub employees: Vec<Employee>,
    pub money_accounts: Vec<MoneyAccount>,
    pub open_items: Vec<OpenItem>,
    pub stock: Vec<StockLine>,
    pub cheques: Vec<Cheque>,
    pub loans: Vec<Loan>,
    pub installments: Vec<LoanInstallment>,
    pub fixed_assets: Vec<FixedAsset>,
    pub other_balances: Vec<OtherBalance>,
    pub customer_prices: Vec<CustomerPrice>,
    pub past_invoices: Vec<PastInvoice>,
    pub past_lines: Vec<PastInvoiceLine>,
    pub past_purchases: Vec<PastPurchase>,
    pub past_expenses: Vec<PastExpense>,
    pub past_payments: Vec<PastPayment>,
    pub controls: Vec<Control>,
    pub rates: Vec<RateRow>,
}

/// Veri sayfalarının başlıkları, dosyadaki sırayla (Bilgi hariç).
pub const SHEETS: [&str; 19] = [
    Product::TITLE,
    Party::TITLE,
    Employee::TITLE,
    MoneyAccount::TITLE,
    OpenItem::TITLE,
    StockLine::TITLE,
    Cheque::TITLE,
    Loan::TITLE,
    LoanInstallment::TITLE,
    FixedAsset::TITLE,
    OtherBalance::TITLE,
    CustomerPrice::TITLE,
    PastInvoice::TITLE,
    PastInvoiceLine::TITLE,
    PastPurchase::TITLE,
    PastExpense::TITLE,
    PastPayment::TITLE,
    Control::TITLE,
    RateRow::TITLE,
];

/// Şablonun okunmayan anlatım sayfası.
pub const ABOUT_SHEET: &str = "Açıklama";

impl Transfer {
    /// Sayfa başına satır sayısı, `SHEETS` sırasıyla.
    pub fn counts(&self) -> [usize; 19] {
        [
            self.products.len(),
            self.parties.len(),
            self.employees.len(),
            self.money_accounts.len(),
            self.open_items.len(),
            self.stock.len(),
            self.cheques.len(),
            self.loans.len(),
            self.installments.len(),
            self.fixed_assets.len(),
            self.other_balances.len(),
            self.customer_prices.len(),
            self.past_invoices.len(),
            self.past_lines.len(),
            self.past_purchases.len(),
            self.past_expenses.len(),
            self.past_payments.len(),
            self.controls.len(),
            self.rates.len(),
        ]
    }
}
