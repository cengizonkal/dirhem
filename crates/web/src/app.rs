use dirhem_api_types::{Branding, CurrentUser, Environment, Permission};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{ParentRoute, Route, Router, Routes};
use leptos_router::path;

use crate::accountant_page::AccountantPackagePage;
use crate::api;
use crate::backup_page::BackupPage;
use crate::cash_page::AccountMovementsPage;
use crate::cheques_page::ChequesPage;
use crate::delivery_pages::{DeliveriesPage, PickingPage};
use crate::dues_page::DuesPage;
use crate::e_invoice_page::EInvoicePage;
use crate::erase_page::ErasePage;
use crate::errors_page::ErrorsPage;
use crate::expenses_page::{ExpensePage, ExpensesPage};
use crate::fixed_assets_page::{FixedAssetPage, FixedAssetsPage};
use crate::history::AuditFeed;
use crate::home::{Home, NotFound};
use crate::imports_page::{ImportFilePage, ImportList};
use crate::incoming_page::{IncomingInvoicePage, IncomingPage};
use crate::legacy_invoices::{LegacyInvoiceList, LegacyInvoicePage};
use crate::loans_page::{LoanPage, LoansPage};
use crate::login::{FirstAdmin, Login};
use crate::money_accounts::{MoneyAccountPage, MoneyAccounts};
use crate::month_end_pages::{FormsPage, VatPage};
use crate::old_program_page::OldProgramPage;
use crate::opening_item_page::OpeningItemPage;
use crate::opening_page::OpeningPage;
use crate::page;
use crate::parties::{Parties, PartyPage};
use crate::payments_page::{CollectionsPage, DisbursementsPage, PaymentPage};
use crate::payroll_page::{EmployeePage, PayrollPage};
use crate::period_end_page::PeriodEndPage;
use crate::print_trial::PrintTrial;
use crate::problems;
use crate::production_page::{ProductionEntryPage, ProductionPage};
use crate::products::{ProductPage, Products};
use crate::purchases_page::{PurchaseInvoicePage, PurchaseList};
use crate::quotes_page::{QuotePage, QuotesList};
use crate::rates_page::RatesPage;
use crate::reminders_page::RemindersPage;
use crate::reports_page::{ReportPage, ReportsIndex};
use crate::sales_invoice::SalesInvoicePage;
use crate::sales_list::SalesList;
use crate::settings_page::SettingsPage;
use crate::setup_page::SetupPage;
use crate::shell::Shell;
use crate::stock_entry_page::StockEntryPage;
use crate::stock_ops_pages::{
    PendingSales, StockCountPage, StockCounts, StockIssueNew, StockIssues,
};
use crate::stock_page::StockPage;
use crate::transfer_page::TransferPage;
use crate::ui::{Guard, ToastView, Toasts, Unsaved};
use crate::update_page::UpdatePage;
use crate::users::{Roles, UserPage, Users};
use crate::weekly_page::WeeklyPage;

/// Oturumun arayüzdeki durumu. Bağlam (context) olarak paylaşılır.
#[derive(Clone, Copy)]
pub struct Session {
    /// Oturumu açık kullanıcı; yoksa `None`.
    pub user: RwSignal<Option<CurrentUser>>,
    /// Bağlanılan sunucu canlı mı, test mi.
    pub environment: RwSignal<Environment>,
    /// Firmanın adı ve logosu: giriş ekranında ve menüde.
    pub branding: RwSignal<Branding>,
    /// Oturum, kullanıcı çalışırken bitti (uzun süre kullanılmadı). Sayfa kapanmaz: çerçeve
    /// yerinde yeniden giriş ister (`shell::ReLogin`), formdaki bilgi kaybolmaz.
    pub expired: RwSignal<bool>,
}

impl Session {
    /// Firmanın adını ve logosunu sunucudan yeniden okur (ayarlar ya da logo değişince).
    pub fn refresh_branding(self) {
        spawn_local(async move {
            if let Ok(branding) = api::branding().await {
                // Sekme başlığı firma adını buradan alır (`page::install_title`).
                self.branding.set(branding);
            }
        });
    }
}

#[derive(Clone, PartialEq)]
enum Startup {
    Checking,
    Ready,
    Failed(String),
}

#[component]
pub fn App() -> impl IntoView {
    let session = Session {
        user: RwSignal::new(None),
        environment: RwSignal::new(Environment::Live),
        branding: RwSignal::new(Branding::default()),
        expired: RwSignal::new(false),
    };
    provide_context(session);
    provide_context(Toasts::new());
    Unsaved::install();
    problems::install_retry();
    // Sunucu "oturum yok" derse: giriş yapmış kullanıcı için oturum bitmiştir. Açılıştaki ilk
    // soruda (kullanıcı henüz yok) bir şey olmaz; giriş ekranı açılır.
    api::on_session_end(move || {
        if session.user.with_untracked(Option::is_some) {
            session.expired.set(true);
        }
    });
    page::install_title(session);
    // Hiç kullanıcı yok: giriş ekranı yerine ilk yöneticinin formu açılır.
    let needs_admin = RwSignal::new(false);

    // Sayfa açılırken sunucuya sorulur: hangi ortam, oturum sürüyor mu, kullanıcı var mı?
    let startup = RwSignal::new(Startup::Checking);
    session.refresh_branding();
    spawn_local(async move {
        let health = match api::health().await {
            Ok(health) => health,
            Err(error) => return startup.set(Startup::Failed(error.message())),
        };
        session.environment.set(health.environment);
        let user = match api::me().await {
            Ok(user) => user,
            Err(error) => return startup.set(Startup::Failed(error.message())),
        };
        if user.is_none() {
            match api::setup_status().await {
                Ok(status) => needs_admin.set(status.needs_admin),
                Err(error) => return startup.set(Startup::Failed(error.message())),
            }
        }
        session.user.set(user);
        startup.set(Startup::Ready);
    });

    // Sayfa en az ekran yüksekliğindedir; şerit (varsa) üstte durur, içerik kalanı doldurur.
    view! {
        <div class="flex min-h-screen flex-col">
        <Show when=move || session.environment.get() == Environment::Test>
            <div
                role="status"
                class="bg-amber-400 px-4 py-1.5 text-center text-sm font-semibold text-amber-950"
            >
                "TEST ORTAMI: buradaki kayıtlar gerçek değildir"
            </div>
        </Show>
        {move || match startup.get() {
            Startup::Checking => view! { <Notice text="Yükleniyor…".to_owned() /> }.into_any(),
            Startup::Failed(message) => view! { <Notice text=message /> }.into_any(),
            Startup::Ready => {
                view! {
                    <Show
                        when=move || session.user.get().is_some()
                        fallback=move || {
                            if needs_admin.get() {
                                view! { <FirstAdmin done=needs_admin /> }.into_any()
                            } else {
                                view! { <Login /> }.into_any()
                            }
                        }
                    >
                        <Router>
                            <Routes fallback=|| view! { <Notice text="Sayfa bulunamadı.".to_owned() /> }>
                                // Bütün sayfalar çerçevenin (menü + üst çubuk) içinde açılır.
                                <ParentRoute path=path!("") view=Shell>
                                    <Route path=path!("") view=Home />
                                    // İzin isteyen sayfalar `Guard` ile sarılır: menüde görünmeyen
                                    // sayfaya adresle gelen, sayfanın yerine nedenini okur.
                                    <Route path=path!("teklifler") view=QuotesList />
                                    <Route path=path!("teklifler/:id") view=QuotePage />
                                    <Route path=path!("satis") view=SalesList />
                                    <Route path=path!("satis/:id") view=SalesInvoicePage />
                                    <Route path=path!("hazirlik/:id") view=PickingPage />
                                    <Route path=path!("teslimat") view=DeliveriesPage />
                                    <Route path=path!("raporlar") view=ReportsIndex />
                                    <Route path=path!("raporlar/:key") view=ReportPage />
                                    <Route path=path!("eski-faturalar") view=LegacyInvoiceList />
                                    <Route path=path!("eski-faturalar/:id") view=LegacyInvoicePage />
                                    <Route path=path!("alis") view=PurchaseList />
                                    <Route path=path!("alis/:id") view=PurchaseInvoicePage />
                                    <Route path=path!("ithalat") view=ImportList />
                                    <Route path=path!("ithalat/:id") view=ImportFilePage />
                                    <Route path=path!("tahsilat") view=CollectionsPage />
                                    <Route path=path!("tahsilat/:id") view=PaymentPage />
                                    <Route path=path!("odemeler") view=DisbursementsPage />
                                    <Route path=path!("odemeler/:id") view=PaymentPage />
                                    <Route path=path!("odeme/:id") view=PaymentPage />
                                    <Route path=path!("cekler") view=ChequesPage />
                                    <Route path=path!("vade") view=DuesPage />
                                    <Route path=path!("acilis-kalemi/:id") view=OpeningItemPage />
                                    <Route path=path!("hatirlatmalar") view=RemindersPage />
                                    <Route path=path!("hesap-hareketleri/:id") view=AccountMovementsPage />
                                    <Route path=path!("giderler") view=ExpensesPage />
                                    <Route path=path!("giderler/:id") view=ExpensePage />
                                    <Route path=path!("demirbaslar") view=FixedAssetsPage />
                                    <Route path=path!("demirbaslar/:id") view=FixedAssetPage />
                                    <Route path=path!("krediler") view=|| view! { <Guard permission=Permission::CostView><LoansPage /></Guard> } />
                                    <Route path=path!("krediler/:id") view=|| view! { <Guard permission=Permission::CostView><LoanPage /></Guard> } />
                                    <Route path=path!("uretim") view=ProductionPage />
                                    <Route path=path!("uretim/:id") view=ProductionEntryPage />
                                    <Route path=path!("haftalik-ozet") view=WeeklyPage />
                                    <Route path=path!("personel") view=PayrollPage />
                                    <Route path=path!("personel/:id") view=EmployeePage />
                                    <Route path=path!("urunler") view=Products />
                                    <Route path=path!("urunler/:id") view=ProductPage />
                                    <Route path=path!("urunler/:id/duzenle") view=ProductPage />
                                    <Route path=path!("cariler") view=Parties />
                                    <Route path=path!("cariler/:id") view=PartyPage />
                                    <Route path=path!("cariler/:id/duzenle") view=PartyPage />
                                    <Route path=path!("kasa-banka") view=MoneyAccounts />
                                    <Route path=path!("kasa-banka/:id") view=MoneyAccountPage />
                                    <Route path=path!("kasa-banka/:id/duzenle") view=MoneyAccountPage />
                                    <Route path=path!("stok") view=StockPage />
                                    <Route path=path!("stok/giris") view=StockEntryPage />
                                    <Route path=path!("sayim") view=StockCounts />
                                    <Route path=path!("sayim/:id") view=StockCountPage />
                                    <Route path=path!("stok-cikis") view=StockIssues />
                                    <Route path=path!("stok-cikis/yeni") view=StockIssueNew />
                                    <Route path=path!("bekleyen") view=PendingSales />
                                    <Route path=path!("kurlar") view=RatesPage />
                                    <Route path=path!("ayarlar") view=SettingsPage />
                                    <Route path=path!("gelen-faturalar") view=IncomingPage />
                                    <Route path=path!("gelen-faturalar/:code") view=IncomingInvoicePage />
                                    <Route path=path!("e-fatura") view=|| view! { <Guard permission=Permission::SettingsEdit><EInvoicePage /></Guard> } />
                                    <Route path=path!("kurulum") view=|| view! { <Guard permission=Permission::SettingsEdit><SetupPage /></Guard> } />
                                    <Route path=path!("gecmis") view=|| view! { <Guard permission=Permission::AuditView><AuditFeed /></Guard> } />
                                    <Route path=path!("kullanicilar") view=|| view! { <Guard permission=Permission::UserManage><Users /></Guard> } />
                                    <Route path=path!("kullanicilar/:id") view=|| view! { <Guard permission=Permission::UserManage><UserPage /></Guard> } />
                                    <Route path=path!("roller") view=|| view! { <Guard permission=Permission::UserManage><Roles /></Guard> } />
                                    <Route path=path!("kdv") view=VatPage />
                                    <Route path=path!("matbu") view=FormsPage />
                                    <Route path=path!("musavir-paketi") view=|| view! { <Guard permission=Permission::CostView><AccountantPackagePage /></Guard> } />
                                    <Route path=path!("donem-sonu") view=PeriodEndPage />
                                    <Route path=path!("aktarim") view=|| view! { <Guard permission=Permission::SettingsEdit><TransferPage /></Guard> } />
                                    <Route path=path!("eski-program") view=|| view! { <Guard permission=Permission::SettingsEdit><OldProgramPage /></Guard> } />
                                    <Route path=path!("acilis") view=|| view! { <Guard permission=Permission::SettingsEdit><OpeningPage /></Guard> } />
                                    <Route path=path!("guncelleme") view=|| view! { <Guard permission=Permission::SettingsEdit><UpdatePage /></Guard> } />
                                    <Route path=path!("yedek") view=|| view! { <Guard permission=Permission::SettingsEdit><BackupPage /></Guard> } />
                                    <Route path=path!("hata-kayitlari") view=|| view! { <Guard permission=Permission::SettingsEdit><ErrorsPage /></Guard> } />
                                    <Route path=path!("verileri-sil") view=|| view! { <Guard permission=Permission::SettingsEdit><ErasePage /></Guard> } />
                                    <Route path=path!("baski-denemesi") view=PrintTrial />
                                    <Route path=path!("*any") view=NotFound />
                                </ParentRoute>
                            </Routes>
                        </Router>
                    </Show>
                }
                    .into_any()
            }
        }}
        <ToastView />
        </div>
    }
}

/// Ekranın ortasında tek satırlık bilgi.
#[component]
fn Notice(text: String) -> impl IntoView {
    view! {
        <main class="flex flex-1 items-center justify-center p-6">
            <p class="text-slate-600">{text}</p>
        </main>
    }
}
