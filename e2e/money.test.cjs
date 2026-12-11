// Para, gider ve personel ekranları (Faz 2 3.6–3.9): tahsilat ve ödeme, çek, vade ve bakiye,
// cari ekstresi, virman ve bozdurma, sahip hareketi, masraf, maaş. Veri: e2e/seed.sql ve
// betiğin API ile açtığı kayıtlar (tedarikçiler, kasa/banka hesapları, faturalar, ithalat dosyası).
// Para sayfalarında pencere yoktur: formlar düğmenin ya da kartın altında açılan bölümlerdir
// (`region`), hesap formu kendi sayfasındadır, silme ve geri alma onay penceresiyle sorulur.
const { chromium, exe, BASE, out, action, hasAction, actionNames } = require('./lib.cjs');

const DAY = 86400000;
const iso = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const daysFromToday = n => iso(new Date(Date.now() + n * DAY));

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900)); if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  watch(page);
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-money-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  const shot = name => page.screenshot({ path: `${out}/money-${name}.png`, fullPage: true });
  const toast = re => page.getByText(re).first().waitFor({ timeout: 8000 });
  const pick = async (label, text, option, p = page) => {
    await p.getByRole('searchbox', { name: label }).fill(text);
    await p.getByRole('option', { name: option }).first().dispatchEvent('mousedown');
    await p.waitForFunction(([l, o]) => document.querySelector(`input[aria-label="${l}"]`)?.placeholder.includes(o), [label, option.source]);
  };
  const selectByText = async (label, text) => {
    const select = page.locator('label', { has: page.getByText(label, { exact: true }) }).locator('select').last();
    // Seçenekler sunucudan gelince dolar.
    await select.locator('option', { hasText: text }).first().waitFor({ state: 'attached' });
    const value = await select.evaluate((s, t) => [...s.options].find(o => o.textContent.includes(t))?.value, text);
    if (!value) throw new Error(`${label}: "${text}" seçeneği yok`);
    await select.selectOption(value);
  };
  // "Kesinleştir…" taslağı kaydeder ve sayfada özet açar; asıl düğme özettedir.
  const post = async (title, summary) => {
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    const panel = page.getByRole('region', { name: title });
    if (summary) await panel.getByText(summary).first().waitFor();
    await panel.getByRole('button', { name: 'Kesinleştir', exact: true }).click();
  };

  // Kart listeleri ve satırları.
  const cardIn = (list, text, p = page) => p.getByRole('list', { name: list }).getByRole('listitem').filter({ hasText: text });
  const allocation = no => cardIn('Kapatılan belgeler', no);
  const cheque = no => cardIn('Çekler', no);
  const account = (name, p = page) => cardIn('Kasa ve banka hesapları', name, p);
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere (dialog) açıldı'); };
  const fits = async (p, where) => {
    const extra = await p.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (extra > 2) throw new Error(`${where}: yatay taşma ${extra}px`);
  };

  await login(page, 'ali', 'deneme-parola-1');

  // Deneme verisi. Kur farkı görünsün diye iki günün EUR kuru elle değiştirilir (diğer günler 50).
  const old = { invoice: daysFromToday(-75), cheque: daysFromToday(-10), collection: daysFromToday(-5) };
  const ids = await page.evaluate(async old => {
    const call = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const t = await r.text();
      if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
      return t ? JSON.parse(t) : null;
    };
    const uuid = () => crypto.randomUUID();
    const roles = await call('GET', '/api/v1/roles');
    await call('PUT', '/api/v1/users/' + uuid(), { username: 'ayse', display_name: 'Ayşe Kaya', role_id: roles.find(r => r.name === 'Çalışan').id, is_active: true, new_password: 'calisan-parola-1' });
    const intern = uuid();
    await call('PUT', '/api/v1/roles/' + intern, { name: 'Stajyer', permissions: [] });
    await call('PUT', '/api/v1/users/' + uuid(), { username: 'can', display_name: 'Can Demir', role_id: intern, is_active: true, new_password: 'stajyer-parola-1' });
    await call('PUT', `/api/v1/rates/${old.invoice}/EUR/buying`, { rate: '48' });
    await call('PUT', `/api/v1/rates/${old.cheque}/EUR/buying`, { rate: '49' });
    const party = (name, currency, origin, terms, days) => call('PUT', '/api/v1/parties/' + uuid(), {
      name, is_customer: false, is_supplier: true, tax_office: null, tax_no: null, address: null, phone: null, email: null,
      default_currency: currency, payment_term_days: days, default_discount_percent: '0', credit_limits: [],
      supplier_origin: origin, supplier_payment_terms: terms, iban: null, swift: null, notes: null, is_active: true,
    });
    const local = (await party('Medikal Tedarik A.Ş.', 'TRY', 'turkey', 'deferred', 30)).id;
    const abroad = (await party('Nordic Lab AB', 'EUR', 'abroad', 'prepaid', 0)).id;
    for (const [kind, name, currency] of [['bank', 'Garanti EUR', 'EUR'], ['bank', 'Garanti TL', 'TRY'], ['cash', 'Merkez kasa', 'TRY']]) {
      const account = await call('PUT', '/api/v1/money-accounts/' + uuid(), { kind, name, currency, iban: null, is_active: true });
      // Kasa eksiye düşemez: giderler ve maaşlar için işletme sahibi önce kasaya para koyar.
      if (kind === 'cash') await call('PUT', '/api/v1/owner-movements/' + uuid(), { moved_on: old.invoice, money_account_id: account.id, direction: 'deposit', amount: '100000', notes: null });
    }
    const customer = '01900000-0000-7000-8000-0000000000c1';
    const product = '01900000-0000-7000-8000-0000000000a3'; // MED-1, stokta 50
    const sale = async (date, quantity) => {
      const id = uuid();
      await call('PUT', '/api/v1/sales-invoices/' + id, { customer_id: customer, invoice_date: date, currency: 'EUR', lines: [{ id: uuid(), product_id: product, description: 'KÜLTÜR BESİYERİ', quantity, unit_price: '100', discount_percent: '0', vat_percent: '16' }] });
      const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
      return (await call('POST', `/api/v1/sales-invoices/${id}/post`, { form_no: preview.suggested_form_no })).invoice_no;
    };
    // 60 gün vadeli müşteri: ilki vadesi geçmiş, ikincisi vadesi gelmemiş.
    const s1 = await sale(old.invoice, 5);
    const s2 = await sale(old.cheque, 2);
    const purchase = uuid();
    await call('PUT', '/api/v1/purchase-invoices/' + purchase, { supplier_id: local, supplier_invoice_no: 'MT-2026-881', invoice_date: old.cheque, currency: 'TRY', lines: [{ id: uuid(), product_id: product, quantity: 10, unit_price: '1000', vat_percent: '20', expiry_date: '2027-12-31', lot_no: 'L-77' }] });
    await call('POST', `/api/v1/purchase-invoices/${purchase}/post`);
    const importFile = uuid();
    await call('PUT', '/api/v1/import-files/' + importFile, { supplier_id: abroad, opened_on: old.collection, allocation_basis: 'value' });
    return { s1, s2, importFile };
  }, old);
  // s1: 5 × 100 + %16 = 580 EUR; s2: 2 × 100 + %16 = 232 EUR.

  let firstPayment;
  await step('collection-partial', async () => {
    await page.getByRole('link', { name: 'Tahsilatlar' }).click();
    await page.getByRole('heading', { name: 'Tahsilatlar' }).waitFor();
    // Boş liste sıradaki adımı söyler.
    await page.getByText('Henüz tahsilat yok.').waitFor();
    await page.getByText('"Yeni tahsilat" ile ilkini girin.').waitFor();
    await page.getByRole('button', { name: 'Yeni tahsilat' }).click();
    await page.waitForURL('**/tahsilat/yeni');
    await pick('Müşteri', 'ışık', /Işık Tüp Bebek/);
    await page.getByLabel('Tarih', { exact: true }).fill(old.collection);
    await selectByText('Giren hesap', 'Garanti EUR');
    // Para birimi değişince seçili hesap temizlenir (hesap o para biriminde değildir).
    const accountSelect = page.locator('label', { has: page.getByText('Giren hesap', { exact: true }) }).locator('select');
    await page.getByLabel('Para birimi').selectOption('TRY');
    await page.waitForFunction(s => s.value === '', await accountSelect.elementHandle());
    await page.getByLabel('Para birimi').selectOption('EUR');
    // EUR kasası yok: nakitte liste boş kalır; uyarı hesabın nerede açılacağını söyler.
    const noAccount = page.getByText('EUR kasa hesabı yok. Para birimini değiştirin ya da');
    await page.getByLabel('Yöntem').selectOption('cash');
    await noAccount.waitFor();
    const openAccount = noAccount.getByRole('link', { name: 'EUR hesabı açın' });
    if (await openAccount.getAttribute('href') !== '/kasa-banka/yeni?para=EUR&tur=kasa') throw new Error('hesap açma bağlantısı');
    await page.getByLabel('Yöntem').selectOption('transfer');
    await noAccount.waitFor({ state: 'hidden' });
    await selectByText('Giren hesap', 'Garanti EUR');
    // "Kapat" kutusu. Tutar boşken işaretlenen belgenin tamamı yazılır; tutar toplamı izler.
    const amountInput = page.getByLabel('Tutar', { exact: true });
    const box = no => page.getByRole('checkbox', { name: `${no} kapatılsın` });
    const settled = no => page.getByLabel(`${no} kapatılan`);
    const valueIs = async (input, want) => {
      await page.waitForFunction(([e, w]) => e.value === w, [await input.elementHandle(), want])
        .catch(async () => { throw new Error(`"${want}" beklendi, "${await input.inputValue()}" var`); });
    };
    await box(ids.s1).check();
    await valueIs(settled(ids.s1), '580,00');
    await valueIs(amountInput, '580,00');
    await box(ids.s1).uncheck();
    await valueIs(settled(ids.s1), '');
    await valueIs(amountInput, '');
    // Tutar yazılıysa işaret sırası dağıtım sırasıdır: önce s2 (232), s1'e kalan 468.
    await amountInput.fill('700,00');
    await box(ids.s2).check();
    await valueIs(settled(ids.s2), '232,00');
    await box(ids.s1).check();
    await valueIs(settled(ids.s1), '468,00');
    await valueIs(amountInput, '700,00');
    await box(ids.s1).uncheck();
    await box(ids.s2).uncheck();
    // Tutar bitince kutu işaretlenmez ve not çıkar.
    await amountInput.fill('500,00');
    await box(ids.s1).check();
    await valueIs(settled(ids.s1), '500,00');
    await box(ids.s2).click();
    await page.getByText('Tutarın tamamı dağıtıldı. Başka belge için bir işareti kaldırın ya da tutarı artırın.').waitFor();
    if (await box(ids.s2).isChecked()) throw new Error('tutar bitince kutu işaretli kaldı');
    await valueIs(settled(ids.s2), '');
    await box(ids.s1).uncheck();
    await amountInput.fill('700,00');
    await page.getByRole('button', { name: 'Vade sırasıyla dağıt' }).click();
    const v1 = await settled(ids.s1).inputValue();
    const v2 = await settled(ids.s2).inputValue();
    if (v1 !== '580,00' || v2 !== '120,00') throw new Error(`dağıtım ${v1} / ${v2}`);
    // Dağıtılan belgelerin kutusu işaretli görünür.
    if (!(await box(ids.s1).isChecked()) || !(await box(ids.s2).isChecked())) throw new Error('dağıtılan belgeler işaretli değil');
    await page.getByText('Tutarın tamamı belgelere eşleniyor.').waitFor();
    // Kapatılan tutar tahsilatı aşarsa uyarı hata olarak görünür.
    await page.getByLabel(`${ids.s2} kapatılan`).fill('200,00');
    await page.getByRole('alert').filter({ hasText: 'Kapatılan tutar tahsilatı 80,00 EUR aşıyor.' }).waitFor();
    await page.getByLabel(`${ids.s2} kapatılan`).fill('120,00');
    await page.getByText('Tutarın tamamı belgelere eşleniyor.').waitFor();
    // Kaydedilmemiş değişiklik varken listeye dönmek sorulur.
    await page.getByRole('link', { name: '← Tahsilatlar' }).click();
    const leave = page.getByRole('alertdialog', { name: 'Kaydedilmemiş değişiklikler' });
    await leave.getByRole('button', { name: 'Sayfada kal' }).click();
    await leave.waitFor({ state: 'detached' });
    await shot('01-tahsilat-taslak');
    // Onay özeti: cari, tutar, hesap, hangi belge tamamen, hangisi kısmen kapanır.
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    const summary = page.getByRole('region', { name: 'Tahsilatı kesinleştir' });
    await summary.getByText(`${ids.s1}: 580,00 EUR kapanır, belge tamamen kapanır`).waitFor();
    await summary.getByText(`${ids.s2}: 120,00 EUR kapanır, 112,00 EUR açık kalır`).waitFor();
    await summary.getByText('Garanti EUR', { exact: true }).waitFor();
    await shot('01b-tahsilat-onayi');
    await summary.getByRole('button', { name: 'Kesinleştir', exact: true }).click();
    await page.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    firstPayment = page.url();
    // s1 kur 48'den kesildi, 50'den tahsil: 580 × 2 = 1.160 TL kur farkı geliri.
    await allocation(ids.s1).getByText('1.160,00 TRY').waitFor();
    await shot('02-tahsilat-kesin');
  });

  await step('cheque-collect', async () => {
    await page.goto(BASE + '/tahsilat/yeni');
    await pick('Müşteri', 'ışık', /Işık Tüp Bebek/);
    await page.getByLabel('Tarih', { exact: true }).fill(old.cheque);
    await page.getByLabel('Yöntem').selectOption('cheque');
    // Bütün eksikler tek basışta görünür: tutar, çek no, banka, vade.
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    await page.getByRole('alert').filter({ hasText: '4 yerde düzeltme gerekiyor.' }).waitFor();
    for (const text of ['Tutarı yazın. Örnek: 1.234,56', 'Çek numarasını yazın.', 'Çekin bankasını yazın.', 'Çekin vadesini seçin.']) {
      await page.getByText(text, { exact: true }).waitFor();
    }
    // Hata alanın etiketinin içinde yazar: etiketin adı artık "Tutar …" ile başlar.
    await page.getByLabel(/^Tutar/).fill('112,00');
    await page.getByLabel(/^Çek no/).fill('CHK-1001');
    await page.getByLabel(/^Banka/).fill('Ziraat');
    await page.getByLabel(/^Vade/).fill(daysFromToday(20));
    await page.getByRole('button', { name: 'Vade sırasıyla dağıt' }).click();
    await post('Tahsilatı kesinleştir', /CHK-1001 · Ziraat · vade/);
    await page.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    await page.getByText(/Çek CHK-1001/).waitFor();
    await page.getByRole('link', { name: 'Çekler' }).click();
    await page.getByRole('heading', { name: 'Çekler' }).waitFor();
    // Çek kartı: numara ve banka, müşteri bağlantısı, vade ve kalan gün, tutar, durum.
    const card = cheque('CHK-1001');
    await card.getByText('CHK-1001 · Ziraat').waitFor();
    await card.getByText('20 gün kaldı').waitFor();
    await card.getByText('112,00 EUR').waitFor();
    await card.getByText('portföyde', { exact: true }).waitFor();
    const customer = await card.getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).getAttribute('href');
    if (customer !== '/cariler/01900000-0000-7000-8000-0000000000c1') throw new Error('müşteri bağlantısı ' + customer);
    await shot('03-cekler');
    // Tahsil formu çekin kartının altında açılır (pencere değil).
    await card.getByRole('button', { name: 'Tahsil', exact: true }).click();
    const panel = card.getByRole('region', { name: 'Çek tahsili: CHK-1001' });
    await panel.getByText(/Tahsil geri alınamaz/).waitFor();
    await noDialog();
    if (await panel.getByText('Banka hesabı', { exact: true }).count()) throw new Error('hesap kutusu hâlâ "Banka hesabı"');
    await selectByText('Paranın girdiği hesap', 'Garanti EUR');
    await shot('03b-cek-tahsil-bolumu');
    await panel.getByRole('button', { name: 'Tahsil et' }).click();
    // Kayıtlı değer 112 × 49; bugün 112 × 50 → 112 TL kur farkı.
    await toast(/Çek tahsil edildi\. Kur farkı: 112,00 TRY/);
    // Portföyde çek kalmadı: boş liste hata gibi görünmez, ne yapılacağını söyler.
    await page.getByText('Portföyde bekleyen çek yok.').waitFor();
    await shot('04-cek-tahsil-edildi');
  });

  await step('void-and-rematch', async () => {
    await page.goto(firstPayment);
    await page.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    // "Geri al" onay ister; "Vazgeç" hiçbir şeyi değiştirmez.
    const row = allocation(ids.s2);
    await row.getByRole('button', { name: 'Geri al' }).click();
    const confirm = row.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText(/belge yeniden açılır, tutar carinin avansına döner\. Bugünün tarihiyle kaydedilir/).waitFor();
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await confirm.waitFor({ state: 'detached' });
    if (await page.getByText('Eşlenmemiş (avans)').count()) throw new Error('vazgeçince eşleştirme geri alındı');
    await row.getByRole('button', { name: 'Geri al' }).click();
    await shot('05a-geri-al-onayi');
    await confirm.getByRole('button', { name: 'Geri al' }).click();
    await toast(/Eşleştirme geri alındı/);
    await page.getByText('Eşlenmemiş (avans): 120,00 EUR').waitFor();
    // "Kapat" kutusu eşlenmemiş kısmı yazar: s2'nin açık tutarı 232, eşlenmemiş 120.
    await page.getByRole('checkbox', { name: `${ids.s2} kapatılsın` }).check();
    await page.waitForFunction(l => document.querySelector(`input[aria-label="${l}"]`)?.value === '120,00', `${ids.s2} kapatılan`);
    await page.getByRole('button', { name: 'Eşle', exact: true }).click();
    await toast(/^Eşlendi\.$/);
    await page.getByText('geri alındı').first().waitFor();
    await shot('05-geri-al-ve-esle');
  });

  await step('collection-cancel', async () => {
    await page.goto(BASE + '/tahsilat/yeni');
    await pick('Müşteri', 'ışık', /Işık Tüp Bebek/);
    await selectByText('Giren hesap', 'Garanti EUR');
    await page.getByLabel('Tutar', { exact: true }).fill('100,00');
    await page.getByText(/avans olarak kalır/).first().waitFor();
    await post('Tahsilatı kesinleştir', 'Eşlenmeyen 100,00 EUR carinin hesabında avans olarak kalır.');
    await page.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    // İptal bölümü başlığın altında açılır (pencere değil); neden zorunludur.
    await page.getByRole('button', { name: 'İptal et' }).click();
    const panel = page.getByRole('region', { name: /^Tahsilat TH-.* iptal edilsin mi\?$/ });
    await panel.getByText(/İptal geri alınamaz/).waitFor();
    await noDialog();
    await panel.getByRole('button', { name: 'İptal et' }).click();
    await panel.getByText('Nedeni yazın.').waitFor();
    await panel.getByLabel('Neden').fill('Yanlış müşteriye girildi');
    await shot('06a-iptal-bolumu');
    await panel.getByRole('button', { name: 'İptal et' }).click();
    await toast(/^Tahsilat iptal edildi\.$/);
    await page.getByText('İptal nedeni: Yanlış müşteriye girildi').waitFor();
    // Liste kartlarla; durum süzgeci etiketli, boş sonuç süzgeci temizletir.
    await page.goto(BASE + '/tahsilat');
    const cards = page.getByRole('list', { name: 'Tahsilatlar' }).getByRole('listitem');
    await cards.nth(2).waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption({ label: 'Kesinleşenler' });
    await page.waitForFunction(() => document.querySelectorAll('ul[aria-label="Tahsilatlar"] > li').length === 2);
    await cards.first().getByText('kesinleşti').waitFor();
    await page.getByRole('searchbox', { name: 'Tahsilatlarda ara' }).fill('böyle bir kayıt yok');
    await page.getByText('Bu aramaya ve süzgece uyan tahsilat yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await cards.nth(2).waitFor();
    await cards.filter({ hasText: 'iptal' }).first().waitFor();
    await shot('06-tahsilat-listesi');
  });

  await step('account-form', async () => {
    // Hesap formu kendi sayfasında: /kasa-banka/yeni ve /kasa-banka/{id}/duzenle.
    await page.getByRole('link', { name: 'Kasa ve banka' }).click();
    await page.getByRole('heading', { name: 'Hesaplar' }).waitFor();
    await page.getByRole('button', { name: 'Yeni hesap' }).click();
    await page.waitForURL('**/kasa-banka/yeni');
    await page.getByRole('heading', { name: 'Yeni kasa/banka hesabı' }).waitFor();
    await noDialog();
    await page.getByLabel('Tür').selectOption('cash');
    if (await page.getByLabel('IBAN').count()) throw new Error('kasada IBAN sorulmamalı');
    await page.getByLabel('Hesap adı').fill('Kasa EUR');
    await shot('07a-hesap-formu');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Hesap açıldı: Kasa EUR/);
    // Sıradaki iş açılış bakiyesidir: liste bağlantısını gösterir; "Tamam" notu kapatır.
    await page.waitForURL(/\/kasa-banka\?acildi=[0-9a-f-]{36}$/);
    const next = page.getByRole('status').filter({ hasText: 'Hesap açıldı: Kasa EUR.' });
    if (await next.getByRole('link', { name: 'Açılış bakiyesini yazın →' }).getAttribute('href') !== '/acilis') throw new Error('açılış bağlantısı');
    await next.getByRole('button', { name: 'Tamam' }).click();
    await page.waitForURL(/\/kasa-banka$/);
    await next.waitFor({ state: 'detached' });
    const card = account('Kasa EUR');
    await card.getByText('Kasa · EUR').waitFor();
    await card.getByText('0,00 EUR').waitFor();
    // Kalem simgesi düzenleme sayfasını açar.
    await card.getByRole('link', { name: 'Düzenle' }).click();
    await page.waitForURL(/\/kasa-banka\/[0-9a-f-]{36}\/duzenle$/);
    await page.getByRole('heading', { name: 'Hesabı düzenle' }).waitFor();
    if (await page.getByLabel('Hesap adı').inputValue() !== 'Kasa EUR') throw new Error('hesap adı forma gelmedi');
    if (!(await page.getByLabel('Tür').isDisabled())) throw new Error('açılmış hesabın türü değiştirilebiliyor');
    // Adres yenilenince de aynı hesap açılır.
    await page.reload();
    await page.getByRole('heading', { name: 'Hesabı düzenle' }).waitFor();
    await page.getByLabel('Hesap adı').fill('Kasa EUR (eski)');
    await page.getByLabel('Aktif').uncheck();
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Hesap kaydedildi: Kasa EUR \(eski\)/);
    await page.waitForURL(/\/kasa-banka$/);
    await account('Garanti EUR').waitFor();
    if (await account('Kasa EUR').count()) throw new Error('pasif hesap listede');
    await page.getByLabel('Pasifleri de göster').check();
    await account('Kasa EUR (eski)').getByText('pasif').waitFor();
    await page.getByLabel('Pasifleri de göster').uncheck();
  });

  await step('transfer-exchange-owner', async () => {
    await page.getByRole('link', { name: 'Kasa ve banka' }).click();
    await page.getByRole('heading', { name: 'Hesaplar' }).waitFor();
    // Formlar düğmelerinin altında açılır; aynı anda yalnızca biri.
    await page.getByRole('button', { name: 'Virman / bozdurma' }).click();
    const transfer = page.getByRole('region', { name: 'Virman / döviz bozdurma' });
    await transfer.waitFor();
    await noDialog();
    await selectByText('Çıkan hesap', 'Garanti EUR');
    await selectByText('Giren hesap', 'Garanti TL');
    await transfer.getByLabel('Çıkan tutar').fill('500,00');
    await transfer.getByLabel('Giren tutar').fill('25.500,00');
    await shot('07b-bozdurma-bolumu');
    await transfer.getByRole('button', { name: 'Bozdurmayı kaydet' }).click();
    await toast(/Bozdurma kaydedildi\. Kur farkı/);
    await transfer.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Virman / bozdurma' }).click();
    await selectByText('Çıkan hesap', 'Garanti TL');
    await selectByText('Giren hesap', 'Merkez kasa');
    await transfer.getByLabel('Çıkan tutar').fill('3.000,00');
    if (await transfer.getByLabel('Giren tutar').count()) throw new Error('virmanda giren tutar sorulmamalı');
    await transfer.getByRole('button', { name: 'Virmanı kaydet' }).click();
    await toast(/^Virman kaydedildi\.$/);
    // İptal edilecek küçük bir virman daha.
    await page.getByRole('button', { name: 'Virman / bozdurma' }).click();
    await selectByText('Çıkan hesap', 'Garanti TL');
    await selectByText('Giren hesap', 'Merkez kasa');
    await transfer.getByLabel('Çıkan tutar').fill('10,00');
    // Öteki düğme bu bölümü kapatıp kendi bölümünü açar.
    await page.getByRole('button', { name: 'Kasaya koy / kasadan al' }).click();
    const owner = page.getByRole('region', { name: 'Kasaya koy / kasadan al' });
    await owner.getByText(/Gider ya da gelir sayılmaz/).waitFor();
    if (await transfer.count()) throw new Error('iki bölüm birlikte açık');
    // Hesap kodu açıklamada değil, müşavir satırındadır.
    if (await owner.locator('form > div > p').filter({ hasText: '331' }).count()) throw new Error('açıklamada hesap kodu');
    await owner.getByText('Muhasebe ayrıntısı (müşavir için)').click();
    await owner.getByText('331 Ortaklara Borçlar hesabına yazılır.').waitFor();
    await selectByText('Hesap', 'Merkez kasa');
    await owner.getByLabel('Tutar').fill('500,00');
    await owner.getByRole('button', { name: 'Hareketi kaydet' }).click();
    await page.getByText(/Sahip kasadan aldı/).waitFor();
    await page.getByRole('button', { name: 'Virman / bozdurma' }).click();
    await selectByText('Çıkan hesap', 'Garanti TL');
    await selectByText('Giren hesap', 'Merkez kasa');
    await transfer.getByLabel('Çıkan tutar').fill('10,00');
    await transfer.getByRole('button', { name: 'Virmanı kaydet' }).click();
    await toast(/^Virman kaydedildi\.$/);
    // İptal: neden, iptal edilen satırın altında açılan bölümde sorulur.
    const recent = page.getByRole('list', { name: 'Son işlemler' }).getByRole('listitem');
    const small = recent.filter({ hasText: 'Virman: Garanti TL → Merkez kasa · 10,00 TRY' });
    await small.getByRole('button', { name: 'İptal et' }).click();
    const cancel = small.getByRole('region', { name: 'Virman iptal edilsin mi?' });
    await cancel.getByText(/İptal geri alınamaz/).waitFor();
    await noDialog();
    await cancel.getByLabel('Neden').fill('Yanlış tutar');
    await cancel.getByRole('button', { name: 'İptal et' }).click();
    await toast(/^İşlem iptal edildi\.$/);
    await small.getByText('iptal', { exact: true }).waitFor();
    if (await small.getByRole('button', { name: 'İptal et' }).count()) throw new Error('iptal edilmiş işlemde İptal et');
    // Hesap kartı: tür, para birimi, bakiye. 700 + 112 tahsilat − 500 bozdurma = 312 EUR.
    const eur = account('Garanti EUR');
    await eur.getByText('Banka · EUR').waitFor();
    await eur.getByText('312,00 EUR', { exact: true }).waitFor();
    // 25.500 − 3.000 (10 TL'lik virman iptal).
    await account('Garanti TL').getByText('22.500,00 TRY', { exact: true }).waitFor();
    await shot('07-kasa-banka');
    // Kartın tamamı hesabın hareketlerini açar.
    await eur.getByRole('link', { name: 'Garanti EUR' }).click();
    await page.getByRole('heading', { name: /Garanti EUR · hareketler/ }).waitFor();
    await page.getByText('Kapanış').waitFor();
    await shot('08-hesap-hareketleri');
    // Hareketi olmayan dönemde boş satır ve süzgeci temizleme.
    await page.getByLabel('Başlangıç').fill(daysFromToday(40));
    await page.getByText('Bu tarih aralığında hareket yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('Bu tarih aralığında hareket yok.').waitFor({ state: 'detached' });
  });

  await step('supplier-payment', async () => {
    await page.getByRole('link', { name: 'Ödemeler' }).click();
    await page.getByText('Henüz ödeme yok.').waitFor();
    await page.getByRole('button', { name: 'Yeni ödeme' }).click();
    await pick('Tedarikçi', 'medikal', /Medikal Tedarik/);
    await selectByText('Çıkan hesap', 'Garanti TL');
    await page.getByLabel('Tutar', { exact: true }).fill('5.000,00');
    await page.getByRole('button', { name: 'Vade sırasıyla dağıt' }).click();
    await page.getByText('Tutarın tamamı belgelere eşleniyor.').waitFor();
    await post('Ödemeyi kesinleştir', /MT-2026-881: 5\.000,00 TRY kapanır/);
    await page.getByRole('heading', { name: /^Ödeme / }).waitFor();
    await shot('09-tedarikci-odemesi');
  });

  await step('import-advance', async () => {
    await page.goto(`${BASE}/odemeler/yeni?dosya=${ids.importFile}`);
    await page.getByRole('heading', { name: /İthalat ön ödemesi/ }).waitFor();
    // Tedarikçi dosyadan seçili gelir (sunucu başkasını kabul etmez) ve değiştirilemez.
    await page.waitForFunction(() => document.querySelector('input[aria-label="Tedarikçi"]')?.placeholder.includes('Nordic Lab'));
    if (!(await page.getByRole('searchbox', { name: 'Tedarikçi' }).isDisabled())) throw new Error('ön ödemede tedarikçi değiştirilebiliyor');
    await page.getByText(/IMP-\d{4}-\d+ numaralı ithalat dosyasının ön ödemesidir/).waitFor();
    // Hesap kodu açıklamada değil, müşavir satırında.
    if (await page.locator('p', { hasText: 'ithalat dosyasının ön ödemesidir' }).filter({ hasText: '159' }).count()) throw new Error('açıklamada hesap kodu');
    await selectByText('Çıkan hesap', 'Garanti EUR');
    await page.getByLabel('Tutar', { exact: true }).fill('100,00');
    if (await page.getByRole('button', { name: 'Vade sırasıyla dağıt' }).count()) throw new Error('ön ödemede eşleştirme olmamalı');
    await shot('10a-ithalat-on-odeme-taslak');
    await post('Ödemeyi kesinleştir', 'İthalat ön ödemesi fatura kapatmaz; mal gelince faturaya sayılır.');
    await page.getByText(/İthalat ön ödemesi ·/).waitFor();
    await shot('10-ithalat-on-odeme');
  });

  await step('draft-save-delete', async () => {
    await page.goto(BASE + '/tahsilat/yeni');
    await pick('Müşteri', 'ışık', /Işık Tüp Bebek/);
    await selectByText('Giren hesap', 'Garanti EUR');
    await page.getByLabel('Tutar', { exact: true }).fill('50,00');
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await toast(/Taslak kaydedildi/);
    await page.waitForURL(/\/tahsilat\/[0-9a-f-]{36}$/);
    // Kaydedilince çıkış sorulmaz.
    await page.getByRole('link', { name: '← Tahsilatlar' }).click();
    await page.waitForURL(/\/tahsilat$/);
    await cardIn('Tahsilatlar', 'Taslak').getByRole('link', { name: 'Taslak' }).click();
    await page.waitForURL(/\/tahsilat\/[0-9a-f-]{36}$/);
    await page.reload();
    await page.getByRole('heading', { name: /Taslak tahsilat/ }).waitFor();
    if (await page.getByLabel('Tutar', { exact: true }).inputValue() !== '50,00') throw new Error('taslak tutarı geri gelmedi');
    // Silme onay ister; "Vazgeç" taslağı bırakır.
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText(/Bu taslak silinecek/).waitFor();
    await noDialog();
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await confirm.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await confirm.getByRole('button', { name: 'Sil', exact: true }).click();
    await toast(/Taslak silindi/);
    await page.waitForURL(/\/tahsilat$/);
  });

  await step('cheque-endorse-bounce', async () => {
    // İki çek daha (eşleşmesiz, avans olarak) API ile.
    await page.evaluate(async today => {
      for (const no of ['CHK-2002', 'CHK-2003']) {
        const id = crypto.randomUUID();
        const body = { direction: 'in', party_id: '01900000-0000-7000-8000-0000000000c1', payment_date: today, method: 'cheque', money_account_id: null,
          cheque: { cheque_no: no, bank_name: 'Akbank', drawer: null, due_date: today }, currency: 'EUR', amount: '40', conversion_rate: null,
          import_file_id: null, notes: null, allocations: [] };
        for (const [method, url, data] of [['PUT', '/api/v1/payments/' + id, body], ['POST', `/api/v1/payments/${id}/post`, {}]]) {
          const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(data) });
          if (!r.ok) throw new Error(await r.text());
        }
      }
    }, daysFromToday(0));
    await page.goto(BASE + '/cekler');
    // Listede aynı anda yalnızca bir bölüm açık olur.
    await cheque('CHK-2003').getByRole('button', { name: 'Tahsil', exact: true }).click();
    await cheque('CHK-2003').getByRole('region', { name: 'Çek tahsili: CHK-2003' }).waitFor();
    await cheque('CHK-2002').getByRole('button', { name: 'Ciro' }).click();
    const endorse = cheque('CHK-2002').getByRole('region', { name: 'Çek cirosu: CHK-2002' });
    await endorse.waitFor();
    if (await page.getByRole('region', { name: /^Çek tahsili/ }).count()) throw new Error('iki çekin bölümü birlikte açık');
    await noDialog();
    await pick('Tedarikçi', 'nordic', /Nordic Lab/);
    await endorse.getByText('Açık alış faturası yok; çek tedarikçide avans olarak kalır.').waitFor();
    await shot('10c-cek-ciro-bolumu');
    await endorse.getByRole('button', { name: 'Ciro et' }).click();
    await toast(/Çek ciro edildi/);
    await cheque('CHK-2003').getByRole('button', { name: 'Karşılıksız / iade' }).click();
    const bounce = cheque('CHK-2003').getByRole('region', { name: 'Karşılıksız / iade: CHK-2003' });
    await bounce.getByText(/Bu işlem geri alınamaz/).waitFor();
    // Onay düğmesi işin adını taşır ("Kaydet" değil) ve iade işaretine göre değişir.
    if (await bounce.getByRole('button', { name: 'Kaydet' }).count()) throw new Error('düğme hâlâ "Kaydet"');
    await bounce.getByLabel('Müşteriye iade edildi').check();
    await bounce.getByRole('button', { name: 'İade edildi olarak işaretle' }).waitFor();
    await bounce.getByLabel('Müşteriye iade edildi').uncheck();
    await bounce.getByLabel('Neden').fill('Bankadan karşılıksız döndü');
    await bounce.getByRole('button', { name: 'Karşılıksız olarak işaretle' }).click();
    await toast(/müşterinin borcu geri açıldı/);
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('all');
    await cheque('CHK-2002').getByText('ciro edildi', { exact: true }).waitFor();
    await cheque('CHK-2002').getByText('ciro: Nordic Lab AB').waitFor();
    await cheque('CHK-2003').getByText('karşılıksız', { exact: true }).waitFor();
    if (await cheque('CHK-2003').getByRole('button').count()) throw new Error('portföyde olmayan çekte işlem düğmesi');
    await shot('10b-cekler-tumu');
    // Süzgeç her şeyi gizlerse boş liste bunu söyler ve süzgeci temizletir.
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('returned');
    await page.getByText('Bu durumda çek yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('Portföyde bekleyen çek yok.').waitFor();
    // Çeki portföyden çıkmış tahsilat iptal edilemez: düğme gösterilmez, nedeni yazar.
    await page.getByRole('button', { name: 'Tüm çekleri göster' }).click();
    await cheque('CHK-1001').getByRole('link', { name: 'CHK-1001 · Ziraat' }).click();
    await page.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    await page.getByText(/çeki artık portföyde değil/).waitFor();
    if (await page.getByRole('button', { name: 'İptal et' }).count()) throw new Error('çeki tahsil edilmiş tahsilatta İptal et');
    if (await page.getByRole('button', { name: 'Geri al' }).count()) throw new Error('çeki tahsil edilmiş tahsilatta Geri al');
  });

  await step('dues-balances-statement', async () => {
    await page.getByRole('link', { name: 'Vade ve bakiyeler' }).click();
    await page.getByRole('combobox', { name: 'Yön' }).selectOption('payable');
    await page.getByText('MT-2026-881').waitFor();
    await shot('11-vade-listesi');
    // Vadesi gelmemiş tek borç: süzgeç her şeyi gizler, boş liste bunu söyler.
    await page.getByLabel('Yalnızca vadesi gelen ve geçenler').check();
    await page.getByText(/Vadesi gelen ya da geçen fatura yok/).waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('MT-2026-881').waitFor();
    await page.getByRole('button', { name: 'Bakiye listesi' }).click();
    await page.getByRole('link', { name: 'Medikal Tedarik A.Ş.' }).waitFor();
    await shot('12-bakiye-listesi');
    await page.goto(BASE + '/cariler/01900000-0000-7000-8000-0000000000c1');
    await page.getByRole('link', { name: 'Ekstre' }).click();
    await page.getByText('Devir (Işık Tüp Bebek Merkezi)').waitFor();
    await page.getByText('Kapanış').waitFor();
    const pdf = await page.getByRole('link', { name: 'PDF olarak aç' }).getAttribute('href');
    const type = await page.evaluate(async u => (await fetch(u)).headers.get('content-type'), pdf);
    if (!/pdf/.test(type || '')) throw new Error('ekstre PDF gelmedi: ' + type);
    await shot('13-cari-ekstresi');
  });

  await step('expenses', async () => {
    await page.getByRole('link', { name: 'Giderler' }).click();
    await page.getByRole('heading', { name: 'Giderler', level: 1 }).waitFor();
    // İlk açılıştaki ay süzgeç sayılmaz: boş liste sıradaki adımı söyler. Süzgeç değişince
    // "Süzgeci temizle" çıkar.
    await page.getByText('Bu ay henüz masraf fişi yok.').waitFor();
    await page.getByText('"Yeni masraf fişi" ile girin.', { exact: false }).waitFor();
    if (await page.getByRole('button', { name: 'Süzgeci temizle' }).count()) throw new Error('varsayılan ay süzgeç sayıldı');
    await page.getByLabel('Bitiş').fill('2020-01-31');
    await page.getByText('Bu tarih aralığına ve kategoriye uyan masraf fişi yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('Bu ay henüz masraf fişi yok.').waitFor({ state: 'detached' });
    // Yeni masraf fişi pencerede değil kendi sayfasında.
    await page.getByRole('button', { name: 'Yeni masraf fişi' }).click();
    await page.waitForURL('**/giderler/yeni');
    await page.getByRole('heading', { name: 'Yeni masraf fişi' }).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('masraf fişi pencerede açıldı');
    // Eksik alanların hatası alanların altında yazar.
    // Para birimi kullanımdaki hesapların para birimiyle başlar (iki TL hesabı, bir EUR).
    await page.getByLabel('Ödenen hesap').locator('option', { hasText: 'Merkez kasa' }).waitFor({ state: 'attached' });
    if (await page.getByLabel('Para birimi').inputValue() !== 'TRY') throw new Error('para birimi hesaplardan gelmedi');
    await page.getByRole('button', { name: 'Fişi kes' }).click();
    await page.getByText('Kategoriyi seçin.').waitFor();
    await page.getByText('Tutarı yazın (örnek: 1.234,56).').waitFor();
    await page.getByText('Ödenen kasa ya da banka hesabını seçin.').waitFor();
    await page.getByRole('alert').getByText('3 yerde düzeltme gerekiyor.').waitFor();
    const categorySelect = page.getByLabel(/^Kategori/);
    await categorySelect.locator('option', { hasText: 'Yemek' }).waitFor({ state: 'attached' });
    const category = await categorySelect.evaluate(s => [...s.options].find(o => o.textContent === 'Yemek').value);
    await categorySelect.selectOption(category);
    // KDV oranı kategoriden gelir (2025 KDV Oranları Tüzüğü: yemek %5).
    if (await page.getByLabel('KDV %').inputValue() !== '5') throw new Error('KDV oranı kategoriden gelmedi');
    await page.getByLabel('Açıklama').fill('Kasım kirası');
    await selectByText('Ödenen hesap', 'Merkez kasa');
    // Tutar faturadaki genel toplamdır: "KDV dahil" ile başlar, KDV toplamın içinden çıkar.
    await page.getByLabel('Tutar', { exact: true }).fill('1.200,00');
    await page.getByText('KDV hariç: 1.142,86 TRY · KDV: 57,14 TRY').waitFor();
    await page.getByText('Toplam: 1.200,00 TRY').waitFor();
    // "KDV hariç" seçilince KDV tutarın üstüne eklenir.
    await page.getByLabel("Tutarın KDV'si").selectOption('excluded');
    await page.getByText('Toplam: 1.260,00 TRY').waitFor();
    await page.getByLabel("Tutarın KDV'si").selectOption('included');
    await page.getByText('Toplam: 1.200,00 TRY').waitFor();
    await page.getByRole('button', { name: 'Fişi kes' }).click();
    await toast(/Masraf fişi kesildi/);
    // Kesilen fiş kendi sayfasında açılır ve fişin fotoğrafını ister; belge eki oradan eklenir.
    await page.waitForURL(/\/giderler\/[0-9a-f-]{36}\?kesildi=1$/);
    await page.getByRole('heading', { name: /^Masraf fişi/ }).waitFor();
    await page.getByText('Kasım kirası').first().waitFor();
    await page.getByText('Şimdi fişin fotoğrafını ekleyin', { exact: false }).waitFor();
    await page.getByText('Fotoğraf ya da PDF ekle', { exact: true }).waitFor();
    // Desteklenmeyen dosyanın nedeni kutunun içinde kalır (kısa bildirim gibi kaybolmaz).
    await page.locator('input[type=file]').setInputFiles({ name: 'not.txt', mimeType: 'text/plain', buffer: Buffer.from('merhaba') });
    await page.getByRole('alert').filter({ hasText: '“not.txt” eklenemez' }).waitFor();
    await page.locator('input[type=file]').setInputFiles({ name: 'kira-faturasi.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4\n%%EOF\n') });
    await page.getByRole('link', { name: 'kira-faturasi.pdf' }).waitFor();
    if (await page.getByRole('alert').filter({ hasText: 'not.txt' }).count()) throw new Error('eski ek hatası kalmış');
    await shot('14-gider-ek');
    // Düzeltme: "Düzelt" formu fişin değerleriyle açar. Değişiklik yoksa fiş kesilmez. Tarih ve
    // belge no düzeltilince eski fiş iptal olur, yerine yenisi kesilir; belge eki yeni fişe geçer.
    const oldSlip = page.url().match(/giderler\/([0-9a-f-]{36})/)[1];
    await (await action(page, 'Düzelt')).click();
    await page.waitForURL(`**/giderler/yeni?duzelt=${oldSlip}`);
    await page.getByRole('heading', { name: 'Masraf fişini düzelt' }).waitFor();
    const filled = { 'Açıklama': 'Kasım kirası', 'KDV %': '5' };
    for (const [label, value] of Object.entries(filled)) {
      if (await page.getByLabel(label).inputValue() !== value) throw new Error(`düzeltme formu: ${label} = ${await page.getByLabel(label).inputValue()}`);
    }
    if (await page.getByLabel('Tutar', { exact: true }).inputValue() !== '1.200,00') throw new Error('düzeltme formu: tutar');
    await page.getByText('KDV hariç: 1.142,86 TRY · KDV: 57,14 TRY').waitFor();
    await page.waitForFunction(() => [...document.querySelectorAll('select')].some(s => s.selectedOptions[0]?.textContent.includes('Merkez kasa')));
    await page.getByRole('button', { name: 'Düzeltilmiş fişi kes' }).click();
    await page.getByRole('alert').getByText(/Hiçbir alanı değiştirmediniz\./).waitFor();
    const monthStart = new Date().toLocaleDateString('sv-SE').slice(0, 8) + '01';
    await page.getByLabel('Tarih').fill(monthStart);
    await page.getByLabel('Belge no').fill('KR-11');
    await shot('14b-gider-duzelt');
    await page.getByRole('button', { name: 'Düzeltilmiş fişi kes' }).click();
    await toast(/Masraf fişi düzeltildi/);
    await page.waitForURL(url => /\/giderler\/[0-9a-f-]{36}$/.test(url.pathname) && !url.pathname.includes(oldSlip));
    await page.getByText('Belge no: KR-11').waitFor();
    await page.getByText(`Tarih: ${monthStart.split('-').reverse().join('.')}`).waitFor();
    await page.getByText('Toplam: 1.200,00 TRY').waitFor();
    await page.getByRole('link', { name: 'kira-faturasi.pdf' }).waitFor();
    // Eski fiş iptal olarak kalır; nedeni düzeltmedir, belge eki artık yeni fiştedir.
    await page.goto(BASE + '/giderler/' + oldSlip);
    await page.getByText(/İptal nedeni: Düzeltildi: yerine \d{2}\.\d{2}\.\d{4} tarihli yeni fiş kesildi/).waitFor();
    if (await hasAction(page, 'Düzelt')) throw new Error('iptal edilmiş fişte Düzelt var');
    if (await page.getByRole('link', { name: 'kira-faturasi.pdf' }).count()) throw new Error('belge eki eski fişte kaldı');
    await page.getByRole('link', { name: '← Giderler' }).click();
    await page.waitForURL(/\/giderler$/);
    const slips = page.getByRole('list', { name: 'Masraf fişleri' });
    const kira = slips.getByRole('listitem').filter({ hasText: 'Kasım kirası' });
    await kira.filter({ hasText: 'kesinleşti' }).getByRole('link', { name: 'Kasım kirası' }).waitFor();
    await kira.filter({ hasText: 'iptal' }).getByRole('link', { name: 'Kasım kirası' }).waitFor();
    // Belge eki olan fişin kartında ataş var.
    await kira.filter({ hasText: 'kesinleşti' }).getByText('belge eki var').waitFor({ state: 'attached' });
    await page.getByRole('button', { name: 'Yeni masraf fişi' }).click();
    await page.waitForURL('**/giderler/yeni');
    await page.getByLabel(/^Kategori/).locator('option').nth(3).waitFor({ state: 'attached' });
    await page.getByLabel(/^Kategori/).selectOption(category);
    await page.getByLabel('Açıklama').fill('Kargo (veresiye)');
    await selectByText('Ödeme', 'Veresiye');
    await pick('Tedarikçi', 'medikal', /Medikal Tedarik/);
    await page.getByLabel("Tutarın KDV'si").selectOption('excluded');
    await page.getByLabel('Tutar', { exact: true }).fill('500,00');
    await page.getByText('KDV indirilmez (gidere eklenir)').click();
    await page.getByRole('button', { name: 'Fişi kes' }).click();
    await page.waitForURL(/\/giderler\/[0-9a-f-]{36}\?kesildi=1$/);
    await page.getByText(/veresiye · Medikal/).waitFor();
    // İptal: neden, başlığın altında açılan bölümde sorulur (pencere değil). Fişin işlemleri
    // ("Düzelt", "Aynısından yeni", "İptal et") sağ üstteki "İşlemler" menüsündedir; iptal sondadır.
    if ((await actionNames(page)).join() !== 'Düzelt,Aynısından yeni,İptal et') throw new Error('fişin işlemleri: ' + await actionNames(page));
    await (await action(page, 'İptal et')).click();
    const cancel = page.getByRole('region', { name: 'Masraf fişi iptal edilsin mi?' });
    await cancel.getByText(/İptal geri alınamaz/).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('iptal pencerede açıldı');
    await cancel.getByLabel('Neden').fill('Kargo faturası yanlış kesilmiş');
    await cancel.getByRole('button', { name: 'Fişi iptal et' }).click();
    await toast(/Masraf fişi iptal edildi/);
    await page.getByText('İptal nedeni: Kargo faturası yanlış kesilmiş').waitFor();
    if (await hasAction(page, 'İptal et')) throw new Error('iptal edilmiş fişte İptal et var');
    await page.getByRole('link', { name: '← Giderler' }).click();
    // Liste kart: fişin kartı kendi sayfasına bağlanır; iptal toplamda sayılmaz.
    const kargo = slips.getByRole('listitem').filter({ hasText: 'Kargo (veresiye)' });
    await kargo.getByText('iptal', { exact: true }).waitFor();
    if (!/^\/giderler\/[0-9a-f-]{36}$/.test(await kargo.getByRole('link', { name: 'Kargo (veresiye)' }).getAttribute('href'))) throw new Error('fiş kartı kendi sayfasına bağlanmıyor');
    await page.getByText('Toplam (iptaller hariç): 1.200,00 TRY').waitFor();
    await shot('15-gider-listesi');
    // Sekme adreste durur ve adresi izler: geri tuşu önceki sekmeye döner.
    await page.getByRole('button', { name: 'Tekrarlayan' }).click();
    await page.waitForURL('**/giderler?sekme=tekrarlayan');
    await page.getByText('Henüz tekrarlayan gider şablonu yok.').waitFor();
    await page.goBack();
    await page.waitForURL(/\/giderler$/);
    await slips.getByRole('link', { name: 'Kasım kirası' }).first().waitFor();
    // Kategori formu satırın altında açılır; kullanım işareti "Aktif".
    await page.getByRole('button', { name: 'Gider kategorileri' }).click();
    await page.waitForURL('**/giderler?sekme=kategoriler');
    const firstCategory = page.getByRole('list', { name: 'Gider kategorileri' }).getByRole('listitem').first();
    await firstCategory.getByRole('button', { name: 'Düzenle' }).click();
    const categoryForm = firstCategory.getByRole('region', { name: 'Kategoriyi düzenle' });
    await categoryForm.getByLabel('Aktif').waitFor();
    // İlk kategori akaryakıttır; oranı %10 (Tüzük Cetvel III: benzin, motorin).
    await firstCategory.getByText('KDV %10').waitFor();
    if (await categoryForm.getByLabel('KDV %').inputValue() !== '10') throw new Error('kategorinin KDV oranı formda yok');
    await shot('15b-gider-kategori');
    await categoryForm.getByRole('button', { name: 'Vazgeç' }).click();
    await categoryForm.waitFor({ state: 'detached' });
  });

  await step('payroll', async () => {
    await page.getByRole('link', { name: 'Personel' }).click();
    await page.getByText('Henüz personel kartı yok.').waitFor();
    // Sağ üstte birden çok işlem var: hepsi "İşlemler" menüsündedir; her prim kategorisinin kendi
    // işlemi vardır. Menü Esc ile kapanır.
    const listActions = (await actionNames(page)).join(' | ');
    if (listActions !== 'Ayın maaşlarını yaz | Maaş öde | İhtiyat sandığı primi gir | Sosyal sigorta primi gir | Yeni personel') throw new Error('personel işlemleri: ' + listActions);
    await page.getByRole('button', { name: 'İşlemler', exact: true }).click();
    await page.locator('#islemler-menusu').waitFor();
    await page.keyboard.press('Escape');
    await page.locator('#islemler-menusu').waitFor({ state: 'detached' });
    // Personel kartı kendi sayfasında açılır.
    await (await action(page, 'Yeni personel')).click();
    await page.waitForURL('**/personel/yeni');
    await page.getByLabel('Ad soyad').fill('Mehmet Demir');
    await page.getByLabel('Net maaş (TL)').fill('30.000,00');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Personel eklendi: Mehmet Demir/);
    await page.waitForURL(/\/personel\/[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: 'Mehmet Demir' }).waitFor();
    await page.getByRole('region', { name: 'Ekstre' }).getByText('Henüz hareket yok.').waitFor();
    await page.getByRole('link', { name: '← Personel' }).click();
    await page.waitForURL(/\/personel$/);
    // Ayın maaşları başlığın altında açılan bölümde yazılır; işlem seçilince menü kapanır.
    await (await action(page, 'Ayın maaşlarını yaz')).click();
    await page.locator('#islemler-menusu').waitFor({ state: 'detached' });
    const accrual = page.getByRole('region', { name: 'Ayın maaşlarını yaz' });
    // Bütün sorunlar bir seferde, her biri kendi satırının altında.
    await accrual.getByLabel('Mehmet Demir net maaş').fill('30.000.5');
    await accrual.getByLabel('Mehmet Demir ek').fill('iki bin');
    await accrual.getByRole('button', { name: 'Maaşları yaz' }).click();
    await accrual.getByText(/Net maaş: Nokta binlik ayırıcıdır.*Ek: Sayı okunamadı/).waitFor();
    await accrual.getByRole('alert').getByText('1 kişide düzeltme gerekiyor.', { exact: false }).waitFor();
    await accrual.getByLabel('Mehmet Demir net maaş').fill('30.000,00');
    await accrual.getByLabel('Mehmet Demir ek').fill('2.500,00');
    await accrual.getByRole('button', { name: 'Maaşları yaz' }).click();
    await toast(/maaşı 1 kişi için yazıldı/);
    const card = page.getByRole('list', { name: 'Personel' }).getByRole('listitem').filter({ hasText: 'Mehmet Demir' });
    await card.getByText('32.500,00 TRY').waitFor();
    // "Öde" ödeme bölümünü personelin kartının altında açar.
    await card.getByRole('button', { name: 'Öde', exact: true }).click();
    const pay = card.getByRole('region', { name: 'Mehmet Demir: maaş öde' });
    await selectByText('Ödenen hesap', 'Garanti TL');
    await pay.getByLabel('Tutar (TL)').fill('15.000,00');
    await pay.getByRole('button', { name: 'Öde', exact: true }).click();
    await toast(/Maaş ödendi/);
    await card.getByText('17.500,00 TRY').waitFor();
    await shot('16-personel');
    // Ekstre personelin sayfasında.
    await card.getByRole('link', { name: 'Ekstre' }).click();
    await page.waitForURL(/\/personel\/[0-9a-f-]{36}$/);
    const statement = page.getByRole('region', { name: 'Ekstre' });
    await statement.getByText('Ödenecek').waitFor();
    await statement.getByText('17.500,00 TRY').waitFor();
    // Tahakkuk ayın son günü tarihli: ay bitmeden yapılan ödemeden sonra bakiye eksi değil,
    // "fazla ödenen" olarak görünür.
    const now = new Date();
    if (now.getDate() < new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate()) {
      await statement.getByText('fazla ödenen', { exact: true }).waitFor();
      if (await statement.getByText(/-15\.000,00/).count()) throw new Error('ekstrede eksi bakiye');
    }
    await shot('16b-personel-sayfasi');
    // Personelin sayfasındaki işlemler: ayın maaşı, maaş ödeme ve primler. "Maaş öde" ödeme
    // bölümünü sayfada açar.
    const personUrl = page.url();
    const personActions = (await actionNames(page)).join(' | ');
    if (personActions !== 'Ayın maaşını yaz | Maaş öde | İhtiyat sandığı primi gir | Sosyal sigorta primi gir') throw new Error('kişinin işlemleri: ' + personActions);
    await (await action(page, 'Maaş öde')).click();
    const payHere = page.getByRole('region', { name: 'Mehmet Demir: maaş öde' });
    await payHere.getByText('Ödenecek bakiye: 17.500,00 TRY').waitFor();
    await payHere.getByRole('button', { name: 'Vazgeç' }).click();
    await payHere.waitFor({ state: 'detached' });
    await page.getByRole('region', { name: 'Primler' }).getByText('Bu personel için prim girilmedi.').waitFor();
    // Prim: işlem masraf fişini prim kategorisi ve bu personel seçili açar; KDV %0, para birimi TL.
    await (await action(page, 'İhtiyat sandığı primi gir')).click();
    await page.waitForURL(/\/giderler\/yeni\?prim=[0-9a-f-]{36}&personel=[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: 'Yeni prim fişi' }).waitFor();
    const chosen = label => page.getByLabel(label).first().evaluate(s => s.selectedOptions[0]?.textContent.trim());
    await page.waitForFunction(() => [...document.querySelectorAll('label')].find(l => l.textContent.startsWith('Personel'))?.querySelector('select')?.selectedOptions[0]?.textContent.includes('Mehmet Demir'));
    if (await chosen(/^Kategori/) !== 'İhtiyat sandığı primleri') throw new Error('prim kategorisi: ' + await chosen(/^Kategori/));
    if (await chosen('Personel') !== 'Mehmet Demir') throw new Error('prim personeli: ' + await chosen('Personel'));
    if (await page.getByLabel('KDV %').inputValue() !== '0') throw new Error('prim KDV oranı: ' + await page.getByLabel('KDV %').inputValue());
    if (await page.getByLabel('Para birimi').inputValue() !== 'TRY') throw new Error('prim para birimi');
    // Kategori listesi yalnız prim kategorilerini gösterir.
    const premiumCategories = await page.getByLabel(/^Kategori/).first().evaluate(s => [...s.options].map(o => o.textContent.trim()).filter(t => t && !/seçin/i.test(t)).sort().join(' | '));
    if (premiumCategories !== 'Sosyal sigorta primleri | İhtiyat sandığı primleri') throw new Error('prim kategorileri: ' + premiumCategories);
    await page.getByLabel('Açıklama').fill('Kasım primi');
    await selectByText('Ödenen hesap', 'Garanti TL');
    await page.getByLabel('Tutar', { exact: true }).fill('1.500,00');
    await page.getByText('Toplam: 1.500,00 TRY').waitFor();
    await page.getByRole('button', { name: 'Fişi kes' }).click();
    await toast(/Masraf fişi kesildi/);
    await page.waitForURL(/\/giderler\/[0-9a-f-]{36}\?kesildi=1$/);
    // Fiş personeli gösterir; bağlantı personelin sayfasını açar.
    await page.getByRole('link', { name: 'Mehmet Demir' }).click();
    await page.waitForURL(personUrl);
    const ownPremiums = page.getByRole('region', { name: 'Primler' });
    await ownPremiums.getByRole('listitem').filter({ hasText: 'Kasım primi' }).getByText('1.500,00 TRY').waitFor();
    if (await ownPremiums.getByRole('listitem').count() !== 1) throw new Error('kişinin prim sayısı');
    // Personel listesinin altındaki "Girilen primler" primi personelin adıyla gösterir; "Tümü
    // Giderler'de" bağlantısı giderleri prim süzgeciyle açar.
    await page.getByRole('link', { name: '← Personel' }).click();
    await page.waitForURL(/\/personel$/);
    const entered = page.getByRole('region', { name: 'Girilen primler' });
    await entered.getByRole('listitem').filter({ hasText: 'Kasım primi' }).getByText('Mehmet Demir', { exact: false }).waitFor();
    await shot('16d-personel-primler');
    await entered.getByRole('link', { name: "Tümü Giderler'de" }).click();
    await page.waitForURL(/\/giderler\?prim=1$/);
    await page.getByRole('list', { name: 'Masraf fişleri' }).getByRole('listitem').filter({ hasText: 'Kasım primi' }).waitFor();
    await page.goto(personUrl);
    await page.getByRole('heading', { name: 'Mehmet Demir' }).waitFor();
    // Ayrılan personel: kartta "Aktif" işareti kaldırılır; kalan alacağı yine ödenebilir.
    await page.getByLabel('Aktif').uncheck();
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Personel kaydedildi: Mehmet Demir/);
    await page.getByRole('link', { name: '← Personel' }).click();
    await page.waitForURL(/\/personel$/);
    await card.getByText('ayrıldı').waitFor();
    await (await action(page, 'Maaş öde')).click();
    const payAny = page.getByRole('region', { name: 'Maaş öde', exact: true });
    const person = payAny.getByLabel('Personel');
    await person.locator('option', { hasText: 'Mehmet Demir (ayrıldı)' }).waitFor({ state: 'attached' });
    await person.selectOption({ label: 'Mehmet Demir (ayrıldı) · 17.500,00 TRY' });
    await payAny.getByText('Ödenecek bakiye: 17.500,00 TRY').waitFor();
    if (await payAny.getByLabel('Tutar (TL)').inputValue() !== '17.500,00') throw new Error('ayrılan personelin alacağı tutara gelmedi');
    await payAny.getByRole('button', { name: 'Vazgeç' }).click();
    await payAny.waitFor({ state: 'detached' });
    await card.getByRole('button', { name: 'Öde', exact: true }).click();
    const payDeparted = card.getByRole('region', { name: 'Mehmet Demir: maaş öde' });
    await payDeparted.getByText('Ödenecek bakiye: 17.500,00 TRY').waitFor();
    await selectByText('Ödenen hesap', 'Garanti TL');
    await payDeparted.getByRole('button', { name: 'Öde', exact: true }).click();
    await toast(/Maaş ödendi/);
    await card.getByText('Ödenecek: 0,00 TRY').waitFor();
    // Alacağı kalmayana ödeme yapılamaz: "Öde" çıkmaz.
    if (await card.getByRole('button', { name: 'Öde', exact: true }).count()) throw new Error('alacağı olmayan personelde Öde var');
    // İptal: neden, iptal edilen satırın altında sorulur.
    const payments = page.getByRole('region', { name: 'Maaş ödemeleri' });
    const lastPayment = payments.getByRole('listitem').first();
    await lastPayment.getByRole('button', { name: 'İptal et', exact: true }).click();
    const cancelPayment = lastPayment.getByRole('region', { name: /maaş ödemesi iptal edilsin mi/ });
    await cancelPayment.getByLabel('Neden').fill('Yanlış hesaptan ödendi');
    await cancelPayment.getByRole('button', { name: 'Ödemeyi iptal et' }).click();
    await toast(/Maaş ödemesi iptal edildi/);
    await payments.getByText('İptal nedeni: Yanlış hesaptan ödendi').waitFor();
    await card.getByText('Ödenecek: 17.500,00 TRY').waitFor();
    await shot('16c-personel-iptal');
  });

  await step('employee-role', async () => {
    const ctx2 = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const p2 = await ctx2.newPage();
    watch(p2);
    await login(p2, 'ayse', 'calisan-parola-1');
    await p2.getByRole('link', { name: 'Tahsilatlar' }).waitFor();
    if (await p2.getByRole('link', { name: 'Personel' }).count()) throw new Error('çalışan Personel menüsünü görüyor');
    await p2.goto(firstPayment);
    await p2.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    if (await p2.getByRole('button', { name: 'İptal et' }).count()) throw new Error('çalışanda İptal et var');
    if (await p2.getByRole('button', { name: 'Geri al' }).count()) throw new Error('çalışanda Geri al var');
    await p2.screenshot({ path: `${out}/money-17-calisan.png`, fullPage: true });
    // Kasa ve banka: çalışan kart açabilir ama işlem iptal edemez ("Fatura iptali" izni yok).
    await p2.goto(BASE + '/kasa-banka');
    await account('Garanti EUR', p2).waitFor();
    await p2.getByRole('list', { name: 'Son işlemler' }).getByRole('listitem').first().waitFor();
    await p2.getByRole('button', { name: 'Yeni hesap' }).waitFor();
    if (await p2.getByRole('button', { name: 'İptal et' }).count()) throw new Error('çalışanda işlem iptali var');
    await ctx2.close();
    // Kart izni olmayan rol: yeni hesap ve düzenleme gösterilmez; form adresi nedenini söyler.
    const ctx4 = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const p4 = await ctx4.newPage();
    watch(p4);
    await login(p4, 'can', 'stajyer-parola-1');
    await p4.goto(BASE + '/kasa-banka');
    await account('Garanti EUR', p4).waitFor();
    if (await p4.getByRole('button', { name: 'Yeni hesap' }).count()) throw new Error('izinsiz kullanıcıda Yeni hesap var');
    if (await p4.getByRole('link', { name: 'Düzenle' }).count()) throw new Error('izinsiz kullanıcıda Düzenle var');
    await p4.goto(BASE + '/kasa-banka/yeni');
    await p4.getByText(/rolünüzde "Kart ekleme ve değiştirme" izni gerekir/).waitFor();
    if (await p4.getByLabel('Hesap adı').count()) throw new Error('izinsiz kullanıcıya hesap formu açıldı');
    await p4.screenshot({ path: `${out}/money-17b-izinsiz-hesap-formu.png`, fullPage: true });
    await ctx4.close();
  });

  await step('phone', async () => {
    const ctx3 = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
    const p3 = await ctx3.newPage();
    watch(p3);
    await login(p3, 'ali', 'deneme-parola-1');
    await p3.goto(BASE + '/tahsilat/yeni');
    await pick('Müşteri', 'ışık', /Işık Tüp Bebek/, p3);
    await p3.getByLabel('Tutar', { exact: true }).fill('200,00');
    await p3.screenshot({ path: `${out}/money-18-telefon-tahsilat.png`, fullPage: true });
    await fits(p3, 'tahsilat formu');
    // Kart listeleri ve açılan bölümler telefonda da sayfayı taşırmaz.
    await p3.goto(BASE + '/tahsilat');
    await p3.getByRole('list', { name: 'Tahsilatlar' }).getByRole('listitem').first().waitFor();
    await p3.screenshot({ path: `${out}/money-19-telefon-tahsilatlar.png`, fullPage: true });
    await fits(p3, 'tahsilat listesi');
    await p3.goto(firstPayment);
    await p3.getByRole('heading', { name: /^Tahsilat T/ }).waitFor();
    await p3.getByRole('button', { name: 'İptal et' }).tap();
    await p3.getByRole('region', { name: /iptal edilsin mi/ }).waitFor();
    await p3.screenshot({ path: `${out}/money-20-telefon-tahsilat-iptal.png`, fullPage: true });
    await fits(p3, 'tahsilat görünümü');
    await p3.goto(BASE + '/cekler');
    await p3.getByRole('combobox', { name: 'Durum' }).selectOption('all');
    await p3.getByRole('list', { name: 'Çekler' }).getByRole('listitem').first().waitFor();
    await p3.screenshot({ path: `${out}/money-21-telefon-cekler.png`, fullPage: true });
    await fits(p3, 'çekler');
    await p3.goto(BASE + '/kasa-banka');
    await account('Garanti EUR', p3).waitFor();
    await p3.getByRole('button', { name: 'Virman / bozdurma' }).tap();
    await p3.getByRole('region', { name: 'Virman / döviz bozdurma' }).waitFor();
    await p3.screenshot({ path: `${out}/money-22-telefon-kasa-banka.png`, fullPage: true });
    await fits(p3, 'kasa ve banka');
    await account('Garanti EUR', p3).getByRole('link', { name: 'Garanti EUR' }).tap();
    await p3.getByRole('heading', { name: /Garanti EUR · hareketler/ }).waitFor();
    await p3.screenshot({ path: `${out}/money-23-telefon-hesap-hareketleri.png`, fullPage: true });
    await fits(p3, 'hesap hareketleri');
    await ctx3.close();
  });

  if (problems.length) console.log('Konsol hataları:', [...new Set(problems)].slice(0, 10));
  console.log(failed ? `${failed} adım başarısız` : 'hepsi geçti');
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
