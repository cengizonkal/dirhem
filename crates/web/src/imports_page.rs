//! İthalat dosyaları (Faz 2 3.5): dosya, bağlı faturalar, ön ödemeler, masraflar, mal girişi,
//! gümrüklenmiş parti maliyetleri ve kapanış.
//!
//! Pencere (modal) yok: dosya bilgileri, masraf ve mal girişi formları dosyanın sayfasında, ilgili
//! düğmenin altında açılır (aynı anda yalnızca biri); silme ve kapatma onay ister.

use dirhem_api_types::{
    AllocationBasis, DocumentStatus, ImportCost, ImportCostInput, ImportCostKind, ImportFile,
    ImportFileInput, ImportFileSummary, ImportStatus, MoneyAccount,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_buying;
use crate::buying_ui::{
    Attachments, PartyChoice, PartyPicker, SECTION, SMALL_BUTTON, document_badge, failure_text,
    fix_summary, iso, parse_iso, today,
};
use crate::history::CardHistory;
use crate::money_ui::AccountSelect;
use crate::ui::{
    Badge, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, EmptyState, ErrorAlert, Field,
    FilterField, FormErrors, INPUT, LEAD, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON,
    PageHeader, Panel, SECONDARY_BUTTON, TD, TH, THEAD, Toasts, Tone, sized_input,
};

/// Hatası olmayan alan.
fn no_error() -> Signal<Option<String>> {
    Signal::derive(|| None::<String>)
}

fn status_badge(status: ImportStatus) -> impl IntoView {
    let (text, tone) = match status {
        ImportStatus::Open => ("açık", Tone::Warning),
        ImportStatus::Paid => ("ödendi", Tone::Warning),
        ImportStatus::Received => ("mal geldi", Tone::Info),
        ImportStatus::Closed => ("kapandı", Tone::Neutral),
        ImportStatus::Cancelled => ("iptal", Tone::Neutral),
    };
    view! { <Badge text tone /> }
}

const KINDS: [(ImportCostKind, &str); 7] = [
    (ImportCostKind::Freight, "Navlun"),
    (ImportCostKind::Customs, "Gümrük"),
    (ImportCostKind::Transport, "Nakliye"),
    (ImportCostKind::Broker, "Gümrükçü hizmeti"),
    (ImportCostKind::Bank, "Banka masrafı"),
    (ImportCostKind::Other, "Diğer"),
    (ImportCostKind::LumpSum, "Toplu masraf"),
];

fn kind_label(kind: ImportCostKind) -> &'static str {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("Masraf", |(_, label)| label)
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// Sunucunun bir seferde verdiği en çok dosya.
const LIST_LIMIT: usize = 500;

/// Dosyalar kart olarak dizilir; kartın tamamı dosyayı açar.
#[component]
pub fn ImportList() -> impl IntoView {
    let search = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let files = LocalResource::new(move || {
        let (search, status) = (search.get(), status.get());
        async move { api_buying::import_files(search, status).await }
    });
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/ithalat/yeni", Default::default()));
    // Arama ya da süzgeç listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || !search.with(|s| s.trim().is_empty()) || !status.with(String::is_empty);
    let clear = move |_| {
        search.set(String::new());
        status.set(String::new());
    };
    view! {
        <PageHeader
            title="İthalat dosyaları"
            lead="Her sevkiyat için bir dosya: faturalar, ön ödemeler ve masraflar (navlun, gümrük…) bir arada tutulur, malın gümrüklenmiş maliyeti hesaplanır."
            action="Yeni dosya"
            show_action=true
            on_action=open_new
        />
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Dosya no ya da tedarikçi"
                aria-label="Dosyalarda ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-xs")
            />
            <FilterField label="Durum">
                <select
                    class=sized_input("w-44")
                    prop:value=move || status.get()
                    on:change=move |event| status.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    <option value="open">"Açık"</option>
                    <option value="paid">"Ödendi"</option>
                    <option value="received">"Mal geldi"</option>
                    <option value="closed">"Kapandı"</option>
                </select>
            </FilterField>
        </div>
        {move || {
            let list = match files.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu aramaya ve süzgece uyan dosya yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Henüz ithalat dosyası yok."
                            hint="\"Yeni dosya\" ile ilk sevkiyatın dosyasını açın."
                        />
                    }
                        .into_any()
                };
            }
            let count = if list.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} dosya gösteriliyor; aramayı daraltın.")
            } else {
                format!("{} dosya", list.len())
            };
            view! {
                <ul class=CARD_LIST aria-label="İthalat dosyaları">
                    {list.into_iter().map(|file| view! { <FileCard file /> }).collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki dosya: solda numara, durum, tedarikçi ve tarihler; sağda fatura sayısı.
#[component]
fn FileCard(file: ImportFileSummary) -> impl IntoView {
    let cancelled = file.status == ImportStatus::Cancelled;
    let dates = [
        Some(format!("açılış {}", format::date(file.opened_on))),
        file.received_on
            .map(|date| format!("mal geldi {}", format::date(date))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=format!("/ithalat/{}", file.id) attr:class=CARD_LINK>{file.file_no}</A>
                {status_badge(file.status)}
                <p class="mt-0.5 text-sm text-slate-700">{file.supplier_name}</p>
                <p class="mt-0.5 text-xs text-slate-500">{dates}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap text-sm text-slate-600">
                    {format!("{} fatura", file.invoice_count)}
                </p>
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Dosya sayfası
// ---------------------------------------------------------------------------

/// `/ithalat/yeni` ya da `/ithalat/{id}`.
#[component]
pub fn ImportFilePage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/ithalat/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! { <NewFile /> }.into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <Loader id /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Dosya bulunamadı."</p> }.into_any(),
        },
    }
}

#[component]
fn Loader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<ImportFile, String>>);
    spawn_local(async move {
        state.set(Some(
            api_buying::import_file(id).await.map_err(|e| e.message()),
        ));
    });
    let replace = Callback::new(move |file: ImportFile| state.set(Some(Ok(file))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <A href="/ithalat" attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
                "← Dosyalar"
            </A>
        }
        .into_any(),
        Some(Ok(file)) => view! { <FileView file on_changed=replace /> }.into_any(),
    }
}

/// `/ithalat/yeni`: dosya açma sayfası. Açılınca dosyanın sayfasına gider.
#[component]
fn NewFile() -> impl IntoView {
    let navigate = use_navigate();
    let back = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate("/ithalat", Default::default()))
    };
    let saved = Callback::new(move |file: ImportFile| {
        navigate(&format!("/ithalat/{}", file.id), Default::default());
    });
    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Yeni ithalat dosyası"</h1>
            <A href="/ithalat" attr:class="text-sm text-sky-800 hover:underline">"← Dosyalar"</A>
        </div>
        <p class=LEAD>
            "Sevkiyat için dosya açın. Faturalar, ön ödemeler ve masraflar sonra dosyanın sayfasından eklenir."
        </p>
        <section class="mt-4 rounded-xl bg-white shadow-sm">
            <HeaderForm initial=None on_saved=saved on_cancel=back />
        </section>
    }
}

/// Dosyanın başlık alanları: yeni dosyada kendi sayfasında, var olan dosyada sayfanın içinde
/// açılan bölümde.
#[component]
fn HeaderForm(
    initial: Option<ImportFile>,
    on_saved: Callback<ImportFile>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = initial.as_ref().map_or_else(Uuid::now_v7, |f| f.id);
    let is_new = initial.is_none();
    let supplier = RwSignal::new(initial.as_ref().map(|f| PartyChoice {
        id: f.supplier_id,
        name: f.supplier_name.clone(),
        term_days: None,
        currency: None,
    }));
    let opened_on = RwSignal::new(iso(initial.as_ref().map_or_else(today, |f| f.opened_on)));
    let basis = RwSignal::new(
        initial
            .as_ref()
            .map_or(AllocationBasis::Value, |f| f.allocation_basis),
    );
    let notes = RwSignal::new(
        initial
            .as_ref()
            .and_then(|f| f.notes.clone())
            .unwrap_or_default(),
    );
    let general = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    let busy = RwSignal::new(false);
    let submit = move |_| {
        general.set(None);
        let mut client = ClientErrors::default();
        let choice = supplier.get_untracked();
        if choice.is_none() {
            client.add("supplier_id", "Tedarikçi seçin.");
        }
        let date = parse_iso(&opened_on.get_untracked());
        if date.is_none() {
            client.add("opened_on", "Açılış tarihini yazın.");
        }
        let problems = client.0.len();
        errors.set(client.0);
        let (Some(choice), Some(date), 0) = (choice, date, problems) else {
            general.set(Some(fix_summary(problems.max(1))));
            return;
        };
        let notes_text = notes.get_untracked();
        let input = ImportFileInput {
            supplier_id: choice.id,
            opened_on: date,
            allocation_basis: basis.get_untracked(),
            notes: (!notes_text.trim().is_empty()).then(|| notes_text.trim().to_owned()),
        };
        busy.set(true);
        spawn_local(async move {
            match api_buying::save_import_file(id, &input).await {
                Ok(saved) => {
                    toasts.show(format!("İthalat dosyası kaydedildi: {}", saved.file_no));
                    on_saved.run(saved);
                }
                Err(error) => {
                    let fields = error.field_errors().to_vec();
                    general.set(Some(if fields.is_empty() {
                        failure_text(&error)
                    } else {
                        fix_summary(fields.len())
                    }));
                    errors.set(fields);
                }
            }
            busy.set(false);
        });
    };
    view! {
        <div class="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-4">
            <PartyPicker
                label="Tedarikçi"
                role=PartyRole::Supplier
                selected=supplier
                error=errors.get("supplier_id")
            />
            <Field label="Açılış tarihi" error=errors.get("opened_on")>
                <input
                    type="date"
                    bind:value=opened_on
                    aria-invalid=errors.invalid("opened_on")
                    class=INPUT
                />
            </Field>
            <Field
                label="Masraf dağıtımı"
                error=no_error()
                hint="Masraflar mallara tutarına ya da adedine göre paylaştırılır"
            >
                <select
                    class=INPUT
                    on:change=move |event| {
                        basis.set(if event_target_value(&event) == "quantity" {
                            AllocationBasis::Quantity
                        } else {
                            AllocationBasis::Value
                        })
                    }
                >
                    <option value="value" selected=move || basis.get() == AllocationBasis::Value>"Değere göre"</option>
                    <option value="quantity" selected=move || basis.get() == AllocationBasis::Quantity>"Miktara göre"</option>
                </select>
            </Field>
            <Field label="Not" error=errors.get("notes")>
                <input type="text" bind:value=notes aria-invalid=errors.invalid("notes") class=INPUT />
            </Field>
            <div class="empty:hidden sm:col-span-2 lg:col-span-4"><ErrorAlert message=general /></div>
            <div class="flex justify-end gap-3 border-t border-slate-200 pt-4 sm:col-span-2 lg:col-span-4">
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_cancel.run(())>
                    "Vazgeç"
                </button>
                <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                    {if is_new { "Dosyayı aç" } else { "Kaydet" }}
                </button>
            </div>
        </div>
    }
}

/// Dosyanın sayfasında açılan bölümler; aynı anda yalnızca biri açıktır.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// "Bilgileri düzenle".
    Header,
    /// "Masraf ekle".
    Cost,
    /// "Mal geldi…".
    Receive,
}

#[component]
fn FileView(file: ImportFile, on_changed: Callback<ImportFile>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = file.id;
    let status = file.status;
    let editable = matches!(status, ImportStatus::Open | ImportStatus::Paid);
    let can_add_cost = status != ImportStatus::Closed && status != ImportStatus::Cancelled;
    let open = RwSignal::new(None::<Open>);
    let is_open = move |section: Open| open.get() == Some(section);
    let close = Callback::new(move |()| open.set(None));
    let received_on = RwSignal::new(iso(today()));
    let receive_error = RwSignal::new(None::<String>);
    let close_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let has_drafts = file
        .invoices
        .iter()
        .any(|i| i.status == DocumentStatus::Draft);
    let header_file = file.clone();
    // Dosyanın şimdi beklediği adım.
    let lead = match status {
        ImportStatus::Open | ImportStatus::Paid => {
            "Sevkiyatın faturaları, ön ödemeleri ve masrafları. Mal gelince \"Mal geldi\" ile partileri stoğa alın."
        }
        ImportStatus::Received => {
            "Mal geldi; partiler stokta. Gelen masrafları ekleyin, hepsi girilince dosyayı kapatın."
        }
        ImportStatus::Closed => "Dosya kapandı: maliyetler kesinleşti, masraf eklenemez.",
        ImportStatus::Cancelled => "Dosya iptal edildi.",
    };

    let do_receive = move |_| {
        let Some(date) = parse_iso(&received_on.get_untracked()) else {
            receive_error.set(Some("Malın geldiği günü girin.".to_owned()));
            return;
        };
        receive_error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api_buying::receive_import(id, date).await {
                Ok(saved) => {
                    toasts.show(format!(
                        "Mal geldi: {} parti stoğa girdi.",
                        saved.lots.len()
                    ));
                    open.set(None);
                    on_changed.run(saved);
                }
                Err(failure) => receive_error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    };
    let do_close = Callback::new(move |()| {
        close_error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api_buying::close_import(id).await {
                Ok(saved) => {
                    toasts.show("Dosya kapandı.");
                    on_changed.run(saved);
                }
                Err(failure) => close_error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    let delete_cost = Callback::new(move |cost: Uuid| {
        spawn_local(async move {
            match api_buying::delete_import_cost(id, cost).await {
                Ok(()) => {
                    toasts.show("Masraf silindi.");
                    if let Ok(saved) = api_buying::import_file(id).await {
                        on_changed.run(saved);
                    }
                }
                Err(failure) => toasts.show(failure.message()),
            }
        });
    });

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {format!("İthalat {} · {}", file.file_no, file.supplier_name)}
                {status_badge(status)}
            </h1>
            <A href="/ithalat" attr:class="text-sm text-sky-800 hover:underline">"← Dosyalar"</A>
        </div>
        <p class=LEAD>{lead}</p>
        <section class="mt-4 grid gap-3 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-4">
            <div><span class="block text-xs text-slate-500">"Açılış"</span>{format::date(file.opened_on)}</div>
            <div><span class="block text-xs text-slate-500">"Mal geldi"</span>{file.received_on.map(format::date).unwrap_or_else(|| "—".to_owned())}</div>
            <div>
                <span class="block text-xs text-slate-500">"Masraf dağıtımı"</span>
                {match file.allocation_basis { AllocationBasis::Value => "değere göre", AllocationBasis::Quantity => "miktara göre" }}
            </div>
            <div class="flex items-end sm:justify-end">
                <Show when=move || editable && !is_open(Open::Header)>
                    <button type="button" class=SMALL_BUTTON on:click=move |_| open.set(Some(Open::Header))>
                        "Bilgileri düzenle"
                    </button>
                </Show>
            </div>
            {file.notes.clone().map(|n| view! { <div class="sm:col-span-4 text-slate-600">{n}</div> })}
        </section>
        // Bilgi düzenleme bölümü, düğmesinin olduğu kutunun altında açılır.
        <Show when=move || is_open(Open::Header)>
            {
                let current = header_file.clone();
                view! {
                    <Panel title="Dosya bilgilerini düzenle".to_owned() on_close=close>
                        <HeaderForm
                            initial=Some(current)
                            on_saved=Callback::new(move |saved| {
                                open.set(None);
                                on_changed.run(saved);
                            })
                            on_cancel=close
                        />
                    </Panel>
                }
            }
        </Show>

        // Faturalar
        <section class=SECTION>
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Tedarikçi faturaları"</h2>
                <Show when=move || editable>
                    <A href=format!("/alis/yeni?dosya={id}") attr:class=SMALL_BUTTON>
                        "Fatura ekle"
                    </A>
                </Show>
            </div>
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {if file.invoices.is_empty() {
                    view! {
                        <li class="py-2 text-slate-500">
                            {if editable {
                                "Henüz fatura bağlanmadı. \"Fatura ekle\" ile tedarikçinin faturasını taslak olarak girin."
                            } else {
                                "Fatura bağlanmadı."
                            }}
                        </li>
                    }
                        .into_any()
                } else {
                    file.invoices.clone().into_iter().map(|invoice| view! {
                        <li class="flex flex-wrap items-center justify-between gap-2 py-2">
                            <span>
                                <A href=format!("/alis/{}", invoice.id) attr:class="font-medium text-sky-800 hover:underline">
                                    {invoice.supplier_invoice_no.clone()}
                                </A>
                                {document_badge(invoice.status)}
                            </span>
                            <span class="tabular-nums">
                                {format!("{} · {} {}", format::date(invoice.invoice_date), format::decimal(invoice.gross_amount, 2), invoice.currency)}
                            </span>
                        </li>
                    }).collect_view().into_any()
                }}
            </ul>
        </section>

        // Ön ödemeler
        <section class=SECTION>
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Ön ödemeler"</h2>
                <Show when=move || editable>
                    <A href=format!("/odemeler/yeni?dosya={id}") attr:class=SMALL_BUTTON>
                        "Ön ödeme yap"
                    </A>
                </Show>
            </div>
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {if file.advances.is_empty() {
                    view! { <li class="py-2 text-slate-500">"Ön ödeme yok."</li> }.into_any()
                } else {
                    file.advances.clone().into_iter().map(|advance| view! {
                        <li class="flex flex-wrap items-center justify-between gap-2 py-2">
                            <span>{format!("{} · {}", advance.payment_no.clone().unwrap_or_default(), format::date(advance.payment_date))}</span>
                            <span class="tabular-nums">
                                {format!(
                                    "{} {} · faturalara kapanan {}",
                                    format::decimal(advance.amount, 2),
                                    advance.currency,
                                    format::decimal(advance.used, 2)
                                )}
                            </span>
                        </li>
                    }).collect_view().into_any()
                }}
            </ul>
        </section>

        // Masraflar
        <section class=SECTION aria-label="Masraflar">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Masraflar"</h2>
                <Show when=move || can_add_cost && !is_open(Open::Cost)>
                    <button type="button" class=SMALL_BUTTON on:click=move |_| open.set(Some(Open::Cost))>"Masraf ekle"</button>
                </Show>
            </div>
            // Kapanan dosyaya masraf eklenmez: açıklama yalnız eklenebilirken görünür.
            {match status {
                ImportStatus::Open | ImportStatus::Paid => Some(
                    "Mal gelmeden girilen masraf taslak kalır, mal girişinde partilere dağıtılır; sonra girilen masraf hemen dağıtılır.",
                ),
                ImportStatus::Received => Some("Mal geldi: eklenen masraf hemen partilere dağıtılır."),
                ImportStatus::Closed | ImportStatus::Cancelled => None,
            }
                .map(|text| view! { <p class="mt-1 text-xs text-slate-500">{text}</p> })}
            // Masraf formu bu bölümün içinde, düğmesinin altında açılır.
            <Show when=move || is_open(Open::Cost)>
                <CostForm
                    file_id=id
                    on_close=close
                    on_saved=Callback::new(move |saved| {
                        open.set(None);
                        on_changed.run(saved);
                    })
                />
            </Show>
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {if file.costs.is_empty() {
                    view! { <li class="py-2 text-slate-500">"Masraf yok."</li> }.into_any()
                } else {
                    file.costs.clone().into_iter().map(|cost| view! { <CostRow cost on_delete=delete_cost /> }).collect_view().into_any()
                }}
            </ul>
        </section>

        // Mal girişi ve partiler
        <section class=SECTION aria-label="Partiler ve gümrüklenmiş maliyet">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Partiler ve gümrüklenmiş maliyet"</h2>
                <div class="flex min-w-0 flex-wrap justify-end gap-2">
                    <Show when=move || editable && has_drafts && !is_open(Open::Receive)>
                        <button
                            type="button"
                            class=PRIMARY_BUTTON
                            on:click=move |_| {
                                receive_error.set(None);
                                open.set(Some(Open::Receive));
                            }
                        >
                            "Mal geldi…"
                        </button>
                    </Show>
                    <Show when=move || status == ImportStatus::Received>
                        <ConfirmButton
                            label="Dosyayı kapat"
                            question="Dosya kapatılacak. Kapanan dosya yeniden açılamaz ve dosyaya artık masraf eklenemez."
                            danger=true
                            disabled=busy
                            on_confirm=do_close
                        />
                    </Show>
                </div>
            </div>
            <div class="mt-2 empty:hidden"><ErrorAlert message=close_error /></div>
            // Mal girişi bölümü, düğmesinin altında açılır.
            <Show when=move || is_open(Open::Receive)>
                <Panel title="Mal geldi".to_owned() on_close=close>
                    <div class="space-y-4 px-5 py-4 text-sm">
                        <p class="text-slate-700">
                            "Dosyanın taslak faturaları kesinleşir: her kalem bir parti olarak stoğa \
                             girer, ön ödemeler faturalara sayılır, taslak masraflar partilere \
                             dağıtılır. Mal geldikten sonra dosyanın bilgileri ve masraf dağıtımı \
                             değiştirilemez."
                        </p>
                        <Field label="Malın geldiği gün" error=no_error()>
                            <input type="date" bind:value=received_on class=sized_input("w-44") />
                        </Field>
                        <ErrorAlert message=receive_error />
                        <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                            <button type="button" class=SECONDARY_BUTTON on:click=move |_| open.set(None)>"Vazgeç"</button>
                            <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=do_receive>
                                {move || if busy.get() { "İşleniyor…" } else { "Stoğa al" }}
                            </button>
                        </div>
                    </div>
                </Panel>
            </Show>
            {if file.lots.is_empty() {
                view! {
                    <p class="mt-2 text-sm text-slate-500">
                        {if editable && !has_drafts {
                            "Mal henüz gelmedi. Önce \"Fatura ekle\" ile tedarikçinin faturasını girin; mal gelince buradan stoğa alınır."
                        } else {
                            "Mal henüz gelmedi."
                        }}
                    </p>
                }
                    .into_any()
            } else {
                view! {
                    <div class="mt-2 overflow-x-auto">
                        <table class="w-full text-left text-sm">
                            <thead class=THEAD>
                                <tr>
                                    <th class=TH>"Ürün"</th>
                                    <th class=format!("{TH} text-right")>"Miktar"</th>
                                    <th class=format!("{TH} text-right")>"Elde"</th>
                                    <th class=format!("{TH} text-right")>"Birim maliyet"</th>
                                    <th class=format!("{TH} hidden text-right md:table-cell")>"TL"</th>
                                    <th class=format!("{TH} hidden text-right md:table-cell")>"EUR"</th>
                                </tr>
                            </thead>
                            <tbody class="divide-y divide-slate-100">
                                {file.lots.clone().into_iter().map(|lot| view! {
                                    <tr>
                                        <td class=format!("{TD} min-w-32")>{lot.product.clone()}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{lot.quantity}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{lot.on_hand}</td>
                                        <td class=format!("{TD} whitespace-nowrap text-right tabular-nums")>{format!("{} {}", format::unit_price(lot.unit_cost), lot.currency)}</td>
                                        <td class=format!("{TD} hidden text-right tabular-nums md:table-cell")>{format::unit_price(lot.unit_cost_try)}</td>
                                        <td class=format!("{TD} hidden text-right tabular-nums md:table-cell")>{format::unit_price(lot.unit_cost_eur)}</td>
                                    </tr>
                                }).collect_view()}
                            </tbody>
                        </table>
                    </div>
                }.into_any()
            }}
        </section>

        <div class="mt-4"><Attachments entity_type="import_file" entity_id=id /></div>
        <div class="mt-4"><CardHistory entity_type="import_file" entity_id=id /></div>
    }
}

/// Dosyanın bir masrafı: solda tür ve açıklama, sağda tutar, durum ve (taslaksa) silme.
#[component]
fn CostRow(cost: ImportCost, on_delete: Callback<Uuid>) -> impl IntoView {
    let id = cost.id;
    let draft = cost.status == DocumentStatus::Draft;
    let payer = cost
        .payee_name
        .clone()
        .or(cost.money_account_name.clone())
        .unwrap_or_default();
    let vat = if cost.input.vat_amount.is_zero() {
        String::new()
    } else {
        format!(" + KDV {}", format::decimal(cost.input.vat_amount, 2))
    };
    view! {
        <li class="flex flex-wrap items-center justify-between gap-2 py-2">
            <span class="min-w-0">
                <span class="font-medium">{kind_label(cost.input.kind)}</span>
                {cost.input.description.clone().map(|d| format!(" · {d}"))}
                <span class="block text-xs text-slate-500">{format!("{} · {payer}", format::date(cost.input.cost_date))}</span>
            </span>
            <span class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2 tabular-nums">
                {format!("{} {}{vat}", format::decimal(cost.input.amount, 2), cost.input.currency)}
                {if draft {
                    view! { <Badge text="taslak" tone=Tone::Warning /> }.into_any()
                } else {
                    view! { <Badge text="dağıtıldı" tone=Tone::Info /> }.into_any()
                }}
                // Yalnızca taslak masraf silinir; dağıtılmış masrafı sunucu silmez.
                {draft
                    .then(|| {
                        view! {
                            <ConfirmButton
                                label="Sil"
                                question="Bu taslak masraf silinecek. Henüz dağıtılmadığı için maliyetlere etkisi yok."
                                class="text-sm font-medium text-red-700 hover:underline"
                                danger=true
                                on_confirm=Callback::new(move |()| on_delete.run(id))
                            />
                        }
                    })}
            </span>
        </li>
    }
}

/// "Masraf ekle": dosyanın "Masraflar" bölümünde açılan form.
#[component]
fn CostForm(
    file_id: Uuid,
    on_close: Callback<()>,
    on_saved: Callback<ImportFile>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let kind = RwSignal::new(ImportCostKind::Freight);
    let description = RwSignal::new(String::new());
    let cost_date = RwSignal::new(iso(today()));
    let paid_by_account = RwSignal::new(false);
    let payee = RwSignal::new(None::<PartyChoice>);
    let account = RwSignal::new(None::<Uuid>);
    let currency = RwSignal::new(Currency::Eur);
    let amount = RwSignal::new(String::new());
    let vat_amount = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    let busy = RwSignal::new(false);
    let accounts =
        LocalResource::new(|| async { api::money_accounts(false).await.map_err(|e| e.message()) });
    // Hesap listesi yüklenemezse alan bunu söyler (boş seçim kutusu gibi görünmesin).
    let accounts_error = Signal::derive(move || {
        accounts
            .get()
            .and_then(Result::err)
            .map(|message| format!("Hesaplar yüklenemedi: {message}"))
    });
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    // Sunucunun hesap için söylediği (ör. para birimi uymuyor) alanın altında da görünür.
    let account_server_error = RwSignal::new(None::<String>);
    let account_error =
        Signal::derive(move || accounts_error.get().or_else(|| account_server_error.get()));
    let cost_id = Uuid::now_v7();
    // Formu okur: her sorun kendi alanının altında, hepsi birden.
    let submit = move |_| {
        error.set(None);
        account_server_error.set(None);
        let mut client = ClientErrors::default();
        let date = parse_iso(&cost_date.get_untracked());
        if date.is_none() {
            client.add("cost_date", "Tarihi yazın.");
        }
        let amount_text = amount.get_untracked();
        if amount_text.trim().is_empty() {
            client.add("amount", "Tutarı yazın. Örnek: 1.250,00");
        }
        let net = client.decimal("amount", &amount_text);
        if net.is_some_and(|n| n <= Decimal::ZERO) {
            client.add("amount", "Tutar sıfırdan büyük olmalı.");
        }
        let vat = client
            .decimal("vat_amount", &vat_amount.get_untracked())
            .unwrap_or(Decimal::ZERO);
        if vat < Decimal::ZERO {
            client.add("vat_amount", "KDV eksi olamaz.");
        }
        let (payee_id, money_account_id) = if paid_by_account.get_untracked() {
            let chosen = account.get_untracked();
            if chosen.is_none() {
                client.add("payee_id", "Ödendiği kasa ya da banka hesabını seçin.");
            }
            (None, chosen)
        } else {
            let chosen = payee.get_untracked().map(|p| p.id);
            if chosen.is_none() {
                client.add("payee_id", "Masrafı kesen cariyi seçin.");
            }
            (chosen, None)
        };
        let problems = client.0.len();
        errors.set(client.0);
        let (Some(date), Some(net), 0) = (date, net, problems) else {
            error.set(Some(fix_summary(problems.max(1))));
            return;
        };
        let text = description.get_untracked();
        let input = ImportCostInput {
            kind: kind.get_untracked(),
            description: (!text.trim().is_empty()).then(|| text.trim().to_owned()),
            cost_date: date,
            payee_id,
            money_account_id,
            currency: currency.get_untracked(),
            amount: net,
            vat_amount: vat,
        };
        busy.set(true);
        spawn_local(async move {
            match api_buying::save_import_cost(file_id, cost_id, &input).await {
                Ok(saved) => {
                    toasts.show("Masraf kaydedildi.");
                    on_saved.run(saved);
                }
                Err(failure) => {
                    account_server_error.set(
                        failure
                            .field_errors()
                            .iter()
                            .find(|e| e.field == "money_account_id")
                            .map(|e| e.message.clone()),
                    );
                    let fields = failure.field_errors().to_vec();
                    error.set(Some(if fields.is_empty() {
                        failure_text(&failure)
                    } else {
                        fix_summary(fields.len())
                    }));
                    errors.set(fields);
                }
            }
            busy.set(false);
        });
    };
    view! {
        <Panel title="Masraf ekle".to_owned() on_close>
            <div class="grid gap-4 px-5 py-4 sm:grid-cols-2">
                <Field label="Tür" error=no_error()>
                    <select class=INPUT on:change=move |event| {
                        let value = event_target_value(&event);
                        if let Some((k, _)) = KINDS.iter().find(|(k, _)| format!("{k:?}") == value) {
                            kind.set(*k);
                        }
                    }>
                        {KINDS.iter().map(|(k, label)| {
                            let k = *k;
                            view! { <option value=format!("{k:?}") selected=move || kind.get() == k>{*label}</option> }
                        }).collect_view()}
                    </select>
                </Field>
                <Field label="Tarih" error=errors.get("cost_date")>
                    <input
                        type="date"
                        bind:value=cost_date
                        aria-invalid=errors.invalid("cost_date")
                        class=INPUT
                    />
                </Field>
                <Field label="Açıklama" error=errors.get("description") class="sm:col-span-2">
                    <input
                        type="text"
                        bind:value=description
                        aria-invalid=errors.invalid("description")
                        class=INPUT
                    />
                </Field>
                <div class="flex flex-wrap gap-x-4 gap-y-2 text-sm sm:col-span-2">
                    <label class="flex items-center gap-2">
                        <input type="radio" name="paid" prop:checked=move || !paid_by_account.get() on:change=move |_| paid_by_account.set(false) />
                        "Cariye borç (nakliyeci, gümrükçü)"
                    </label>
                    <label class="flex items-center gap-2">
                        <input type="radio" name="paid" prop:checked=move || paid_by_account.get() on:change=move |_| paid_by_account.set(true) />
                        "Kasadan ya da bankadan ödendi"
                    </label>
                    // Cari ya da hesap seçilmedi: hata seçimin hemen üstünde yazar.
                    {move || errors.get("payee_id").get().map(|message| view! {
                        <span role="alert" class="block w-full text-sm text-red-700">{message}</span>
                    })}
                </div>
                <div class="sm:col-span-2">
                    <Show
                        when=move || paid_by_account.get()
                        fallback=move || view! { <PartyPicker label="Masrafı kesen cari" role=PartyRole::Supplier selected=payee /> }
                    >
                        // Yalnızca masrafın para birimindeki etkin hesaplar: TL masraf EUR
                        // hesabından ödenmiş görünmesin.
                        <AccountSelect
                            label="Kasa/banka hesabı"
                            accounts=account_list
                            selected=account
                            filter=Callback::new(move |a: MoneyAccount| a.fields.currency == currency.get())
                            error=account_error
                        />
                    </Show>
                </div>
                <Field label="Para birimi" error=no_error()>
                    <select class=INPUT on:change=move |event| {
                        if let Ok(c) = event_target_value(&event).parse() {
                            currency.set(c);
                        }
                    }>
                        {Currency::ALL.into_iter().map(|c| view! {
                            <option value=c.code() selected=move || currency.get() == c>{c.code()}</option>
                        }).collect_view()}
                    </select>
                </Field>
                <Field label="Tutar (KDV hariç)" error=errors.get("amount")>
                    <input
                        type="text"
                        inputmode="decimal"
                        aria-label="Tutar"
                        bind:value=amount
                        aria-invalid=errors.invalid("amount")
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                </Field>
                <Field label="KDV tutarı" error=errors.get("vat_amount") hint="Yoksa boş bırakın">
                    <input
                        type="text"
                        inputmode="decimal"
                        aria-label="KDV tutarı"
                        bind:value=vat_amount
                        aria-invalid=errors.invalid("vat_amount")
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                </Field>
                <div class="empty:hidden sm:col-span-2"><ErrorAlert message=error /></div>
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4 sm:col-span-2">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>"Kaydet"</button>
                </div>
            </div>
        </Panel>
    }
}
