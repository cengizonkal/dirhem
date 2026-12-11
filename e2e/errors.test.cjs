// Hata mesajlarının yardımı: hata kutusu yapılacak işi düğme olarak taşır ("Kuru gir", "Dönem
// kilidini aç", "Kasaya koy"), bulunamayan kayıt adıyla yazar ve listesine döner, yükleme hatası
// "Yeniden dene" ile sayfa yenilenmeden yeniden yüklenir, program yeniden başlarken okuma
// kendiliğinden yeniden denenir, oturum biterse form kaybolmadan yeniden giriş yapılır,
// beklenmeyen hata kod taşır ve "Hata kayıtları"nda bulunur.
// Veri: e2e/seed.sql + e2e/errors.seed.sql (iki hata kaydı).
const { chromium, exe, BASE, out } = require('./lib.cjs');

const C1 = '01900000-0000-7000-8000-0000000000c1';
const A1 = '01900000-0000-7000-8000-0000000000a1';

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: BASE });
  const page = await context.newPage();
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-hata-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/hata-${name}.png`, fullPage: true });
  const main = () => page.getByRole('main');
  const region = name => page.getByRole('region', { name });
  const call = (method, url, body) => page.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
    return t ? JSON.parse(t) : null;
  }, [method, url, body]);
  const uuid = () => page.evaluate(() => crypto.randomUUID());
  // Koşul sağlanana kadar bekler (form açılırken seçim kutuları sonradan dolar).
  const until = async (what, check) => {
    for (let i = 0; i < 50; i++) { if (await check()) return; await page.waitForTimeout(100); }
    throw new Error('olmadı: ' + what);
  };
  const today = new Date().toLocaleDateString('sv-SE');

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('missing-record-names-itself', async () => {
    await page.goto(`${BASE}/satis/${await uuid()}`);
    const alert = main().getByRole('alert');
    await alert.getByText('Fatura bulunamadı. Silinmiş olabilir.').waitFor();
    // Olmayan kayıt yeniden denenmez: yalnız listeye dönen düğme vardır.
    if (await alert.getByRole('button', { name: 'Yeniden dene' }).count()) throw new Error('olmayan kayıtta "Yeniden dene"');
    await shot('bulunamadi');
    await alert.getByRole('link', { name: 'Satış faturalarını aç' }).click();
    await page.waitForURL(BASE + '/satis');
    await page.getByRole('heading', { name: 'Satış faturaları', level: 1 }).waitFor();

    await page.goto(`${BASE}/cariler/${await uuid()}`);
    await main().getByRole('alert').getByText('Cari bulunamadı. Silinmiş olabilir.').waitFor();
    await main().getByRole('alert').getByRole('link', { name: 'Carileri aç' }).waitFor();
    await page.goto(`${BASE}/urunler/${await uuid()}`);
    await main().getByRole('alert').getByText('Ürün bulunamadı. Silinmiş olabilir.').waitFor();
  });

  await step('missing-rate-opens-the-rate-form', async () => {
    // Kur tablosu 90 gün geriye gider; 2020'nin kuru yok.
    const id = await uuid();
    await call('PUT', '/api/v1/sales-invoices/' + id, {
      customer_id: C1, invoice_date: '2020-01-08', currency: 'EUR',
      lines: [{ id: await uuid(), product_id: A1, description: 'Deneme', quantity: 1, unit_price: '10', discount_percent: '0', vat_percent: '16' }],
    });
    await page.goto(`${BASE}/satis/${id}`);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const alert = region('Faturayı kes').getByRole('alert').filter({ hasText: 'EUR kuru yok' });
    await alert.waitFor();
    await shot('kur-yok');
    const link = alert.getByRole('link', { name: 'Kuru gir' });
    const href = await link.getAttribute('href');
    const date = new URL(href, BASE).searchParams.get('tarih');
    if (!/^2020-01-0\d$/.test(date) || !href.includes('para=EUR')) throw new Error('bağlantı: ' + href);
    await link.click();
    await page.waitForURL(u => u.pathname === '/kurlar');
    // Giriş bölümü dolu açılır: gün ve para birimi seçili, kullanıcı yalnız kuru yazar.
    const form = region('Kur gir');
    await form.getByText('Bu gün için kur yok').waitFor();
    if (await form.getByLabel('Bülten tarihi').inputValue() !== date) throw new Error('tarih dolu değil');
    // Etiket seçim kutusunu sarar; kutular sırayla: döviz, tür.
    if (await form.locator('select').nth(0).inputValue() !== 'EUR') throw new Error('para birimi dolu değil');
    await form.getByLabel('1 birim döviz kaç TL').fill('30');
    await form.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Kur kaydedildi').first().waitFor();
    // Kur girilince fatura kesilebilir: ön izlemede kur sorunu kalmaz.
    const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
    if (preview.rate_problem) throw new Error('kur girildi ama sorun sürüyor: ' + preview.rate_problem);
  });

  let till;
  await step('short-till-offers-the-ways-in', async () => {
    till = await uuid();
    await call('PUT', '/api/v1/money-accounts/' + till, { kind: 'cash', name: 'Kasa TL', currency: 'TRY', iban: null, is_active: true });
    await page.goto(BASE + '/kasa-banka');
    await main().getByRole('button', { name: 'Kasaya koy / kasadan al' }).first().click();
    const form = region('Kasaya koy / kasadan al');
    await form.getByLabel('Hesap').selectOption(till);
    await form.getByLabel('Tutar').fill('100');
    await form.getByRole('button', { name: 'Hareketi kaydet' }).click();
    const alert = form.getByRole('alert').filter({ hasText: 'Kasa eksiye düşer' });
    await alert.waitFor();
    await shot('kasa-eksi');
    const hrefs = await alert.getByRole('link').evaluateAll(links => links.map(a => a.textContent.trim() + ' ' + a.getAttribute('href')));
    const expected = ['Tahsilat gir /tahsilat/yeni', `Virman / bozdurma /kasa-banka?virman=${till}`, `Kasaya koy /kasa-banka?koy=${till}`];
    if (JSON.stringify(hrefs) !== JSON.stringify(expected)) throw new Error('düğmeler: ' + hrefs.join(' | '));
    // "Kasaya koy": form "Kasaya koydu" ve o kasa seçili açılır.
    await alert.getByRole('link', { name: 'Kasaya koy' }).click();
    await page.waitForURL(u => u.searchParams.get('koy') === till);
    const opened = region('Kasaya koy / kasadan al');
    await until('"Kasaya koydu" seçili', async () => (await opened.getByLabel('İşlem').inputValue()) === 'deposit');
    await until('kasa seçili', async () => (await opened.getByLabel('Hesap').inputValue()) === till);
    await opened.getByLabel('Tutar').fill('500');
    await opened.getByRole('button', { name: 'Hareketi kaydet' }).click();
    await opened.waitFor({ state: 'detached' });
    // Virman bağlantısı virman formunu o kasaya giriş olarak açar.
    await page.goto(`${BASE}/kasa-banka?virman=${till}`);
    const transfer = region('Virman / döviz bozdurma');
    await transfer.waitFor();
    await until('giren hesap seçili', async () => (await transfer.getByLabel('Giren hesap').inputValue()) === till);
  });

  await step('locked-period-offers-the-lock-page', async () => {
    const settings = await call('GET', '/api/v1/settings');
    if (!settings.legal_name) await call('PUT', '/api/v1/settings', { ...settings, legal_name: 'Deneme Ltd.' });
    await call('PUT', '/api/v1/settings/period-lock', { lock_date: '2019-12-31' });
    await page.goto(BASE + '/kasa-banka');
    await main().getByRole('button', { name: 'Kasaya koy / kasadan al' }).first().click();
    const form = region('Kasaya koy / kasadan al');
    await form.getByLabel('İşlem').selectOption('deposit');
    await form.getByLabel('Hesap').selectOption(till);
    await form.getByLabel('Tutar').fill('50');
    await form.getByLabel('Tarih').fill('2019-06-03');
    await form.getByRole('button', { name: 'Hareketi kaydet' }).click();
    const alert = form.getByRole('alert').filter({ hasText: 'Dönem kilitli' });
    await alert.waitFor();
    await shot('donem-kilitli');
    await alert.getByRole('link', { name: 'Dönem kilidini aç' }).click();
    await page.waitForURL(BASE + '/kdv');
    await call('PUT', '/api/v1/settings/period-lock', { lock_date: null });
  });

  await step('retry-reloads-only-the-failed-part', async () => {
    let block = true;
    await page.route('**/api/v1/parties?*', route => (block ? route.abort() : route.continue()));
    await page.goto(BASE + '/cariler');
    await page.evaluate(() => { window.__ayniSayfa = true; });
    // Okuma üç kez kendiliğinden yeniden denenir (~5 sn); sonra hata ve düğme çıkar.
    const alert = main().getByRole('alert').filter({ hasText: 'Sunucuya ulaşılamadı' });
    await alert.waitFor({ timeout: 15000 });
    await alert.getByText('Cihazın ofis ağına bağlı olduğunu denetleyin').waitFor();
    await shot('yeniden-dene');
    block = false;
    await alert.getByRole('button', { name: 'Yeniden dene' }).click();
    await page.getByRole('list', { name: 'Cariler' }).getByText('Işık Tüp Bebek Merkezi').waitFor();
    if (!(await page.evaluate(() => window.__ayniSayfa))) throw new Error('sayfa yenilendi');
    if (await main().getByRole('alert').filter({ hasText: 'Sunucuya ulaşılamadı' }).count()) throw new Error('hata kutusu kaldı');
    await page.unroute('**/api/v1/parties?*');
  });

  await step('restart-is-waited-out', async () => {
    // Güncelleme kurulurken kapıdaki sunucu 502 verir; birkaç saniye içinde düzelirse sayfa hata
    // göstermeden yüklenir.
    let refused = 0;
    const gateway = route => route.fulfill({ status: 502, contentType: 'text/html', body: '<html>Bad Gateway</html>' });
    await page.route('**/api/v1/products?*', route => (refused++ < 2 ? gateway(route) : route.continue()));
    await page.goto(BASE + '/urunler');
    await main().getByText('ICSI PIPET').first().waitFor({ timeout: 15000 });
    if (refused < 3) throw new Error('istek yeniden denenmedi: ' + refused);
    if (await main().getByRole('alert').count()) throw new Error('geçici kesinti hata olarak göründü');
    await page.unroute('**/api/v1/products?*');
    // Kesinti sürerse neden yazılır: ağ değil, program yeniden başlıyor.
    await page.route('**/api/v1/products?*', gateway);
    await page.reload();
    const alert = main().getByRole('alert').filter({ hasText: 'Program yeniden başlıyor' });
    await alert.waitFor({ timeout: 15000 });
    await alert.getByRole('button', { name: 'Yeniden dene' }).waitFor();
    await page.unroute('**/api/v1/products?*');
    await alert.getByRole('button', { name: 'Yeniden dene' }).click();
    await main().getByText('ICSI PIPET').first().waitFor();
  });

  await step('unexpected-error-carries-a-code', async () => {
    await page.route('**/api/v1/money-accounts?*', route => route.fulfill({
      status: 500, contentType: 'application/problem+json',
      body: JSON.stringify({
        type: 'about:blank', status: 500, code: 'internal', reference: 'K7Q2M9',
        title: 'Sunucuda beklenmeyen bir hata oluştu. Yeniden deneyin. Sorun sürerse hata kodunu yöneticinize bildirin.',
      }),
    }));
    await page.goto(BASE + '/kasa-banka');
    const alert = main().getByRole('alert').filter({ hasText: 'Hata kodu' }).first();
    await alert.waitFor();
    if ((await alert.locator('[data-hata-kodu]').textContent()) !== 'K7Q2M9') throw new Error('kod yok');
    await shot('hata-kodu');
    await alert.getByRole('button', { name: 'Kodu kopyala' }).click();
    await page.getByText('Hata kodu kopyalandı.').waitFor();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    if (copied !== 'Dirhem hata kodu: K7Q2M9 (sayfa: /kasa-banka)') throw new Error('pano: ' + copied);
    // Yönetici kaydı açar: sayfa o kodla süzülü gelir.
    await alert.getByRole('link', { name: 'Hata kaydını aç' }).click();
    await page.waitForURL(u => u.pathname === '/hata-kayitlari');
    await page.unroute('**/api/v1/money-accounts?*');
    await page.getByRole('heading', { name: 'Hata kayıtları', level: 1 }).waitFor();
    await main().getByRole('heading', { name: 'K7Q2M9' }).waitFor();
    await main().getByText('deneme: veritabanı cevap vermedi').waitFor();
    if (await main().getByRole('heading', { name: 'B4T8XW' }).count()) throw new Error('süzgeç çalışmadı');
    await shot('hata-kayitlari');
    await main().getByLabel('Hata kodu').fill('');
    await main().getByRole('heading', { name: 'B4T8XW' }).waitFor();
    await main().getByLabel('Hata kodu').fill('yok-böyle-kod');
    await main().getByText('Bu koda uyan hata kaydı yok.').waitFor();
  });

  await step('session-end-keeps-the-form', async () => {
    await page.goto(`${BASE}/cariler/${C1}/duzenle`);
    await main().getByLabel('Telefon').fill('0392 555 12 34');
    await main().getByLabel('Adres').fill('Dereboyu Cad. No: 12, Lefkoşa');
    // Oturum biter (çerez gider); kullanıcı bilmeden "Kaydet"e basar.
    await context.clearCookies();
    await main().getByRole('button', { name: 'Kaydet' }).click();
    const bar = page.getByRole('form', { name: 'Yeniden giriş' });
    await bar.getByText('Oturumunuzun süresi doldu.').waitFor();
    await shot('oturum-bitti');
    // Giriş sayfasına atılmaz; yazdıkları yerinde durur.
    if (await main().getByLabel('Telefon').inputValue() !== '0392 555 12 34') throw new Error('form boşaldı');
    await bar.getByLabel('Parola (ali)').fill('yanlış-parola');
    await bar.getByRole('button', { name: 'Giriş yap' }).click();
    await bar.getByRole('alert').filter({ hasText: 'Kullanıcı adı ya da parola hatalı.' }).waitFor();
    await bar.getByLabel('Parola (ali)').fill('deneme-parola-1');
    await bar.getByRole('button', { name: 'Giriş yap' }).click();
    await page.getByText('Giriş yapıldı. Yarım kalan işi yeniden deneyin.').waitFor();
    await bar.waitFor({ state: 'detached' });
    if (await main().getByLabel('Adres').inputValue() !== 'Dereboyu Cad. No: 12, Lefkoşa') throw new Error('form boşaldı');
    await main().getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL(`${BASE}/cariler/${C1}`);
    const saved = await call('GET', '/api/v1/parties/' + C1);
    if (saved.phone !== '0392 555 12 34') throw new Error('kaydedilmedi: ' + JSON.stringify(saved.phone));
  });

  await step('session-end-on-a-list-reloads-after-login', async () => {
    // Liste açılırken oturum yoksa: çubuk çıkar; girişten sonra liste kendiliğinden yüklenir.
    await page.goto(BASE + '/urunler');
    await main().getByText('ICSI PIPET').first().waitFor();
    await context.clearCookies();
    await page.getByRole('navigation', { name: 'Ana menü' }).getByRole('link', { name: 'Cariler', exact: true }).click();
    const bar = page.getByRole('form', { name: 'Yeniden giriş' });
    await bar.waitFor();
    await bar.getByLabel('Parola (ali)').fill('deneme-parola-1');
    await bar.getByRole('button', { name: 'Giriş yap' }).click();
    await page.getByRole('list', { name: 'Cariler' }).getByText('Işık Tüp Bebek Merkezi').waitFor();
  });

  await browser.close();
  if (failed) { console.log(`${failed} adım başarısız`); process.exit(1); }
})().catch(e => { console.error(e); process.exit(1); });
