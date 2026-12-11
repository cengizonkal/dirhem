//! Eski programdan aktarım (`/eski-program`, `settings.edit`): eski programın yedeğinden
//! açılışa kadar adım adım giden sihirbaz.
//!
//! Adımlar: 1. Yedek: dosya seçilince ön izleme kendiliğinden çalışır (sunucu aktarımı dener ve
//! geri alır, `server/src/old_program`). 2. Kontrol: ne yazılacağı ve kontrol edilecekler;
//! "Aktar…" onaydan sonra aynı dosyayı yazar. 3. Kasa ve banka bakiyeleri. 4. Açık kalemler.
//! 5. Açılış stoğu. 6. Bitti. 3–5. adımlar açılış sayfasının kutularıdır (`opening_page`): her
//! kaynakta aynıdır; başka bir programdan aktarım yalnız 1–2. adımı değiştirir.
//!
//! Adım adreste durur (`?adim=3`): tarayıcının geri tuşu bir önceki adıma döner, sayfa yenilenince
//! aynı adım açılır. Adres adım söylemiyorsa sihirbaz yapılmamış ilk adımda açılır. Açılış
//! kutuları ilk gösterildiklerinde kurulur ve sayfa boyunca kurulu kalır (yalnız görünmez
//! olur): adımlar arasında gidip gelince yazılan tutarlar kaybolmaz. Aktarımdan sonra yeniden
//! kurulur ve yeni öneriyle dolar.

use dirhem_api_types::{OldProgramNoteLevel, OldProgramReport, OpeningKind};
use gloo_net::http::Request;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};

use crate::api::Fetch as _;
use crate::api::{self, ApiError};
use crate::api_month;
use crate::opening_page::{
    ItemsBox, MoneyBox, Proposal, Status, StockBox, TransitionDay, entries_of, proposal_of,
    transition_day_signal,
};
use crate::ui::{
    Confirm, ErrorAlert, LEAD, PRIMARY_BUTTON, SECONDARY_BUTTON, TD, TH, THEAD, Unsaved,
};

const CARD: &str = "mt-4 max-w-5xl space-y-3 rounded-xl bg-white p-5 shadow-sm";
const ADDRESS: &str = "/eski-program";

async fn send(url: &str, file: web_sys::File) -> Result<OldProgramReport, ApiError> {
    let request = Request::post(url)
        .header("Content-Type", "application/octet-stream")
        .body(file)?;
    api::read(request.fetch().await?).await
}

/// Dosyanın boyu: "151 KB", "3 MB".
fn size_text(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{} MB", bytes.div_ceil(1024 * 1024))
    }
}

/// Uyarının düzeltileceği sayfanın adı.
fn fix_label(href: &str) -> &'static str {
    match href {
        "/acilis" => "Açılış sayfasında düzeltin",
        "/personel" => "Personel sayfasını açın",
        "/demirbaslar" => "Demirbaşlar sayfasını açın",
        "/kurlar" => "Kurlar sayfasını açın",
        "/urunler" => "Ürünler sayfasını açın",
        "/cariler" => "Cariler sayfasını açın",
        "/kasa-banka" => "Kasa ve banka sayfasını açın",
        "/eski-faturalar" => "Eski faturalar sayfasını açın",
        _ => "Sayfayı açın",
    }
}

fn error_text(error: &ApiError) -> String {
    match error.field_errors().first() {
        Some(field) => field.message.clone(),
        None => error.message(),
    }
}

/// Onay penceresinin sorusu: ne eklenecek, ne yazılmayacak.
fn question(report: &OldProgramReport) -> String {
    let added: Vec<String> = report
        .sections
        .iter()
        .filter(|s| s.added > 0 || s.updated > 0)
        .map(|s| {
            let mut parts = Vec::new();
            if s.added > 0 {
                parts.push(format!("{} yeni", s.added));
            }
            if s.updated > 0 {
                parts.push(format!("{} tamamlanacak", s.updated));
            }
            format!("{} ({})", s.title.to_lowercase(), parts.join(", "))
        })
        .collect();
    let what = if added.is_empty() {
        "Yeni ya da değişecek kayıt yok; yalnızca açılış önerisi yenilenecek.".to_owned()
    } else {
        format!("Yazılacak: {}.", added.join("; "))
    };
    format!(
        "{} tarihli yedek aktarılacak. {what} Var olan kartların yalnızca boş alanları dolar. \
         Dirhem'e girilen satış, alış, tahsilat ve ödemeler değişmez. Açılış kaydı yazılmaz: \
         sonraki adımlarda öneriyi kontrol edip siz yazarsınız. Henüz yazılmamış açılış \
         formları bu yedeğin önerisiyle yeniden dolar.",
        report.taken_at
    )
}

/// Sihirbazın adımları.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    File,
    Check,
    Money,
    Items,
    Stock,
    Done,
}

const STAGES: [Stage; 6] = [
    Stage::File,
    Stage::Check,
    Stage::Money,
    Stage::Items,
    Stage::Stock,
    Stage::Done,
];

impl Stage {
    /// Adımın sırası (1'den başlar); adreste `?adim=` bu sayıdır.
    fn number(self) -> usize {
        STAGES.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    fn from_number(number: usize) -> Option<Self> {
        number
            .checked_sub(1)
            .and_then(|index| STAGES.get(index).copied())
    }

    fn previous(self) -> Option<Self> {
        Self::from_number(self.number() - 1)
    }

    fn next(self) -> Option<Self> {
        Self::from_number(self.number() + 1)
    }

    /// Adım listesindeki kısa ad.
    fn short(self) -> &'static str {
        match self {
            Self::File => "Yedek",
            Self::Check => "Kontrol",
            Self::Money => "Bakiyeler",
            Self::Items => "Açık kalemler",
            Self::Stock => "Stok",
            Self::Done => "Bitti",
        }
    }

    /// Adımın başlığı: ne yapılacağı.
    fn title(self) -> &'static str {
        match self {
            Self::File => "Yedek dosyasını seçin",
            Self::Check => "Kontrol edin ve aktarın",
            Self::Money => "Kasa ve banka bakiyelerini yazın",
            Self::Items => "Ödenmemiş faturaları kontrol edin",
            Self::Stock => "Açılış stoğunu kontrol edin",
            Self::Done => "Aktarım bitti",
        }
    }

    /// Adımın yazdığı açılış.
    fn kind(self) -> Option<OpeningKind> {
        match self {
            Self::Money => Some(OpeningKind::Money),
            Self::Items => Some(OpeningKind::Items),
            Self::Stock => Some(OpeningKind::Stock),
            Self::File | Self::Check | Self::Done => None,
        }
    }
}

/// Adres hangi adımı istiyor.
fn requested_stage(text: Option<&str>) -> Option<Stage> {
    text.and_then(|text| text.trim().parse::<usize>().ok())
        .and_then(Stage::from_number)
}

/// Adres adım söylemiyorsa açılacak adım: aktarım yoksa yedek, varsa yapılmamış ilk açılış
/// adımı, hepsi yapıldıysa son adım.
fn first_open(imported: bool, written: impl Fn(OpeningKind) -> bool) -> Stage {
    if !imported {
        return Stage::File;
    }
    [Stage::Money, Stage::Items, Stage::Stock]
        .into_iter()
        .find(|stage| stage.kind().is_some_and(|kind| !written(kind)))
        .unwrap_or(Stage::Done)
}

#[component]
pub fn OldProgramPage() -> impl IntoView {
    let query = use_query_map();
    let navigate = use_navigate();
    let status: Status = LocalResource::new(api_month::opening_status);
    let proposal: Proposal = LocalResource::new(api_month::opening_proposal);
    let refresh = Callback::new(move |()| status.refetch());
    let (as_of, as_of_chosen) = transition_day_signal(status, proposal);

    let chosen = RwSignal::new_local(None::<web_sys::File>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<OldProgramReport>);
    let asking = RwSignal::new(false);
    // Aktarımdan sonra açılış kutuları yeniden kurulur: yeni öneriyle dolarlar.
    let generation = RwSignal::new(0_u32);
    // Açılış kutuları ilk gösterildiklerinde kurulur.
    let boxes_on = RwSignal::new(false);

    // Yazılmamış bakiye varken sayfadan çıkılırsa sorulur.
    let unsaved = expect_context::<Unsaved>();
    let money_typed = RwSignal::new(false);
    Effect::new(move |_| unsaved.dirty.set(money_typed.get()));
    on_cleanup(move || unsaved.dirty.set(false));

    let go = Callback::new({
        let navigate = navigate.clone();
        move |stage: Stage| {
            navigate(
                &format!("{ADDRESS}?adim={}", stage.number()),
                Default::default(),
            );
            window().scroll_to_with_x_and_y(0.0, 0.0);
        }
    });

    let applied = move || report.with(|r| r.as_ref().is_some_and(|r| r.applied));
    let imported = move || applied() || proposal_of(proposal).is_some();
    let written =
        move |kind: OpeningKind| !entries_of(status.get().and_then(Result::ok), kind).is_empty();
    let done = move |stage: Stage| match stage {
        Stage::File | Stage::Check => imported(),
        Stage::Money | Stage::Items | Stage::Stock => stage.kind().is_some_and(written),
        Stage::Done => false,
    };

    let requested = Memo::new(move |_| query.with(|q| requested_stage(q.get_str("adim"))));
    // Adres adım söylemiyorsa yapılmamış ilk adıma gidilir (geri tuşu bu sayfayı atlamaz).
    Effect::new(move |_| {
        if requested.get().is_some() {
            return;
        }
        let (Some(Ok(_)), Some(Ok(_))) = (status.get(), proposal.get()) else {
            return;
        };
        let stage = first_open(imported(), written);
        navigate(
            &format!("{ADDRESS}?adim={}", stage.number()),
            NavigateOptions {
                replace: true,
                ..Default::default()
            },
        );
    });
    // Kontrol adımı seçilen dosyanın raporunu gösterir: rapor yoksa önce dosya seçilir.
    let current = Memo::new(move |_| {
        requested.get().map(|stage| {
            if stage == Stage::Check && report.with(Option::is_none) {
                Stage::File
            } else {
                stage
            }
        })
    });
    Effect::new(move |_| {
        if current.get().and_then(Stage::kind).is_some() {
            boxes_on.set(true);
        }
    });

    let run = move |url: &'static str, then: Option<Stage>| {
        let Some(file) = chosen.get_untracked() else {
            return;
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match send(url, file).await {
                Ok(result) => {
                    let applied = result.applied;
                    report.set(Some(result));
                    if applied {
                        proposal.refetch();
                        status.refetch();
                        generation.update(|g| *g += 1);
                    }
                    if let Some(stage) = then {
                        go.run(stage);
                    }
                }
                Err(failure) => {
                    report.set(None);
                    error.set(Some(error_text(&failure)));
                }
            }
            busy.set(false);
        });
    };
    let on_choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        chosen.set(input.files().and_then(|files| files.get(0)));
        report.set(None);
        error.set(None);
        // Ön izleme hiçbir şey yazmaz: dosya seçilince kendiliğinden çalışır.
        run("/api/v1/old-program/preview", Some(Stage::Check));
    };
    let import = Callback::new(move |()| {
        asking.set(false);
        run("/api/v1/old-program/import", None);
    });

    let stepper_done = Signal::derive(move || STAGES.map(done));

    view! {
        <h1 class="text-xl font-semibold">"Eski programdan aktarım"</h1>
        <p class=LEAD>
            "Bu sihirbaz eski programın yedeğini Dirhem'e aktarır. Sonra açılışı adım adım yazar: \
             kasa ve banka bakiyeleri, ödenmemiş faturalar ve stok. Her adımı bitirince \
             \"İleri\"ye basın."
        </p>
        <Stepper current done=stepper_done go />
        {move || {
            current.get().map(|stage| view! {
                <h2 class="mt-4 text-lg font-semibold">
                    {format!("Adım {}/{}: {}", stage.number(), STAGES.len(), stage.title())}
                </h2>
            })
        }}
        {move || match current.get() {
            None => Some(view! { <p class="mt-4 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any()),
            Some(Stage::File) => Some(view! {
                <FileStep chosen busy error proposal on_choose />
            }.into_any()),
            Some(Stage::Check) => report.get().map(|report| view! { <Report report /> }.into_any()),
            Some(Stage::Done) => Some(view! { <DoneStep status go /> }.into_any()),
            Some(Stage::Money | Stage::Items | Stage::Stock) => None,
        }}
        // Bakiyeler ve açık kalemler aynı geçiş gününü kullanır.
        <section
            class=CARD
            class=("hidden", move || !matches!(current.get(), Some(Stage::Money | Stage::Items)))
        >
            <TransitionDay as_of as_of_chosen />
        </section>
        <p
            class="mt-4 max-w-5xl rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-950"
            class=("hidden", move || current.get() != Some(Stage::Money))
        >
            "Eski program kasa bakiyesi tutmaz. Bu yüzden aktarım kasa hesabı açmaz. Kasa hesabı \
             listede yoksa önce "
            <A href="/kasa-banka/yeni" attr:class="font-medium underline">"yeni kasa hesabı açın"</A>
            ". Sonra bu sayfaya dönün."
        </p>
        {move || {
            generation.get();
            if !boxes_on.get() {
                return None;
            }
            // Her kurulumda öneri yeniden okunur: aktarımdan sonra kutular yeni öneriyle dolar.
            let fresh: Proposal = LocalResource::new(api_month::opening_proposal);
            Some(view! {
                <div class=("hidden", move || current.get() != Some(Stage::Money))>
                    <MoneyBox status refresh as_of typed=money_typed />
                </div>
                <div class=("hidden", move || current.get() != Some(Stage::Items))>
                    <ItemsBox status refresh proposal=fresh as_of />
                </div>
                <div class=("hidden", move || current.get() != Some(Stage::Stock))>
                    <StockBox status refresh proposal=fresh />
                </div>
            })
        }}
        {move || current.get().map(|stage| {
            let forward = match stage {
                Stage::File => view! {
                    <button
                        type="button"
                        class=PRIMARY_BUTTON
                        disabled=move || busy.get() || (report.with(Option::is_none) && !imported())
                        on:click=move |_| {
                            go.run(if report.with_untracked(Option::is_some) { Stage::Check } else { Stage::Money });
                        }
                    >
                        "İleri →"
                    </button>
                }
                    .into_any(),
                Stage::Check => view! {
                    <Show
                        when=applied
                        fallback=move || view! {
                            <button
                                type="button"
                                class=PRIMARY_BUTTON
                                disabled=move || busy.get()
                                on:click=move |_| asking.set(true)
                            >
                                {move || if busy.get() { "Aktarılıyor…" } else { "Aktar…" }}
                            </button>
                        }
                    >
                        <button type="button" class=PRIMARY_BUTTON on:click=move |_| go.run(Stage::Money)>
                            "İleri →"
                        </button>
                    </Show>
                }
                    .into_any(),
                Stage::Done => view! {
                    <A href="/" attr:class=PRIMARY_BUTTON>"Ana sayfa"</A>
                }
                    .into_any(),
                Stage::Money | Stage::Items | Stage::Stock => {
                    let next = stage.next().unwrap_or(Stage::Done);
                    view! {
                        <button
                            type="button"
                            class=move || if done(stage) { PRIMARY_BUTTON } else { SECONDARY_BUTTON }
                            on:click=move |_| go.run(next)
                        >
                            {move || if done(stage) { "İleri →" } else { "Bu adımı atla →" }}
                        </button>
                    }
                        .into_any()
                }
            };
            view! {
                <div class="mt-4 flex max-w-5xl flex-wrap items-center justify-between gap-3">
                    {stage.previous().map(|back| view! {
                        <button type="button" class=SECONDARY_BUTTON on:click=move |_| go.run(back)>
                            "← Geri"
                        </button>
                    })}
                    <div class="ml-auto">{forward}</div>
                </div>
            }
        })}
        <Show when=move || asking.get()>
            <Confirm
                question=Signal::derive(move || report.with(|r| r.as_ref().map(question).unwrap_or_default()))
                confirm="Aktar"
                busy=Signal::derive(move || busy.get())
                on_confirm=import
                on_cancel=Callback::new(move |()| asking.set(false))
            />
        </Show>
    }
}

/// Adımların listesi: yapılan adımda ✓, içinde bulunulan adım koyu. Her adıma basılabilir.
#[component]
fn Stepper(
    current: Memo<Option<Stage>>,
    done: Signal<[bool; 6]>,
    go: Callback<Stage>,
) -> impl IntoView {
    view! {
        <nav aria-label="Aktarım adımları" class="mt-4 max-w-5xl">
            <ol class="grid grid-cols-6 gap-1">
                {STAGES
                    .into_iter()
                    .enumerate()
                    .map(|(index, stage)| {
                        let here = move || current.get() == Some(stage);
                        let finished = move || done.get()[index] && !here();
                        let waiting = move || !done.get()[index] && !here();
                        view! {
                            <li>
                                <button
                                    type="button"
                                    class="flex w-full flex-col items-center gap-1 rounded-lg px-0.5 py-1.5 text-center hover:bg-slate-100"
                                    aria-current=move || here().then_some("step")
                                    on:click=move |_| go.run(stage)
                                >
                                    <span
                                        aria-hidden="true"
                                        class="inline-flex h-7 w-7 items-center justify-center rounded-full text-xs font-semibold"
                                        class=("bg-sky-700", here)
                                        class=("text-white", here)
                                        class=("bg-emerald-100", finished)
                                        class=("text-emerald-800", finished)
                                        class=("bg-slate-200", waiting)
                                        class=("text-slate-700", waiting)
                                    >
                                        {move || if finished() { "✓".to_owned() } else { stage.number().to_string() }}
                                    </span>
                                    <span class="sr-only text-xs leading-tight sm:not-sr-only" class=("font-semibold", here)>
                                        {format!("{}. {}", stage.number(), stage.short())}
                                        <span class="sr-only">{move || if finished() { " (yapıldı)" } else { "" }}</span>
                                    </span>
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ol>
        </nav>
    }
}

/// 1. adım: yedek dosyası. Seçilince ön izleme kendiliğinden çalışır.
#[component]
fn FileStep(
    chosen: RwSignal<Option<web_sys::File>, LocalStorage>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    proposal: Proposal,
    on_choose: impl Fn(ev::Event) + 'static,
) -> impl IntoView {
    view! {
        <section class=CARD aria-label="Yedek dosyası">
            <p class="text-sm text-slate-600">
                "Eski programın yedeğini seçin. Dosyanın adı "
                <span class="whitespace-nowrap font-medium">".dump"</span>
                " ile biter. Dirhem dosyayı okur ve ne yazılacağını gösterir. Bu adım hiçbir \
                 şey yazmaz."
            </p>
            <div class="flex flex-wrap items-center gap-3">
                <label class=format!("{PRIMARY_BUTTON} cursor-pointer")>
                    {move || if busy.get() { "Okunuyor…" } else { "Dosya seç" }}
                    <input
                        type="file"
                        aria-label="Eski programın yedeği"
                        accept=".dump,.backup,application/octet-stream"
                        class="sr-only"
                        disabled=move || busy.get()
                        on:change=on_choose
                    />
                </label>
                <span class="min-w-0 break-all text-sm text-slate-700">
                    {move || match chosen.get() {
                        Some(file) => format!("{} ({})", file.name(), size_text(file.size() as u64)),
                        None => "Dosya seçilmedi.".to_owned(),
                    }}
                </span>
            </div>
            <ErrorAlert message=error />
            {move || proposal_of(proposal).map(|found| view! {
                <p class="rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-950">
                    {format!(
                        "Son aktarılan yedek: {}. Yeni yedeğiniz yoksa \"İleri\"ye basın.",
                        found.taken_at
                    )}
                </p>
            })}
        </section>
    }
}

/// 2. adım: yazılacaklar (aktarımdan sonra yazılanlar), açılış önerisi ve kontrol edilecekler.
#[component]
fn Report(report: OldProgramReport) -> impl IntoView {
    let OldProgramReport {
        applied,
        taken_at,
        database,
        sections,
        next_invoice_no,
        last_form_no,
        opening,
        notes,
    } = report;
    let (warnings, infos): (Vec<_>, Vec<_>) = notes
        .into_iter()
        .partition(|note| note.level == OldProgramNoteLevel::Warning);
    view! {
        {applied.then(|| view! {
            <p role="status" class="mt-4 max-w-5xl rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-900">
                "Aktarıldı. \"Kontrol edin\" listesindeki kayıtları sonra düzeltin. Şimdi \"İleri\"ye basın."
            </p>
        })}
        <section class=CARD aria-labelledby="yazilacak-baslik">
            <h3 id="yazilacak-baslik" class="font-semibold">
                {if applied { "Yazılanlar" } else { "Yazılacaklar" }}
            </h3>
            <p class="text-sm text-slate-600">
                {format!("Yedek: {taken_at} · {database}")}
            </p>
            <div class="overflow-x-auto">
                <table class="w-full text-left text-sm">
                    <thead class=THEAD>
                        <tr>
                            <th scope="col" class=TH>"Kayıt"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Yeni"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Tamamlanan"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Değişmeyen"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Aktarılmayan"</th>
                        </tr>
                    </thead>
                    <tbody class="divide-y divide-slate-100">
                        {sections
                            .into_iter()
                            .map(|s| view! {
                                <tr>
                                    <td class=TD>{s.title}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>{s.added}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>{s.updated}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>{s.unchanged}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>{s.skipped}</td>
                                </tr>
                            })
                            .collect_view()}
                    </tbody>
                </table>
            </div>
            <dl class="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-[auto_1fr]">
                <dt class="text-slate-500">"Sıradaki fatura numarası"</dt>
                <dd>{next_invoice_no.unwrap_or_else(|| "değişmez".to_owned())}</dd>
                <dt class="text-slate-500">"Son matbu no"</dt>
                <dd>{last_form_no.map_or_else(|| "yok".to_owned(), |n| n.to_string())}</dd>
            </dl>
        </section>
        <section class=CARD aria-labelledby="oneri-baslik">
            <h3 id="oneri-baslik" class="font-semibold">"Açılış önerisi"</h3>
            <p class="text-sm text-slate-600">
                "Dirhem bu rakamları yedekten hesaplar. Açılış kaydını yazmaz. Sonraki adımlarda \
                 kutular bu öneriyle dolar. Rakamları sayıma ve ekstreye göre düzeltirsiniz."
            </p>
            <dl class="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-[auto_1fr]">
                <dt class="text-slate-500">"Ödenmemiş satış faturaları"</dt>
                <dd>{format!("{} fatura · {}", opening.receivables, or_none(&opening.receivables_total))}</dd>
                <dt class="text-slate-500">"Ödenmemiş alışlar"</dt>
                <dd>{format!("{} alış · {}", opening.payables, or_none(&opening.payables_total))}</dd>
                <dt class="text-slate-500">"Stok"</dt>
                <dd>{format!("{} satır · {} adet", opening.stock_lines, opening.stock_pieces)}</dd>
                <dt class="text-slate-500">"Maliyeti bilinen stok"</dt>
                <dd>{format!("{} satır · {}", opening.stock_costed_lines, opening.stock_costed_eur)}</dd>
                <dt class="text-slate-500">"Bakiyesi yazılacak hesap"</dt>
                <dd>{opening.accounts}</dd>
            </dl>
        </section>
        {(!warnings.is_empty()).then(|| view! {
            <section class=CARD aria-labelledby="kontrol-baslik">
                <h3 id="kontrol-baslik" class="font-semibold">"Kontrol edin"</h3>
                <p class="text-sm text-slate-600">
                    "Eski programdaki bu kayıtlar eksik ya da tutarsız. Her birini düzeltileceği sayfada düzeltin."
                </p>
                <ul class="space-y-2 text-sm">
                    {warnings
                        .into_iter()
                        .map(|note| view! {
                            <li class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                                <span class="break-words">{note.text}</span>
                                {note.href.map(|href| {
                                    let label = fix_label(&href);
                                    view! {
                                        " "
                                        <A href=href attr:class="whitespace-nowrap font-medium underline">{label}</A>
                                    }
                                })}
                            </li>
                        })
                        .collect_view()}
                </ul>
            </section>
        })}
        {(!infos.is_empty()).then(|| view! {
            <details class=CARD>
                <summary class="cursor-pointer font-semibold">{format!("Bilgi ({})", infos.len())}</summary>
                <ul class="mt-2 list-disc space-y-1 pl-5 text-sm text-slate-700">
                    {infos.into_iter().map(|note| view! { <li class="break-words">{note.text}</li> }).collect_view()}
                </ul>
            </details>
        })}
    }
}

/// 6. adım: hangi açılış adımının yapıldığı; yapılmayan adıma gitme düğmesi.
#[component]
fn DoneStep(status: Status, go: Callback<Stage>) -> impl IntoView {
    view! {
        <section class=CARD aria-label="Özet">
            <ul class="divide-y divide-slate-100 text-sm">
                {[Stage::Money, Stage::Items, Stage::Stock]
                    .into_iter()
                    .map(|stage| {
                        let made = move || {
                            stage.kind().is_some_and(|kind| {
                                !entries_of(status.get().and_then(Result::ok), kind).is_empty()
                            })
                        };
                        let name = match stage {
                            Stage::Money => "Kasa ve banka bakiyeleri",
                            Stage::Items => "Açık kalemler",
                            _ => "Açılış stoğu",
                        };
                        view! {
                            <li class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 py-2">
                                <span>
                                    {move || if made() { format!("✓ {name}: yapıldı.") } else { format!("{name}: yapılmadı.") }}
                                </span>
                                <button
                                    type="button"
                                    class="text-sm font-medium text-sky-800 hover:underline"
                                    on:click=move |_| go.run(stage)
                                >
                                    {format!("{}. adıma git", stage.number())}
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            <p class="text-sm text-slate-600">
                "Eski programdaki eksik kayıtlar 2. adımın \"Kontrol edin\" listesindedir. Listeyi \
                 yeniden görmek için yedeği 1. adımda yeniden seçin; seçmek bir şey yazmaz. Açılışa \
                 sonra kayıt eklemek için "
                <A href="/acilis" attr:class="font-medium text-sky-800 underline">"Açılış (geçiş günü)"</A>
                " sayfasını kullanın."
            </p>
        </section>
    }
}

fn or_none(text: &str) -> String {
    if text.is_empty() {
        "yok".to_owned()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_are_numbered_from_one() {
        assert_eq!(Stage::File.number(), 1);
        assert_eq!(Stage::Done.number(), 6);
        assert_eq!(Stage::from_number(3), Some(Stage::Money));
        assert_eq!(Stage::from_number(0), None);
        assert_eq!(Stage::from_number(7), None);
        assert_eq!(Stage::File.previous(), None);
        assert_eq!(Stage::Stock.next(), Some(Stage::Done));
        assert_eq!(requested_stage(Some(" 5 ")), Some(Stage::Stock));
        assert_eq!(requested_stage(Some("x")), None);
        assert_eq!(requested_stage(None), None);
    }

    #[test]
    fn opens_at_the_first_step_not_done() {
        assert_eq!(first_open(false, |_| true), Stage::File);
        assert_eq!(first_open(true, |_| false), Stage::Money);
        assert_eq!(
            first_open(true, |kind| kind == OpeningKind::Money),
            Stage::Items
        );
        assert_eq!(
            first_open(true, |kind| kind != OpeningKind::Stock),
            Stage::Stock
        );
        assert_eq!(first_open(true, |_| true), Stage::Done);
    }
}
