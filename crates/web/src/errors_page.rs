//! Hata kayıtları sayfası (`server/src/failures.rs`): beklenmeyen sunucu hatalarının kodu ve
//! ayrıntısı. Kullanıcı hata kutusunda yalnız kodu görür; firma ayarlarını değiştirebilen kişi
//! kodu burada arar, kaydı kopyalar ve destek veren kişiye yollar. Hata kutusundaki "Hata
//! kaydını aç" düğmesi sayfayı o kod aranmış olarak açar (`?kod=`).

use dirhem_api_types::ServerErrorRow;
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;

use crate::api;
use crate::money_ui::SMALL_BUTTON;
use crate::ui::{
    CARD_LIST, EmptyState, FilterField, LoadError, NOTE_BOX, PageHeader, Toasts, sized_input,
};

/// Kaydın panoya kopyalanan metni: destek veren kişinin istediği her şey tek mesajda.
fn record_text(row: &ServerErrorRow) -> String {
    let version = row.version.as_deref().unwrap_or("bilinmiyor");
    format!(
        "Dirhem hata kaydı\nKod: {}\nZaman: {}\nSürüm: {version}\nİstek: {}\nAyrıntı: {}",
        row.reference, row.at, row.request, row.detail
    )
}

/// Aranan kod kayıtta geçiyor mu; boş arama her kaydı gösterir. Büyük/küçük harf ayrılmaz.
fn matches(row: &ServerErrorRow, wanted: &str) -> bool {
    let wanted = wanted.trim().to_uppercase();
    wanted.is_empty() || row.reference.contains(&wanted)
}

#[component]
pub fn ErrorsPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let rows = LocalResource::new(|| api::get::<Vec<ServerErrorRow>>("/api/v1/system/errors"));
    let query = use_query_map();
    let search = RwSignal::new(String::new());
    // Hata kutusundan gelindiyse kod aranmış olarak açılır.
    Effect::new(move |_| {
        if let Some(code) = query.with(|q| q.get("kod")) {
            search.set(code);
        }
    });

    view! {
        <PageHeader
            title="Hata kayıtları"
            lead="Dirhem beklenmeyen bir hata verdiğinde hatanın ayrıntısı burada durur. Hata kutusundaki kodu arayın, kaydı kopyalayın ve destek veren kişiye gönderin."
        />
        <div class="mt-4">
            <FilterField label="Hata kodu">
                <input
                    type="search"
                    class=sized_input("w-40 font-mono uppercase")
                    autocapitalize="characters"
                    spellcheck="false"
                    bind:value=search
                />
            </FilterField>
        </div>
        {move || match rows.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => view! { <LoadError message=error.message() /> }.into_any(),
            Some(Ok(all)) => {
                let wanted = search.get();
                let total = all.len();
                let shown: Vec<ServerErrorRow> =
                    all.into_iter().filter(|row| matches(row, &wanted)).collect();
                if shown.is_empty() {
                    return if total == 0 {
                        view! {
                            <EmptyState
                                text="Hata kaydı yok."
                                hint="Dirhem beklenmeyen bir hata verdiğinde kaydı burada görünür."
                            />
                        }
                            .into_any()
                    } else {
                        view! {
                            <EmptyState
                                text="Bu koda uyan hata kaydı yok."
                                hint="Kodu hata kutusunda yazdığı gibi yazın. Dirhem en yeni 200 kaydı saklar."
                            >
                                <button
                                    type="button"
                                    class=SMALL_BUTTON
                                    on:click=move |_| search.set(String::new())
                                >
                                    "Süzgeci temizle"
                                </button>
                            </EmptyState>
                        }
                            .into_any()
                    };
                }
                view! {
                    <ul class=CARD_LIST>
                        {shown
                            .into_iter()
                            .map(|row| {
                                let text = record_text(&row);
                                let copy = move |_| {
                                    if crate::ui::copy_text(&text) {
                                        toasts.show("Hata kaydı kopyalandı.");
                                    } else {
                                        toasts.show("Kopyalanamadı; metni seçip kopyalayın.");
                                    }
                                };
                                view! {
                                    <li class="rounded-xl bg-white px-4 py-3 shadow-sm">
                                        <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
                                            <h2 class="font-mono text-base font-semibold tracking-wider">
                                                {row.reference}
                                            </h2>
                                            <p class="text-sm text-slate-600">
                                                {row.at}
                                                {row.version.map(|version| format!(" · sürüm {version}"))}
                                            </p>
                                            <button type="button" class=format!("{SMALL_BUTTON} ml-auto") on:click=copy>
                                                "Kaydı kopyala"
                                            </button>
                                        </div>
                                        <dl class="mt-2 space-y-1 text-sm">
                                            <div>
                                                <dt class="inline font-medium text-slate-700">"İstek: "</dt>
                                                <dd class="inline break-all font-mono text-xs">{row.request}</dd>
                                            </div>
                                            <div>
                                                <dt class="font-medium text-slate-700">"Ayrıntı"</dt>
                                                <dd class="mt-0.5 whitespace-pre-wrap break-words rounded-lg bg-slate-50 px-3 py-2 font-mono text-xs text-slate-800">
                                                    {row.detail}
                                                </dd>
                                            </div>
                                        </dl>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any()
            }
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> ServerErrorRow {
        ServerErrorRow {
            reference: "K7Q2M9".to_owned(),
            at: "11.12.2026 14:05".to_owned(),
            request: "PUT /api/v1/sales-invoices/0190".to_owned(),
            detail: "error returned from database".to_owned(),
            version: Some("1.13.0".to_owned()),
        }
    }

    #[test]
    fn search_ignores_case_and_spaces() {
        assert!(matches(&row(), ""));
        assert!(matches(&row(), " k7q2 "));
        assert!(!matches(&row(), "ZZZ"));
    }

    #[test]
    fn copied_record_carries_everything_support_needs() {
        let text = record_text(&row());
        for part in [
            "K7Q2M9",
            "11.12.2026 14:05",
            "1.13.0",
            "PUT /api/v1/sales-invoices/0190",
            "error returned",
        ] {
            assert!(text.contains(part), "{part} yok: {text}");
        }
    }
}
