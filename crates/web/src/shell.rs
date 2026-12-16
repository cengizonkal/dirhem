//! Giriş sonrası çerçeve: solda menü, üstte arama ve "Yardım", ortada sayfa. İlk bağlantı
//! "Ana içeriğe geç"tir (`page::SkipLink`).
//!
//! Dar ekranda (telefon) üst çubukta menü düğmesi, arama ve "Yardım" kalır; kullanıcının adı ve
//! "Çıkış" açılan menünün altına iner. Böylece arama kutusu kullanılabilir genişlikte kalır.
//!
//! Üst çubuk ve (geniş ekranda) menü sayfa kayarken yerinde durur: arama, "Yardım" ve menü
//! uzun sayfanın ortasında da elin altındadır. Menüde yalnızca bulunulan sayfanın grubu ile
//! kullanıcının kendi açtığı gruplar açıktır; gezdikçe menü uzamaz.
//!
//! Kayıt bekleyen gelen e-Fatura varsa, sayısı menüde rozet olarak görünür (MoJ "notification
//! badge"): "Gelen e-Faturalar" satırında, grup kapalıysa "Alış" başlığında, telefonda menü
//! düğmesinde nokta. Sayı her sayfa değişiminde ve gelen fatura sayfasındaki her işten sonra
//! ([`incoming_badge_refresh`]) yeniden sorulur.

use dirhem_api_types::{CurrentUser, EInvoiceAlerts, Health, HealthStatus, Permission};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{A, Outlet};

use crate::api;
use crate::app::Session;
use crate::help::{HelpButton, HelpPanel};
use crate::login::ReLogin;
use crate::page::{self, SkipLink};
use crate::search::GlobalSearch;
use crate::ui::UnsavedBar;

/// Menü satırı. `needs` verilen satır yalnızca o izni olana görünür.
struct Item {
    label: &'static str,
    href: &'static str,
    needs: Option<Permission>,
}

const fn link(label: &'static str, href: &'static str) -> Item {
    Item {
        label,
        href,
        needs: None,
    }
}

const fn guarded(label: &'static str, href: &'static str, needs: Permission) -> Item {
    Item {
        label,
        href,
        needs: Some(needs),
    }
}

/// Açılıp kapanan menü grubu.
struct Group {
    /// Açık grupların hatırlanması için kalıcı ad.
    key: &'static str,
    label: &'static str,
    icon: Icon,
    items: &'static [Item],
}

/// Grup başlıklarının simgeleri (20 × 20, çizgi).
#[derive(Clone, Copy)]
enum Icon {
    Home,
    Bell,
    Sales,
    Purchases,
    Stock,
    Money,
    Reports,
    Settings,
}

/// Her zaman görünen satırlar.
const TOP: &[Item] = &[
    link("Ana sayfa", "/"),
    link("Hatırlatmalar", "/hatirlatmalar"),
];

/// Gruplar, günlük kullanım sırasıyla.
const GROUPS: &[Group] = &[
    Group {
        key: "satis",
        label: "Satış",
        icon: Icon::Sales,
        items: &[
            link("Satış faturaları", "/satis"),
            link("Teklifler", "/teklifler"),
            link("Tahsilatlar", "/tahsilat"),
            link("Teslimat", "/teslimat"),
            link("Çekler", "/cekler"),
            link("Stoğu bekleyen satışlar", "/bekleyen"),
            link("Eski faturalar", "/eski-faturalar"),
        ],
    },
    Group {
        key: "alis",
        label: "Alış",
        icon: Icon::Purchases,
        items: &[
            link("Alış faturaları", "/alis"),
            link("Gelen e-Faturalar", INCOMING_HREF),
            link("İthalat dosyaları", "/ithalat"),
            link("Ödemeler", "/odemeler"),
        ],
    },
    Group {
        key: "stok",
        label: "Stok",
        icon: Icon::Stock,
        items: &[
            link("Ürünler", "/urunler"),
            link("Stok durumu", "/stok"),
            link("Sayım", "/sayim"),
            link("Üretim", "/uretim"),
            link("Hediye ve imha", "/stok-cikis"),
        ],
    },
    Group {
        key: "para",
        label: "Cariler ve para",
        icon: Icon::Money,
        items: &[
            link("Cariler", "/cariler"),
            link("Vade ve bakiyeler", "/vade"),
            link("Kasa ve banka", "/kasa-banka"),
            guarded("Krediler", "/krediler", Permission::CostView),
            link("Giderler", "/giderler"),
            guarded("Personel", "/personel", Permission::PayrollManage),
            link("Demirbaşlar", "/demirbaslar"),
            link("Kurlar", "/kurlar"),
        ],
    },
    Group {
        key: "raporlar",
        label: "Raporlar ve ay sonu",
        icon: Icon::Reports,
        items: &[
            link("Raporlar", "/raporlar"),
            link("Haftalık özet", "/haftalik-ozet"),
            link("KDV ve dönem kilidi", "/kdv"),
            // Paket mizan içerir: maliyeti görebilen açar.
            guarded("Müşavir paketi", "/musavir-paketi", Permission::CostView),
            guarded("Dönem sonu", "/donem-sonu", Permission::PeriodLock),
            link("Matbu formlar", "/matbu"),
        ],
    },
    Group {
        key: "ayarlar",
        label: "Ayarlar",
        icon: Icon::Settings,
        items: &[
            guarded("Firma ayarları", "/ayarlar", Permission::SettingsEdit),
            guarded("e-Fatura", "/e-fatura", Permission::SettingsEdit),
            guarded("Kullanıcılar", "/kullanicilar", Permission::UserManage),
            guarded("Roller ve izinler", "/roller", Permission::UserManage),
            guarded("Değişiklik geçmişi", "/gecmis", Permission::AuditView),
            guarded("Aktarım", "/aktarim", Permission::SettingsEdit),
            guarded(
                "Eski programdan aktarım",
                "/eski-program",
                Permission::SettingsEdit,
            ),
            guarded("Açılış (geçiş günü)", "/acilis", Permission::SettingsEdit),
            guarded("Güncelleme", "/guncelleme", Permission::SettingsEdit),
            guarded("Yedek", "/yedek", Permission::SettingsEdit),
            guarded(
                "Hata kayıtları",
                "/hata-kayitlari",
                Permission::SettingsEdit,
            ),
            guarded("Verileri sil", "/verileri-sil", Permission::SettingsEdit),
            link("Baskı denemesi", "/baski-denemesi"),
        ],
    },
];

/// Gelen e-Faturalar sayfası: menüdeki satırı rozet taşır.
const INCOMING_HREF: &str = "/gelen-faturalar";

/// Menüdeki gelen e-Fatura satırının durumu: `None` satırı gizler (e-Fatura hesabı yazılmadı,
/// bekleyen fatura da yok), `Some(n)` kayıt bekleyen fatura sayısıdır. Tedarikçinin iptal ettiği
/// kayıtlı fatura da bekleyen sayılır: kullanıcı kaydı iptal edecek.
fn incoming_count(alerts: &EInvoiceAlerts) -> Option<u32> {
    let cancelled = u32::try_from(alerts.incoming_cancelled.len()).unwrap_or(u32::MAX);
    let waiting = alerts.incoming_waiting.saturating_add(cancelled);
    (alerts.incoming || waiting > 0).then_some(waiting)
}

/// Rozetin sayısını yeniden sordurur (`Shell` bağlamda verir).
#[derive(Clone, Copy)]
struct IncomingBadge(RwSignal<u32>);

/// Menüdeki sayıyı yeniden sorduran işlev. Gelen fatura kaydedilince, kaydedilmeyince, yeniden
/// kayda alınınca ya da Maliye'den yeniden okununca çağrılır: sayfa adresi değişmediği için sayı
/// kendiliğinden sorulmaz. Bileşen kurulurken alınır; bağlam sonradan, işin içinde okunamaz.
pub fn incoming_badge_refresh() -> impl Fn() + Copy + 'static {
    let signal = use_context::<IncomingBadge>().map(|IncomingBadge(signal)| signal);
    move || {
        if let Some(signal) = signal {
            signal.update(|n| *n = n.wrapping_add(1));
        }
    }
}

/// Menüdeki sayı rozeti. Ekran okuyucu "3 kayıt bekliyor" diye okur. Sayı yoksa çizilmez.
fn count_badge(count: Option<u32>) -> Option<impl IntoView> {
    let count = count.filter(|count| *count > 0)?;
    Some(view! {
        <span class="inline-flex h-5 min-w-5 shrink-0 items-center justify-center rounded-full bg-red-700 px-1.5 text-xs font-semibold tabular-nums text-white">
            {count.to_string()}
            <span class="sr-only">" kayıt bekliyor"</span>
        </span>
    })
}

/// Menüdeki bütün adresler (yardım metinlerinin eksiksizliği bunlarla denenir).
#[cfg(test)]
pub(crate) fn menu_hrefs() -> Vec<&'static str> {
    TOP.iter()
        .chain(GROUPS.iter().flat_map(|group| group.items.iter()))
        .map(|item| item.href)
        .collect()
}

fn allowed(user: Option<&CurrentUser>, item: &Item) -> bool {
    match item.needs {
        None => true,
        Some(permission) => user.is_some_and(|u| u.can(permission)),
    }
}

/// Adres bu satırın sayfası mı (alt sayfalar dahil: `/satis/…` → Faturalar).
fn is_current(path: &str, href: &str) -> bool {
    if href == "/" {
        return path == "/";
    }
    path == href
        || path
            .strip_prefix(href)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Adresin ait olduğu grup.
fn group_of(path: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .find(|g| g.items.iter().any(|i| is_current(path, i.href)))
        .map(|g| g.key)
}

/// Alt bilgideki sürüm: GitHub'daki etiketi ve derlendiği commit (`v20261125-135103 · commit
/// e219e6a`). Geliştirme makinesinde commit yoktur.
fn version_label(health: &Health) -> String {
    match &health.commit {
        Some(commit) => format!("v{} · commit {commit}", health.version),
        None => format!("v{}", health.version),
    }
}

/// Kullanıcının kendi açtığı (sabitlediği) gruplar. Eski `dirhem.menu.open` anahtarı gezilen
/// her grubu tutuyordu; okunmaz.
const STORAGE_KEY: &str = "dirhem.menu.pinned";

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

/// Kullanıcının açık bıraktığı gruplar; ilk girişte yalnızca Satış açıktır.
fn stored_pinned() -> Vec<String> {
    match storage().and_then(|s| s.get_item(STORAGE_KEY).ok().flatten()) {
        Some(text) => text
            .split(',')
            .filter(|k| !k.is_empty())
            .map(str::to_owned)
            .collect(),
        None => vec!["satis".to_owned()],
    }
}

fn store_pinned(pinned: &[String]) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(STORAGE_KEY, &pinned.join(","));
    }
}

fn icon_view(icon: Icon) -> impl IntoView {
    let paths: &[&str] = match icon {
        Icon::Home => &["M3 9.5 10 3l7 6.5", "M5 8v9h4v-5h2v5h4V8"],
        Icon::Bell => &[
            "M10 3a4.5 4.5 0 0 0-4.5 4.5v3L4 13.5h12l-1.5-3v-3A4.5 4.5 0 0 0 10 3z",
            "M8.5 16a1.5 1.5 0 0 0 3 0",
        ],
        Icon::Sales => &[
            "M5 2.5h7l3 3v12H5z",
            "M12 2.5v3h3",
            "M7.5 9h5M7.5 12h5M7.5 15h3",
        ],
        Icon::Purchases => &[
            "M2.5 5.5h9v8h-9z",
            "M11.5 8.5h3l3 3v2h-6",
            "M5.5 16.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM14.5 16.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z",
        ],
        Icon::Stock => &["M10 2.5 17 6v8l-7 3.5L3 14V6z", "M3 6l7 3.5L17 6M10 9.5v8"],
        Icon::Money => &["M2.5 6h15v10h-15z", "M2.5 9h15", "M13 12.5h2"],
        Icon::Reports => &["M4 16.5V11M10 16.5V4M16 16.5V8", "M2.5 17.5h15"],
        Icon::Settings => &[
            "M3 5.5h8M15 5.5h2M3 10h2M9 10h8M3 14.5h6M13 14.5h4",
            "M13 7.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM7 12a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM11 16.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4z",
        ],
    };
    view! {
        <svg
            viewBox="0 0 20 20"
            class="h-5 w-5 shrink-0"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {paths.iter().map(|d| view! { <path d=*d /> }).collect_view()}
        </svg>
    }
}

const ITEM: &str = "flex items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-100 aria-[current=page]:bg-sky-50 aria-[current=page]:text-sky-800";
const SUB_ITEM: &str = "flex items-center gap-2 rounded-lg py-1.5 pl-11 pr-3 text-sm text-slate-700 hover:bg-slate-100 aria-[current=page]:bg-sky-50 aria-[current=page]:font-medium aria-[current=page]:text-sky-800";

/// Sol menü: üstte her zaman görünen satırlar, altında açılıp kapanan gruplar.
#[component]
fn Menu(menu_open: RwSignal<bool>, incoming: Memo<Option<u32>>) -> impl IntoView {
    let session = expect_context::<Session>();
    let location = leptos_router::hooks::use_location();
    // Açık gruplar: kullanıcının kendi açtıkları (hatırlanır) ve bulunulan sayfanın grubu
    // (hatırlanmaz: başka gruba geçince kapanır).
    let pinned = RwSignal::new(stored_pinned());
    let current = RwSignal::new(None::<&'static str>);
    Effect::new(move |_| {
        current.set(location.pathname.with(|path| group_of(path)));
    });
    let toggle = move |key: &'static str| {
        let was_open = pinned.with_untracked(|p| p.iter().any(|k| k == key))
            || current.get_untracked() == Some(key);
        if was_open {
            pinned.update(|p| p.retain(|k| k != key));
            // Bulunulan sayfanın grubu da kapatılabilir; o gruptan bir sayfaya gidince açılır.
            if current.get_untracked() == Some(key) {
                current.set(None);
            }
        } else {
            pinned.update(|p| p.push(key.to_owned()));
        }
        pinned.with_untracked(|p| store_pinned(p));
    };
    // Telefonda bir sayfaya gidince menü kapanır.
    let close = move |_| menu_open.set(false);

    let top = move || {
        session.user.with(|user| {
            TOP.iter()
                .filter(|item| allowed(user.as_ref(), item))
                .map(|item| {
                    let icon = match item.href {
                        "/" => Icon::Home,
                        _ => Icon::Bell,
                    };
                    view! {
                        <li on:click=close>
                            <A href=item.href exact=item.href == "/" attr:class=ITEM>
                                {icon_view(icon)}
                                {item.label}
                            </A>
                        </li>
                    }
                })
                .collect_view()
        })
    };
    let groups = move || {
        session.user.with(|user| {
            GROUPS
                .iter()
                .filter_map(|group| {
                    let items: Vec<&'static Item> =
                        group.items.iter().filter(|i| allowed(user.as_ref(), i)).collect();
                    if items.is_empty() {
                        return None;
                    }
                    let key = group.key;
                    let is_open = move || {
                        current.get() == Some(key) || pinned.with(|p| p.iter().any(|k| k == key))
                    };
                    let has_current = move || {
                        location.pathname.with(|p| group_of(p) == Some(key))
                    };
                    let list_id = format!("menu-{key}");
                    // Grup kapalıyken rozet başlıkta görünür; açıkken satırda.
                    let holds_badge = items.iter().any(|item| item.href == INCOMING_HREF);
                    let header_badge = move || {
                        count_badge(incoming.get().filter(|_| holds_badge && !is_open()))
                    };
                    Some(view! {
                        <li class="pt-1">
                            <button
                                type="button"
                                class="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-semibold hover:bg-slate-100"
                                class=("text-sky-800", has_current)
                                class=("text-slate-800", move || !has_current())
                                aria-expanded=move || is_open().to_string()
                                aria-controls=list_id.clone()
                                on:click=move |_| toggle(key)
                            >
                                {icon_view(group.icon)}
                                <span class="flex-1 text-left">{group.label}</span>
                                {header_badge}
                                <svg
                                    viewBox="0 0 20 20"
                                    class="h-4 w-4 shrink-0 text-slate-400 transition-transform"
                                    class=("rotate-90", is_open)
                                    fill="none"
                                    stroke="currentColor"
                                    stroke-width="2"
                                    stroke-linecap="round"
                                    stroke-linejoin="round"
                                    aria-hidden="true"
                                >
                                    <path d="M7.5 5l5 5-5 5" />
                                </svg>
                            </button>
                            <ul id=list_id class="mt-0.5 space-y-0.5" class=("hidden", move || !is_open())>
                                {items
                                    .into_iter()
                                    .map(|item| {
                                        let badged = item.href == INCOMING_HREF;
                                        let hidden = move || badged && incoming.get().is_none();
                                        let badge = move || count_badge(incoming.get().filter(|_| badged));
                                        view! {
                                            <li on:click=close class=("hidden", hidden)>
                                                <A href=item.href attr:class=SUB_ITEM>
                                                    <span class="min-w-0 flex-1">{item.label}</span>
                                                    {badge}
                                                </A>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </li>
                    })
                })
                .collect_view()
        })
    };

    view! {
        <ul class="flex-1 space-y-0.5 overflow-y-auto px-3 pb-4">
            {top}
            <li class="mx-3 my-2 border-t border-slate-100" aria-hidden="true"></li>
            {groups}
        </ul>
    }
}

/// Menünün başı: firmanın logosu ve kısa adı. Logo varsa ad logonun altında, küçük yazar (geniş
/// logonun yanında ad sığmaz). Logo yoksa Dirhem'in logosu, firma adı yoksa "Dirhem" yazar.
#[component]
fn MenuBrand() -> impl IntoView {
    let session = expect_context::<Session>();
    move || {
        let branding = session.branding.get();
        let name = branding.name.unwrap_or_else(|| "Dirhem".to_owned());
        let title = name.clone();
        match branding.logo_url {
            Some(src) => view! {
                <span class="flex min-w-0 flex-col items-start gap-1">
                    <img src=src alt="" class="h-9 max-w-[12rem] object-contain" />
                    <span class="max-w-full truncate text-sm" title=title>{name}</span>
                </span>
            }
            .into_any(),
            None => view! {
                <img src="/logo.svg" alt="" class="h-7 w-7 shrink-0" />
                <span class="min-w-0 truncate" title=title>{name}</span>
            }
            .into_any(),
        }
    }
}

#[component]
pub fn Shell() -> impl IntoView {
    let session = expect_context::<Session>();
    let user = move || session.user.get();
    // Telefonda menü kapalı başlar ve düğmeyle açılır; geniş ekranda hep görünür.
    let menu_open = RwSignal::new(false);
    // Sayfanın yardımı: üst çubuktaki "Yardım" açar, sağdan kayarak gelir (`help.rs`).
    let help_open = RwSignal::new(false);

    let logout = move |_| {
        spawn_local(async move {
            // Sunucuya ulaşılamasa da arayüz giriş ekranına döner; oturum sunucuda süresi dolunca düşer.
            let _ = api::logout().await;
            session.expired.set(false);
            session.user.set(None);
        });
    };

    let server = LocalResource::new(api::health);
    // Kayıt bekleyen gelen e-Faturalar: her sayfa değişiminde ve gelen fatura sayfasının
    // işlerinden sonra yeniden sorulur. Yeni soru sürerken eski sayı yerinde kalır.
    let location = leptos_router::hooks::use_location();
    let changed = RwSignal::new(0_u32);
    provide_context(IncomingBadge(changed));
    let alerts = LocalResource::new(move || {
        location.pathname.track();
        changed.track();
        api::e_invoice_alerts()
    });
    let incoming = Memo::new(move |_| {
        alerts
            .get()
            .and_then(Result::ok)
            .and_then(|found| incoming_count(&found))
    });
    page::focus_main_on_navigation();
    page::install_save_shortcut();

    view! {
        <div class="flex flex-1">
            <SkipLink />
            <ReLogin />
            <Show when=move || menu_open.get()>
                <button
                    type="button"
                    aria-label="Menüyü kapat"
                    class="fixed inset-0 z-[35] bg-slate-900/40 md:hidden"
                    on:click=move |_| menu_open.set(false)
                ></button>
            </Show>

            <nav
                aria-label="Ana menü"
                class="fixed inset-y-0 left-0 z-40 flex w-60 shrink-0 flex-col border-r border-slate-200 bg-white transition-transform md:sticky md:top-0 md:z-auto md:h-screen md:translate-x-0 md:self-start print:hidden"
                class=("-translate-x-full", move || !menu_open.get())
            >
                // Logo ana sayfaya götürür; telefonda menü de kapanır.
                <div class="px-3 pt-2 pb-2" on:click=move |_| menu_open.set(false)>
                    <A
                        href="/"
                        attr:title="Ana sayfa"
                        attr:class="flex items-center gap-2 rounded-lg px-2 py-2 text-lg font-semibold tracking-tight hover:bg-slate-50"
                    >
                        <MenuBrand />
                    </A>
                </div>
                <Menu menu_open incoming />
                // Dar ekranda kullanıcı ve çıkış burada; geniş ekranda üst çubukta.
                <div class="flex items-center justify-between gap-3 border-t border-slate-200 px-5 py-3 text-sm md:hidden">
                    <span class="min-w-0 leading-tight">
                        <span class="block truncate font-medium">
                            {move || user().map(|u| u.display_name)}
                        </span>
                        <span class="block truncate text-slate-500">{move || user().map(|u| u.role)}</span>
                    </span>
                    <button
                        type="button"
                        on:click=logout
                        class="shrink-0 rounded-lg border border-slate-300 px-3 py-1.5 font-medium hover:bg-slate-50"
                    >
                        "Çıkış"
                    </button>
                </div>
            </nav>

            // Yardım açıkken geniş ekranda sayfa sola daralır; panel yanında durur, hiçbir yeri
            // örtmez. Daha dar ekranda panel sayfanın üstüne gelir.
            <div
                class="flex min-w-0 flex-1 flex-col xl:transition-[margin] xl:duration-200"
                class=("xl:mr-96", move || help_open.get())
            >
                <header class="sticky top-0 z-30 flex items-center gap-3 border-b border-slate-200 bg-white px-4 py-3 sm:px-6 print:hidden">
                    // Bekleyen gelen e-Fatura varsa düğmede kırmızı nokta: sayı menüde yazar.
                    <button
                        type="button"
                        aria-label="Menü"
                        class="relative -ml-1 rounded-lg p-2 hover:bg-slate-100 md:hidden"
                        on:click=move |_| menu_open.update(|open| *open = !*open)
                    >
                        {move || {
                            incoming.get().filter(|count| *count > 0).map(|_| view! {
                                <span
                                    class="absolute top-1 right-1 h-2.5 w-2.5 rounded-full bg-red-700 ring-2 ring-white"
                                    aria-hidden="true"
                                ></span>
                            })
                        }}
                        <svg
                            viewBox="0 0 20 20"
                            class="h-5 w-5"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linecap="round"
                            aria-hidden="true"
                        >
                            <path d="M3 5h14M3 10h14M3 15h14" />
                        </svg>
                    </button>
                    <A
                        href="/"
                        attr:aria-label="Ana sayfa"
                        attr:class="shrink-0 rounded-lg p-1 hover:bg-slate-100 md:hidden"
                    >
                        {move || match session.branding.get().logo_url {
                            Some(src) => view! { <img src=src alt="" class="h-6 max-w-[5rem] object-contain" /> }.into_any(),
                            None => view! { <img src="/logo.svg" alt="" class="h-6 w-6" /> }.into_any(),
                        }}
                    </A>
                    <div class="min-w-0 flex-1">
                        <GlobalSearch />
                    </div>
                    <HelpButton open=help_open />
                    <div class="hidden shrink-0 items-center gap-3 text-sm md:flex">
                        <span class="text-right leading-tight">
                            <span class="block font-medium">
                                {move || user().map(|u| u.display_name)}
                            </span>
                            <span class="block text-slate-500">{move || user().map(|u| u.role)}</span>
                        </span>
                        <button
                            type="button"
                            on:click=logout
                            class="rounded-lg border border-slate-300 px-3 py-1.5 font-medium hover:bg-slate-50"
                        >
                            "Çıkış"
                        </button>
                    </div>
                </header>

                // Odak buraya "Ana içeriğe geç" ile ve sayfa değişince gelir (`page.rs`); çerçeve
                // çizilmez.
                <main
                    id=page::MAIN_ID
                    class="flex-1 p-4 outline-none sm:p-6"
                    on:blur=move |_| page::release_main()
                >
                    <Outlet />
                </main>
                <UnsavedBar />

                <footer class="border-t border-slate-200 px-4 py-2 text-xs text-slate-600 sm:px-6">
                    {move || match server.get() {
                        None => "Sunucu denetleniyor…".to_owned(),
                        Some(Ok(health)) if health.status == HealthStatus::Ok => {
                            format!("Sunucu sürümü {}", version_label(&health))
                        }
                        Some(Ok(health)) => {
                            format!("Sunucu sürümü {} · veritabanına ulaşılamıyor", version_label(&health))
                        }
                        Some(Err(error)) => error.message(),
                    }}
                </footer>
            </div>
            <HelpPanel open=help_open />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use dirhem_api_types::IncomingAlert;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_incoming_line_shows_only_when_invoices_are_read_or_waiting() {
        let mut alerts = EInvoiceAlerts::default();
        assert_eq!(incoming_count(&alerts), None);
        alerts.incoming = true;
        assert_eq!(incoming_count(&alerts), Some(0));
        alerts.incoming_waiting = 2;
        alerts.incoming_cancelled.push(IncomingAlert {
            code: Uuid::nil(),
            number: "A-1".to_owned(),
            seller_title: "Tedarikçi".to_owned(),
        });
        assert_eq!(incoming_count(&alerts), Some(3));
        // Hesap silinse de bekleyen fatura menüde kalır.
        alerts.incoming = false;
        assert_eq!(incoming_count(&alerts), Some(3));
    }
}
