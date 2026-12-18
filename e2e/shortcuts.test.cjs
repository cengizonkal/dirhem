// Kolaylıklar: tarih seçilince dönem kilidi ve kur uyarısı, hesap seçilince bakiye ve "Para
// girişi" bağlantısı, kartlarda "Para girişi" yolları, "Aynısından yeni" (fatura, alış, masraf
// fişi), Ctrl+S ile kaydetme, arama kutusunda "Son açılanlar".
// Veri: e2e/seed.sql + API ile bir kasa, bir tedarikçi, birer kesinleşmiş fatura, alış ve fiş.
const { chromium, exe, BASE, out } = require('./lib.cjs');

const C1 = '01900000-0000-7000-8000-0000000000c1';
const A1 = '01900000-0000-7000-8000-0000000000a1';
const A3 = '01900000-0000-7000-8000-0000000000a3';

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const problems = [];
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-kolay-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/kolay-${name}.png`, fullPage: true });
  const main = () => page.getByRole('main');
  const region = name => page.getByRole('region', { name });
  const call = (method, url, body) => page.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
    return t ? JSON.parse(t) : null;
  }, [method, url, body]);
  const uuid = () => page.evaluate(() => crypto.randomUUID());
  const iso = offset => { const d = new Date(); d.setDate(d.getDate() + offset); return d.toLocaleDateString('sv-SE'); };
  const until = async (what, check) => {
    for (let i = 0; i < 50; i++) { if (await check()) return; await page.waitForTimeout(100); }
    throw new Error('olmadı: ' + what);
  };
  // "İşlemler" menüsündeki (ya da tek başına duran) işlem.
  const action = async name => {
    const menu = main().getByRole('button', { name: 'İşlemler' });
    const item = main().getByRole('link', { name }).or(main().getByRole('button', { name })).first();
    await menu.or(item).first().waitFor();
    if (await menu.count()) await menu.click();
    return item;
  };
  const warnings = () => main().locator('[data-tarih-uyarisi]');

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  // Ortak veri.
  const till = await uuid();
  const supplier = await uuid();
  const sale = await uuid();
  const purchase = await uuid();
  const expense = await uuid();
  let saleNo;
  await step('seed', async () => {
    const settings = await call('GET', '/api/v1/settings');
    if (!settings.legal_name) await call('PUT', '/api/v1/settings', { ...settings, legal_name: 'Deneme Ltd.' });
    await call('PUT', '/api/v1/money-accounts/' + till, { kind: 'cash', name: 'Kasa TL', currency: 'TRY', iban: null, is_active: true });
    await call('PUT', '/api/v1/money-accounts/' + await uuid(), { kind: 'cash', name: 'Kasa USD', currency: 'USD', iban: null, is_active: true });
    await call('PUT', '/api/v1/owner-movements/' + await uuid(), { moved_on: iso(-10), money_account_id: till, direction: 'deposit', amount: '5000', notes: null });
    await call('PUT', '/api/v1/parties/' + supplier, { ...(await call('GET', '/api/v1/parties/' + C1)), id: undefined, name: 'Medikal Tedarik A.Ş.', is_customer: false, is_supplier: true, default_currency: 'TRY' });
    await call('PUT', '/api/v1/sales-invoices/' + sale, {
      customer_id: C1, invoice_date: iso(-3), currency: 'EUR', notes: 'Aylık sipariş',
      lines: [{ id: await uuid(), product_id: A3, description: 'KÜLTÜR BESİYERİ', quantity: 4, unit_price: '95', discount_percent: '0', vat_percent: '16' }],
    });
    const preview = await call('GET', `/api/v1/sales-invoices/${sale}/preview`);
    saleNo = (await call('POST', `/api/v1/sales-invoices/${sale}/post`, { form_no: preview.suggested_form_no })).invoice_no;
    await call('PUT', '/api/v1/purchase-invoices/' + purchase, {
      supplier_id: supplier, supplier_invoice_no: 'MT-2026-881', invoice_date: iso(-5), currency: 'TRY',
      lines: [{ id: await uuid(), product_id: A1, quantity: 10, unit_price: '1000', vat_percent: '20', expiry_date: '2028-12-31', lot_no: 'L-77' }],
    });
    await call('POST', `/api/v1/purchase-invoices/${purchase}/post`);
    const categories = await call('GET', '/api/v1/expense-categories');
    await call('PUT', '/api/v1/expenses/' + expense, {
      expense_date: iso(-4), category_id: categories[0].id, description: 'İnternet faturası', document_no: 'TT-1001',
      payee_id: null, money_account_id: till, currency: 'TRY', net_amount: '1000', vat_percent: '20',
      vat_amount: null, vat_deductible: true, notes: null,
    });
  });

  await step('date-warns-before-the-save', async () => {
    await page.goto(BASE + '/satis/yeni');
    const date = main().getByLabel('Fatura tarihi');
    await date.waitFor();
    // Bugünün kuru var, dönem açık: uyarı yok.
    await page.waitForTimeout(600);
    if (await warnings().count()) throw new Error('sorun yokken uyarı: ' + await warnings().innerText());
    // Kuru olmayan gün: kayıtta çıkacak hata şimdi görünür, düğmesiyle.
    await date.fill('2020-01-08');
    const alert = warnings().getByRole('alert').filter({ hasText: 'EUR kuru yok' });
    await alert.waitFor();
    const href = await alert.getByRole('link', { name: /Kuru gir/ }).getAttribute('href');
    if (!href.startsWith('/kurlar?tarih=2020-01-0')) throw new Error('bağlantı: ' + href);
    await shot('tarih-kur');
    // Kilitli dönem.
    await call('PUT', '/api/v1/settings/period-lock', { lock_date: iso(-30) });
    await date.fill(iso(-40));
    const locked = warnings().getByRole('alert').filter({ hasText: 'Dönem kilitli' });
    await locked.waitFor();
    await locked.getByRole('link', { name: /Dönem kilidini aç/ }).waitFor();
    await shot('tarih-kilit');
    // Tarih düzelince uyarı kalkar.
    await date.fill(iso(0));
    await until('uyarı kalktı', async () => (await warnings().count()) === 0);
    // Masraf fişinde de aynı uyarı.
    await page.goto(BASE + '/giderler/yeni');
    await main().getByLabel('Tarih', { exact: true }).fill(iso(-40));
    await warnings().getByRole('alert').filter({ hasText: 'Dönem kilitli' }).waitFor();
    await call('PUT', '/api/v1/settings/period-lock', { lock_date: null });
  });

  await step('account-shows-its-balance', async () => {
    await page.goto(BASE + '/kasa-banka');
    await main().getByRole('button', { name: 'Kasaya koy / kasadan al' }).first().click();
    const form = region('Kasaya koy / kasadan al');
    await form.getByLabel('Hesap').selectOption(till);
    const note = form.locator('[data-bakiye]');
    await note.waitFor();
    // 5.000 TL kondu, 1.200 TL masraf ödendi.
    if ((await note.innerText()).trim() !== 'Bakiye: 3.800,00 TRY') throw new Error('bakiye: ' + await note.innerText());
    await form.getByLabel('Hesap').selectOption({ label: 'Kasa USD (USD)' }).catch(async () => {
      // Etiketin biçimi değişirse adıyla bulunur.
      const value = await form.getByLabel('Hesap').locator('option', { hasText: 'Kasa USD' }).getAttribute('value');
      await form.getByLabel('Hesap').selectOption(value);
    });
    await until('boş kasa uyarısı', async () => (await note.innerText()).includes('Kasa eksiye düşemez'));
    await shot('bakiye');
  });

  await step('money-in-link-and-ways', async () => {
    // Ödeme formu: "Çıkan hesap"ın bakiyesinin yanında "Para girişi" bağlantısı.
    await page.goto(BASE + '/odemeler/yeni');
    await main().getByLabel('Yöntem').selectOption('cash');
    await main().getByLabel('Para birimi').selectOption('TRY');
    await main().getByLabel('Çıkan hesap').selectOption(till);
    const note = main().locator('[data-bakiye]');
    await until('bakiye', async () => (await note.count()) && (await note.innerText()).trim() === 'Bakiye: 3.800,00 TRY');
    const link = main().locator('[data-para-girisi]');
    if (await link.getAttribute('href') !== `/kasa-banka?giris=${till}`) throw new Error('bağlantı: ' + await link.getAttribute('href'));
    // Formda kaydedilmemiş seçim var: bağlantı yeni sekmede açılır, form bu sekmede bekler.
    await until('yeni sekme', async () => (await link.getAttribute('target')) === '_blank' && (await link.innerText()).includes('(yeni sekmede)'));
    await shot('para-girisi-baglantisi');
    const [tab] = await Promise.all([context.waitForEvent('page'), link.click()]);
    await tab.waitForURL(u => u.pathname === '/kasa-banka' && u.searchParams.get('giris') === till);
    // "Kasa ve banka" o hesabın yolları açık gelir; öteki kartların yolları kapalıdır.
    const ways = tab.locator('[data-para-girisi-yollari]');
    await ways.waitFor();
    if (await ways.count() !== 1) throw new Error('açık yol listesi: ' + await ways.count());
    const names = await ways.getByRole('listitem').evaluateAll(items => items.map(li => li.querySelector('a, button').textContent.trim()));
    const expected = ['Açılış bakiyesi gir', 'Tahsilat gir', 'Virman / bozdurma', 'Kasaya koy'];
    if (JSON.stringify(names) !== JSON.stringify(expected)) throw new Error('yollar: ' + names.join(' | '));
    await tab.screenshot({ path: `${out}/kolay-para-girisi-yollari.png`, fullPage: true });
    // "Kasaya koy": form "Kasaya koydu" ve o kasa seçili açılır.
    await ways.getByRole('button', { name: 'Kasaya koy' }).click();
    const owner = tab.getByRole('region', { name: 'Kasaya koy / kasadan al' });
    if (await owner.getByLabel('İşlem').inputValue() !== 'deposit') throw new Error('"Kasaya koydu" seçili değil');
    if (await owner.getByLabel('Hesap').inputValue() !== till) throw new Error('kasa seçili değil');
    await owner.getByLabel('Tutar').fill('250');
    await owner.getByRole('button', { name: 'Hareketi kaydet' }).click();
    await owner.waitFor({ state: 'detached' });
    // "Tahsilat gir": yeni tahsilat o hesapla başlar (yöntem ve para birimi hesaba göre).
    await ways.getByRole('link', { name: 'Tahsilat gir' }).click();
    await tab.waitForURL(u => u.pathname === '/tahsilat/yeni' && u.searchParams.get('hesap') === till);
    const account = tab.locator('label', { has: tab.getByText('Giren hesap', { exact: true }) }).locator('select');
    await account.waitFor();
    for (let i = 0; i < 50 && (await account.inputValue()) !== till; i++) await tab.waitForTimeout(100);
    if (await account.inputValue() !== till) throw new Error('tahsilatta hesap seçili değil');
    if (await tab.getByLabel('Yöntem').inputValue() !== 'cash') throw new Error('yöntem nakit değil');
    if (await tab.getByLabel('Para birimi').inputValue() !== 'TRY') throw new Error('para birimi TRY değil');
    // Tahsilatta "Para girişi" bağlantısı yoktur: tahsilatın kendisi para girişidir.
    if (await tab.locator('[data-para-girisi]').count()) throw new Error('tahsilatta "Para girişi" bağlantısı var');
    await tab.close();
    // Ödeme sekmesine dönünce bakiye yeniden okunur: 3.800 + 250.
    await page.bringToFront();
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await until('bakiye yenilendi', async () => (await note.innerText()).trim() === 'Bakiye: 4.050,00 TRY');
    // Karttaki "Para girişi" düğmesi yolları açar ve kapatır; aynı anda yalnız bir kart açıktır.
    await call('PUT', '/api/v1/money-accounts/' + await uuid(), { kind: 'bank', name: 'Deneme Bankası TL', currency: 'TRY', iban: null, is_active: true });
    await page.goto(BASE + '/kasa-banka');
    const card = name => main().getByRole('listitem').filter({ has: page.getByRole('link', { name, exact: true }) });
    const toggle = name => card(name).getByRole('button', { name: 'Para girişi' });
    await toggle('Kasa TL').click();
    await card('Kasa TL').getByText('Müşterinin nakit ödemesi').waitFor();
    if (await toggle('Kasa TL').getAttribute('aria-expanded') !== 'true') throw new Error('aria-expanded');
    await toggle('Deneme Bankası TL').click();
    await card('Deneme Bankası TL').getByText('Müşterinin havalesi').waitFor();
    if (await main().locator('[data-para-girisi-yollari]').count() !== 1) throw new Error('iki kart birden açık');
    await shot('para-girisi-kart');
    await toggle('Deneme Bankası TL').click();
    await until('yollar kapandı', async () => (await main().locator('[data-para-girisi-yollari]').count()) === 0);
  });

  let copyUrl;
  await step('same-again-sales-invoice-and-ctrl-s', async () => {
    await page.goto(`${BASE}/satis/${sale}`);
    await page.getByRole('heading', { name: saleNo, level: 1 }).waitFor();
    // Sayfa "Son açılanlar"a kısa bir süre açık kalınca yazılır.
    await page.waitForTimeout(500);
    await (await action('Aynısından yeni')).click();
    await page.waitForURL(u => u.pathname === '/satis/yeni' && u.searchParams.get('kopya') === sale);
    const note = main().locator('[data-kopya]');
    await note.getByText('faturasının kopyası').waitFor();
    await note.getByRole('link', { name: saleNo }).waitFor();
    // Müşteri, kalem, fiyat ve not aynı; tarih bugün.
    await until('müşteri geldi', async () => (await main().locator('input').evaluateAll(list => list.some(i => i.value === 'Işık Tüp Bebek Merkezi' || i.placeholder === 'Işık Tüp Bebek Merkezi'))));
    if (await main().getByLabel('Fatura tarihi').inputValue() !== iso(0)) throw new Error('tarih bugün değil');
    if (await main().getByLabel('Not', { exact: true }).inputValue() !== 'Aylık sipariş') throw new Error('not gelmedi');
    await until('kalem geldi', async () => (await main().locator('input').evaluateAll(list => list.some(i => i.value === '95,00'))));
    await shot('kopya-fatura');
    // Ctrl+S taslağı kaydeder (editörde kaydetme form gönderimi değildir).
    await page.keyboard.press('Control+s');
    await page.getByText('Taslak kaydedildi.').waitFor();
    await page.waitForURL(u => /^\/satis\/[0-9a-f-]{36}$/.test(u.pathname));
    copyUrl = new URL(page.url()).pathname;
    await page.waitForTimeout(500);
    const draft = await call('GET', '/api/v1/sales-invoices/' + copyUrl.split('/').pop());
    if (draft.id === sale || draft.status !== 'draft') throw new Error('kopya ayrı bir taslak değil');
    if (draft.customer_id !== C1 || draft.lines.length !== 1 || draft.lines[0].quantity !== 4 || Number(draft.lines[0].unit_price) !== 95) {
      throw new Error('kopya: ' + JSON.stringify(draft.lines));
    }
    if (draft.invoice_date !== iso(0)) throw new Error('kopyanın tarihi: ' + draft.invoice_date);
    // Eski faturaya dokunulmadı.
    const old = await call('GET', '/api/v1/sales-invoices/' + sale);
    if (old.status !== 'posted' || old.invoice_date !== iso(-3)) throw new Error('eski fatura değişti');
  });

  await step('same-again-purchase', async () => {
    await page.goto(`${BASE}/alis/${purchase}`);
    await page.getByRole('heading', { level: 1 }).filter({ hasText: 'MT-2026-881' }).waitFor();
    await page.waitForTimeout(500);
    await (await action('Aynısından yeni')).click();
    await page.waitForURL(u => u.pathname === '/alis/yeni' && u.searchParams.get('kopya') === purchase);
    await main().locator('[data-kopya]').getByText('alışının kopyası').waitFor();
    await until('tedarikçi geldi', async () => (await main().locator('input').evaluateAll(list => list.some(i => i.value === 'Medikal Tedarik A.Ş.' || i.placeholder === 'Medikal Tedarik A.Ş.'))));
    // Belgeye özel bilgiler boş: tedarikçinin fatura numarası, SKT, parti.
    const values = await main().locator('input').evaluateAll(list => list.map(i => i.value));
    if (values.includes('MT-2026-881')) throw new Error('eski fatura numarası kopyalandı');
    if (values.includes('2028-12-31') || values.includes('L-77')) throw new Error('SKT ya da parti kopyalandı');
    if (!values.some(v => v === '1.000,00' || v === '1000,00' || v === '1.000')) throw new Error('fiyat gelmedi: ' + values.join('|'));
    await shot('kopya-alis');
  });

  await step('same-again-expense', async () => {
    await page.goto(`${BASE}/giderler/${expense}`);
    await page.getByRole('heading', { name: 'Masraf fişi', level: 1 }).waitFor();
    await page.waitForTimeout(500);
    await (await action('Aynısından yeni')).click();
    await page.waitForURL(u => u.pathname === '/giderler/yeni' && u.searchParams.get('kopya') === expense);
    await main().locator('[data-kopya]').getByText('fişinin kopyası').waitFor();
    await page.getByRole('heading', { name: 'Yeni masraf fişi', level: 1 }).waitFor();
    if (await main().getByLabel('Tarih', { exact: true }).inputValue() !== iso(0)) throw new Error('tarih bugün değil');
    const values = await main().locator('input, textarea').evaluateAll(list => list.map(i => i.value));
    if (!values.includes('İnternet faturası')) throw new Error('açıklama gelmedi');
    if (values.includes('TT-1001')) throw new Error('belge numarası kopyalandı');
    if (!values.includes('1.200,00')) throw new Error('tutar gelmedi: ' + values.join('|'));
    await shot('kopya-fis');
    // Fiş kesilir: yeni bir fiş oluşur, eskisi durur.
    await main().getByRole('button', { name: 'Fişi kes' }).click();
    await page.waitForURL(u => /^\/giderler\/[0-9a-f-]{36}$/.test(u.pathname) && !u.pathname.endsWith(expense));
    const list = await call('GET', '/api/v1/expenses');
    const same = list.filter(e => e.description === 'İnternet faturası' && e.status === 'posted');
    if (same.length !== 2) throw new Error('fiş sayısı: ' + same.length);
  });

  await step('ctrl-s-saves-the-form', async () => {
    await page.goto(`${BASE}/cariler/${C1}/duzenle`);
    await main().getByLabel('Telefon').fill('0392 444 00 11');
    await page.keyboard.press('Control+s');
    await page.waitForURL(`${BASE}/cariler/${C1}`);
    if ((await call('GET', '/api/v1/parties/' + C1)).phone !== '0392 444 00 11') throw new Error('kaydedilmedi');
    // Kaydedilecek form yoksa tuş bir şey yapmaz (sayfa bozulmaz).
    await page.goto(BASE + '/cariler');
    await page.keyboard.press('Control+s');
    await page.getByRole('list', { name: 'Cariler' }).waitFor();
  });

  await step('recently-opened', async () => {
    await page.goto(`${BASE}/urunler/${A1}`);
    await page.getByRole('heading', { level: 1 }).filter({ hasText: '100 MM DISH' }).waitFor();
    await page.waitForTimeout(500);
    await page.goto(`${BASE}/cariler/${C1}`);
    await page.getByRole('heading', { level: 1 }).filter({ hasText: 'Işık Tüp Bebek Merkezi' }).waitFor();
    await page.waitForTimeout(500);
    await page.goto(BASE + '/satis');
    await page.getByRole('heading', { name: 'Satış faturaları', level: 1 }).waitFor();
    // "/" arama kutusuna gider; kutu boşken son açılanlar çıkar, en yenisi başta.
    await page.keyboard.press('/');
    const box = page.getByRole('listbox', { name: 'Son açılanlar' });
    await box.waitFor();
    const rows = await box.getByRole('option').evaluateAll(list => list.map(li => li.innerText.replace(/\s+/g, ' ').trim()));
    if (!rows[0].startsWith('Işık Tüp Bebek Merkezi') || !rows[0].endsWith('Cari')) throw new Error('ilk satır: ' + rows[0]);
    if (!rows[1].includes('100 MM DISH') || !rows[1].endsWith('Ürün')) throw new Error('ikinci satır: ' + rows[1]);
    if (!rows.some(r => r.includes(saleNo))) throw new Error('fatura listede yok: ' + rows.join(' | '));
    // Başlığı kaydı söylemeyen sayfa kendi adıyla görünür: fiş açıklamasıyla, taslak müşterisiyle.
    if (!rows.some(r => r === 'İnternet faturası Masraf fişi')) throw new Error('fiş adıyla yok: ' + rows.join(' | '));
    if (!rows.some(r => r === 'Taslak fatura · Işık Tüp Bebek Merkezi Satış faturası')) throw new Error('taslak adıyla yok: ' + rows.join(' | '));
    // Liste, "yeni" ve düzenleme sayfaları listeye girmez.
    if (rows.some(r => /Satış faturaları|Cariyi düzenle|Yeni/.test(r))) throw new Error('kayıt olmayan sayfa: ' + rows.join(' | '));
    await shot('son-acilanlar');
    // ↓ ve Enter ikinci kaydı açar.
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.waitForURL(`${BASE}/urunler/${A1}`);
    // Yazmaya başlayınca liste aramaya döner.
    await page.keyboard.press('/');
    await page.getByRole('combobox', { name: 'Genel arama' }).fill('Işık');
    await page.getByRole('listbox', { name: 'Arama sonuçları' }).getByText('Işık Tüp Bebek Merkezi').first().waitFor();
    await page.keyboard.press('Escape');
    // Başka kullanıcının listesi ayrıdır.
    const mine = await page.evaluate(() => Object.keys(localStorage).filter(k => k.startsWith('dirhem.son.')));
    if (mine.length !== 1 || mine[0] !== 'dirhem.son.ali') throw new Error('anahtar: ' + mine.join(','));
  });

  await browser.close();
  if (problems.length) { console.log('sayfa hataları:', problems); failed++; }
  if (failed) { console.log(`${failed} adım başarısız`); process.exit(1); }
})().catch(e => { console.error(e); process.exit(1); });
