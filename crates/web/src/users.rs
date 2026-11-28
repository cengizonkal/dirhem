//! Kullanıcılar ve roller (PLAN.md 6.11). Yalnızca `user.manage` izni olan kullanır.
//!
//! Kullanıcılar kart olarak listelenir; kullanıcının formu kendi sayfasındadır
//! (`/kullanicilar/yeni`, `/kullanicilar/{id}`). Rollerde her rol bir karttır ve ayrı
//! kaydedilir: bir kart kaydedilince öteki kartlardaki kaydedilmemiş işaretler yerinde kalır.

use dirhem_api_types::{Permission, Role, RoleInput, UserInput, UserSummary};
use leptos::ev::SubmitEvent;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use uuid::Uuid;

use crate::api;
use crate::app::Session;
use crate::ui::{
    Badge, CARD_LINK, CARD_LIST, Checkbox, EmptyState, ErrorAlert, Field, FormActions, FormErrors,
    INPUT, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON, TextField,
    Toasts, Tone, show_save_error,
};

/// Kullanıcı listesinin adresi.
const LIST: &str = "/kullanicilar";

/// Kendi kaydı ya da rolü değişen kullanıcının menüsü ve izinleri hemen güncellensin.
/// Bağlam kayıt sonrası async görevde okunamaz; `Session` bileşen kurulurken alınır.
fn refresh_session(session: Session) {
    spawn_local(async move {
        if let Ok(Some(user)) = api::me().await {
            session.user.set(Some(user));
        }
    });
}

/// İzin istemeyen işler. Rolde hiçbir izin işaretli olmasa da her kullanıcı bunları girer:
/// sunucu yalnız iptali, kartları, maliyeti, kuru, dönem kilidini, personeli, ayarları ve
/// kullanıcıları izne bağlar (`authz::require`). Rol sayfasında ve kullanıcı formunda yazar.
const EVERYONE_CAN: &str = "Her kullanıcı satış faturası, teklif, tahsilat, ödeme, çek, masraf \
                            fişi, virman, kasa hareketi, alış, ithalat, sayım ve stok işlemi \
                            girebilir. İzinler iptal, kart, maliyet ve kâr, kur, dönem kilidi, \
                            personel, ayar ve kullanıcı işleri içindir.";

/// İzin istemeyen işlerin kutusu.
#[component]
fn EveryoneCan() -> impl IntoView {
    view! {
        <p class="mt-3 max-w-3xl rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-950">{EVERYONE_CAN}</p>
    }
}

#[component]
pub fn Users() -> impl IntoView {
    let users = LocalResource::new(api::users);
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/kullanicilar/yeni", Default::default()));

    view! {
        <PageHeader
            title="Kullanıcılar"
            lead="Kullanıcı silinmez; ayrılan kişi pasife alınır ve hemen erişimini yitirir. Yetkiler rolden gelir; rollerin izinleri \"Roller ve izinler\" sayfasında."
            action="Yeni kullanıcı"
            show_action=true
            on_action=open_new
        />

        {move || {
            let list = match users.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => {
                    return view! {
                        <LoadError message=format!("Kullanıcılar yüklenemedi: {}", error.message()) />
                    }
                        .into_any();
                }
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz kullanıcı yok."
                        hint="\"Yeni kullanıcı\" ile ilkini açın."
                    />
                }
                    .into_any();
            }
            let count = format!("{} kullanıcı", list.len());
            view! {
                <ul class=CARD_LIST aria-label="Kullanıcılar">
                    {list.into_iter().map(|user| view! { <UserCard user /> }).collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki kullanıcı: solda ad, durum, kullanıcı adı ve rol; sağda son görülme.
#[component]
fn UserCard(user: UserSummary) -> impl IntoView {
    let href = format!("{LIST}/{}", user.id);
    let inactive = !user.is_active;
    let last_seen = match user.last_seen {
        Some(at) => format!("son görülme {at}"),
        None => "hiç giriş yapmadı".to_owned(),
    };
    view! {
        <li class=LIST_CARD class=("opacity-60", inactive)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{user.display_name}</A>
                {inactive.then(|| view! { <Badge text="pasif" /> })}
                {user.locked.then(|| view! { <Badge text="kilitli" tone=Tone::Warning /> })}
                <p class="mt-0.5 text-sm text-slate-700">
                    <span class="font-mono text-xs">{user.username}</span>
                    " · "
                    {user.role}
                </p>
            </div>
            <p class="ml-auto text-right text-xs text-slate-500">{last_seen}</p>
        </li>
    }
}

/// `/kullanicilar/yeni` ya da `/kullanicilar/{id}`: kullanıcının formu kendi sayfasında.
/// Kullanıcılar listeden okunur (tek kullanıcıyı veren uç yoktur) ve kimliğiyle bulunur.
#[component]
pub fn UserPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/kullanicilar/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let users = LocalResource::new(api::users);
    let roles = LocalResource::new(api::roles);
    let back = || {
        view! {
            <A href=LIST attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
                "← Kullanıcılar"
            </A>
        }
    };
    move || {
        let Some(key) = key.get() else {
            return ().into_any();
        };
        let (users, roles) = match (users.get(), roles.get()) {
            (Some(Err(error)), _) | (_, Some(Err(error))) => {
                return view! {
                    <LoadError message=format!("Kullanıcı yüklenemedi: {}", error.message()) />
                    {back()}
                }
                .into_any();
            }
            (Some(Ok(users)), Some(Ok(roles))) => (users, roles),
            _ => return view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        };
        if key == "yeni" {
            return view! { <UserEditor user=None roles /> }.into_any();
        }
        let found = key
            .parse::<Uuid>()
            .ok()
            .and_then(|id| users.into_iter().find(|user| user.id == id));
        match found {
            Some(user) => view! { <UserEditor user=Some(user) roles /> }.into_any(),
            None => view! {
                <p class="text-slate-600">"Kullanıcı bulunamadı."</p>
                {back()}
            }
            .into_any(),
        }
    }
}

/// Yeni kullanıcı ya da kullanıcıyı düzenleme sayfası. Kaydedince listeye döner.
#[component]
fn UserEditor(user: Option<UserSummary>, roles: Vec<Role>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let session = expect_context::<Session>();
    let navigate = use_navigate();
    let back = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate(LIST, Default::default()))
    };
    let saved = Callback::new(move |(user, created): (UserSummary, bool)| {
        refresh_session(session);
        let label = format!("{} ({})", user.display_name, user.username);
        toasts.show(if created {
            format!("Kullanıcı eklendi: {label}")
        } else {
            format!("Kullanıcı kaydedildi: {label}")
        });
        navigate(LIST, Default::default());
    });
    let title = match &user {
        None => "Yeni kullanıcı".to_owned(),
        Some(user) => format!("Kullanıcıyı düzenle: {}", user.display_name),
    };
    view! {
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">{title}</h1>
            <A href=LIST attr:class="text-sm text-sky-800 hover:underline">"← Kullanıcılar"</A>
        </div>
        <EveryoneCan />
        <section class="mt-4 max-w-3xl rounded-xl bg-white shadow-sm">
            <UserForm user roles on_close=back on_saved=saved />
        </section>
    }
}

#[component]
fn UserForm(
    user: Option<UserSummary>,
    roles: Vec<Role>,
    on_close: Callback<()>,
    on_saved: Callback<(UserSummary, bool)>,
) -> impl IntoView {
    let creating = user.is_none();
    // Yeni kullanıcının kimliği form açılırken bir kez üretilir: tekrar gönderim ikinci kayıt açmaz.
    let id = user.as_ref().map_or_else(Uuid::now_v7, |u| u.id);
    let username = RwSignal::new(
        user.as_ref()
            .map(|u| u.username.clone())
            .unwrap_or_default(),
    );
    let display_name = RwSignal::new(
        user.as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default(),
    );
    // Yeni kullanıcı varsayılan olarak "Çalışan" rolünde başlar.
    let default_role = roles
        .iter()
        .find(|r| r.name == "Çalışan")
        .or(roles.first())
        .map(|r| r.id);
    let role_id = RwSignal::new(user.as_ref().map(|u| u.role_id).or(default_role));
    let password = RwSignal::new(String::new());
    let is_active = RwSignal::new(user.as_ref().is_none_or(|u| u.is_active));
    let locked = user.as_ref().is_some_and(|u| u.locked);

    let errors = FormErrors::new();
    let general_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let first_input = NodeRef::<html::Input>::new();
    Effect::new(move || {
        if let Some(input) = first_input.get() {
            let _ = input.focus();
        }
    });

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let input = UserInput {
            username: username.get_untracked().trim().to_owned(),
            display_name: display_name.get_untracked().trim().to_owned(),
            role_id: role_id.get_untracked().unwrap_or(Uuid::nil()),
            is_active: is_active.get_untracked(),
            new_password: Some(password.get_untracked()).filter(|p| !p.is_empty()),
        };
        errors.clear();
        general_error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::save_user(id, &input).await {
                Ok(user) => on_saved.run((user, creating)),
                Err(error) => {
                    password.set(String::new());
                    // Çakışma ya kullanıcı adındadır ya da "son yönetici" kuralındadır.
                    let field = error
                        .message()
                        .contains("kullanıcı adı")
                        .then_some("username");
                    show_save_error(&error, errors, general_error, field);
                    busy.set(false);
                }
            }
        });
    };

    // Parola yalnızca burada verilir: kullanıcının kendi parolasını değiştireceği bir ekran yok.
    let password_hint = if creating {
        "En az 10 karakter. Parola burada belirlenir; kullanıcıya siz iletin. Kullanıcı parolasını kendisi değiştiremez: değiştirmek için kullanıcıları yönetebilen biri bu sayfadan yenisini yazar."
    } else {
        "Boş bırakırsanız parola değişmez. Yazarsanız (en az 10 karakter) parola değişir, kilit açılır ve kullanıcının açık oturumları kapanır; yeni parolayı kullanıcıya siz iletin."
    };

    view! {
        <form on:submit=submit novalidate class="space-y-4 px-5 py-4">
            <div class="grid gap-4 sm:grid-cols-2">
                <TextField
                    label="Görünen ad"
                    value=display_name
                    errors
                    field="display_name"
                    max_length=100
                    node_ref=first_input
                    hint="Ekranda ve değişiklik geçmişinde görünen ad. Örnek: Ayşe Kaya"
                />
                <TextField
                    label="Kullanıcı adı"
                    value=username
                    errors
                    field="username"
                    max_length=32
                    autocomplete="off"
                    hint="Girişte yazılır. 3–32 karakter: küçük harf (Türkçe harf olmadan), rakam, nokta, tire ya da alt çizgi. Örnek: ayse.k"
                />
            </div>
            <Field
                label="Rol"
                error=errors.get("role_id")
                hint="Kullanıcının yapabildikleri rolünün izinlerinden gelir (\"Roller ve izinler\")."
            >
                <select
                    class=INPUT
                    on:change=move |event| role_id.set(event_target_value(&event).parse().ok())
                >
                    {roles
                        .iter()
                        .map(|role| {
                            let value = role.id;
                            view! {
                                <option
                                    value=value.to_string()
                                    selected=move || role_id.get() == Some(value)
                                >
                                    {role.name.clone()}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Field>
            <TextField
                label=if creating { "Parola" } else { "Yeni parola" }
                value=password
                errors
                field="new_password"
                input_type="password"
                autocomplete="new-password"
                hint=password_hint
            />
            {locked
                .then(|| {
                    view! {
                        <p class="rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                            "Hesap art arda yanlış parola nedeniyle kilitli. Kilit süre dolunca kendiliğinden açılır; \
                             hemen açmak için yeni parola verin."
                        </p>
                    }
                })}
            <Show when=move || !creating>
                <Checkbox
                    label="Aktif"
                    checked=is_active
                    hint="(pasif kullanıcı giriş yapamaz; açık oturumları hemen kapanır)"
                />
                {move || {
                    errors
                        .get("is_active")
                        .get()
                        .map(|message| view! { <p class="text-sm text-red-700">{message}</p> })
                }}
            </Show>
            <ErrorAlert message=general_error />
            <FormActions busy on_cancel=on_close />
        </form>
    }
}

/// Roller ve izinleri: her rol bir kart, izinler onay kutusu. Roller bir kez yüklenir; kart
/// kaydedilince liste yeniden kurulmaz (öteki kartlardaki kaydedilmemiş işaretler kalır).
#[component]
pub fn Roles() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let session = expect_context::<Session>();
    let roles = LocalResource::new(api::roles);
    // Bu ziyarette eklenen yeni roller (kimlikleri arayüzde üretilir). Kaydedilen yeni rol de
    // kendi kartında kalır.
    let drafts = RwSignal::new(Vec::<Uuid>::new());

    let saved = Callback::new(move |(role, created): (Role, bool)| {
        refresh_session(session);
        toasts.show(if created {
            format!("Rol eklendi: {}", role.name)
        } else {
            format!("Rol kaydedildi: {}", role.name)
        });
    });
    let discard = Callback::new(move |id: Uuid| drafts.update(|list| list.retain(|d| *d != id)));

    view! {
        <PageHeader
            title="Roller ve izinler"
            lead="Kullanıcının yapabildikleri rolünün izinlerinden gelir. Her rol kendi \"Kaydet\" düğmesiyle ayrı kaydedilir; kaydedilen değişiklik hemen geçerli olur, yeniden giriş gerekmez. Kullanıcıları yönetebilen en az bir aktif kullanıcı her zaman kalır."
            action="Yeni rol"
            show_action=true
            on_action=Callback::new(move |()| drafts.update(|list| list.push(Uuid::now_v7())))
        />
        <EveryoneCan />

        <div class="mt-4 grid gap-4 lg:grid-cols-2">
            // Var olan roller yalnızca yüklenince çizilir; taslaklar ayrı listede durur: yeni rol
            // eklemek ya da bir kartı kaydetmek öteki kartları yeniden kurmaz.
            {move || match roles.get() {
                None => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => {
                    view! { <LoadError message=format!("Roller yüklenemedi: {}", error.message()) /> }
                        .into_any()
                }
                Some(Ok(list)) => {
                    list.into_iter()
                        .map(|role| view! { <RoleCard role=Some(role) id=None on_saved=saved discard /> })
                        .collect_view()
                        .into_any()
                }
            }}
            <For each=move || drafts.get() key=|id| *id let:id>
                <RoleCard role=None id=Some(id) on_saved=saved discard />
            </For>
        </div>
    }
}

#[component]
fn RoleCard(
    role: Option<Role>,
    /// Yeni rolün kimliği; var olan rolde `None`.
    id: Option<Uuid>,
    on_saved: Callback<(Role, bool)>,
    discard: Callback<Uuid>,
) -> impl IntoView {
    let id = role
        .as_ref()
        .map(|r| r.id)
        .or(id)
        .unwrap_or_else(Uuid::now_v7);
    let name = RwSignal::new(role.as_ref().map(|r| r.name.clone()).unwrap_or_default());
    let granted: Vec<(Permission, RwSignal<bool>)> = Permission::ALL
        .into_iter()
        .map(|p| {
            let has = role.as_ref().is_some_and(|r| r.permissions.contains(&p));
            (p, RwSignal::new(has))
        })
        .collect();
    // Sunucudaki son hali: kart kaydedilince güncellenir (yeni rol artık var olan roldür).
    let stored = RwSignal::new(role);
    let creating = move || stored.with(Option::is_none);
    let is_system = move || stored.with(|r| r.as_ref().is_some_and(|r| r.is_system));
    // Karttaki değerler sunucudakinden farklı mı (kaydedilmemiş değişiklik).
    let dirty = {
        let granted = granted.clone();
        Memo::new(move |_| {
            stored.with(|stored| match stored {
                None => true,
                Some(role) => {
                    name.with(|name| name.trim() != role.name)
                        || granted
                            .iter()
                            .any(|(p, on)| on.get() != role.permissions.contains(p))
                }
            })
        })
    };

    let errors = FormErrors::new();
    let general_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = {
        let granted = granted.clone();
        move |event: SubmitEvent| {
            event.prevent_default();
            if busy.get_untracked() {
                return;
            }
            let input = RoleInput {
                name: name.get_untracked().trim().to_owned(),
                permissions: granted
                    .iter()
                    .filter(|(_, on)| on.get_untracked())
                    .map(|(p, _)| *p)
                    .collect(),
            };
            let created = stored.with_untracked(Option::is_none);
            let granted = granted.clone();
            errors.clear();
            general_error.set(None);
            busy.set(true);
            spawn_local(async move {
                match api::save_role(id, &input).await {
                    Ok(role) => {
                        // Kart sunucunun kaydettiği hale gelir; öteki kartlara dokunulmaz.
                        name.set(role.name.clone());
                        for (permission, on) in &granted {
                            on.set(role.permissions.contains(permission));
                        }
                        stored.set(Some(role.clone()));
                        busy.set(false);
                        on_saved.run((role, created));
                    }
                    Err(error) => {
                        let conflict_on_name = error.message().contains("adında bir rol");
                        show_save_error(
                            &error,
                            errors,
                            general_error,
                            conflict_on_name.then_some("name"),
                        );
                        busy.set(false);
                    }
                }
            });
        }
    };

    view! {
        <form on:submit=submit novalidate class="space-y-3 rounded-xl bg-white p-4 shadow-sm">
            <div class="flex flex-wrap items-end gap-3">
                <TextField
                    label="Rol adı"
                    value=name
                    errors
                    field="name"
                    max_length=50
                    class="min-w-0 flex-1"
                    disabled=Signal::derive(is_system)
                />
                <span class="pb-2 text-xs text-slate-500">
                    {move || {
                        stored
                            .with(|role| match role {
                                None => "yeni rol".to_owned(),
                                Some(role) => {
                                    format!(
                                        "{} aktif kullanıcı{}",
                                        role.user_count,
                                        if role.is_system { " · hazır rol" } else { "" },
                                    )
                                }
                            })
                    }}
                </span>
            </div>
            <ul class="space-y-2">
                {granted
                    .iter()
                    .map(|(permission, on)| {
                        let on = *on;
                        view! {
                            <li>
                                <label class="flex items-start gap-2 text-sm">
                                    <input
                                        type="checkbox"
                                        class="mt-0.5 h-4 w-4 rounded border-slate-300"
                                        prop:checked=move || on.get()
                                        on:change=move |event| on.set(event_target_checked(&event))
                                    />
                                    <span>
                                        <span class="block font-medium">{permission.label()}</span>
                                        <span class="block text-xs text-slate-500">
                                            {permission.description()}
                                        </span>
                                    </span>
                                </label>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            <ErrorAlert message=general_error />
            <div class="flex flex-wrap items-center justify-end gap-3 border-t border-slate-200 pt-3">
                <Show when=move || dirty.get() && !creating()>
                    <span class="mr-auto text-xs text-amber-800">"Kaydedilmemiş değişiklik var."</span>
                </Show>
                <Show when=creating>
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| discard.run(id)>
                        "Vazgeç"
                    </button>
                </Show>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet" }}
                </button>
            </div>
        </form>
    }
}
