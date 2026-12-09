// Raporlar: katalog, ciro raporu (seçenekler, tablo, grafik, Excel, yazdırma düzeni).
// Veri: e2e/seed.sql; faturalar API ile kesilir (kur sabit: EUR 50).
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-reports-${name}.png`, fullPage: true }); }
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  // Bu ay iki fatura: 1 × 100 (KDV %16) ve 8 × 50 (KDV %5) → ciro 500 EUR (KDV hariç).
  await page.evaluate(async () => {
    const call = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const t = await r.text();
      if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
      return t ? JSON.parse(t) : null;
    };
    const today = new Date();
    const date = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
    const customer = '01900000-0000-7000-8000-0000000000c1';
    for (const [product, description, quantity, price, vat] of [
      ['01900000-0000-7000-8000-0000000000a3', 'KÜLTÜR BESİYERİ', 1, '100', '16'],
      ['01900000-0000-7000-8000-0000000000a1', '100 MM DISH', 8, '50', '5'],
    ]) {
      const id = crypto.randomUUID();
      await call('PUT', '/api/v1/sales-invoices/' + id, { customer_id: customer, invoice_date: date, currency: 'EUR', lines: [{ id: crypto.randomUUID(), product_id: product, description, quantity, unit_price: price, discount_percent: '0', vat_percent: vat }] });
      const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
      await call('POST', `/api/v1/sales-invoices/${id}/post`, { form_no: preview.suggested_form_no });
    }
  });

  await step('catalog', async () => {
    await page.getByRole('link', { name: 'Raporlar', exact: true }).click();
    await page.waitForURL('**/raporlar');
    await page.getByRole('heading', { name: 'Satış' }).waitFor();
    await page.getByRole('link', { name: 'Ciro' }).waitFor();
  });
  await page.screenshot({ path: `${out}/reports-1-katalog.png`, fullPage: true });

  await step('turnover', async () => {
    await page.getByRole('link', { name: 'Ciro' }).click();
    await page.waitForURL('**/raporlar/turnover');
    const total = page.locator('tfoot');
    await total.getByText('500,00').waitFor();
    await page.getByRole('combobox', { name: 'Para birimi' }).selectOption('TRY');
    await total.getByText('25.000,00').waitFor();
    await page.getByRole('combobox', { name: 'Kırılım' }).selectOption('customer');
    await page.getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
    await page.getByRole('button', { name: 'Yazdır' }).waitFor();
  });
  await page.screenshot({ path: `${out}/reports-2-ciro.png`, fullPage: true });

  await step('excel', async () => {
    const href = await page.getByRole('link', { name: 'Excel' }).getAttribute('href');
    // Yönlendirici bağlantıyı sayfa sanmasın: tıklayınca dosya iner ("Sayfa bulunamadı" değil).
    if (await page.getByRole('link', { name: 'Excel' }).getAttribute('download') === null) throw new Error('download yok');
    if (!href.includes('/xlsx?') || !href.includes('currency=TRY') || !href.includes('by=customer')) throw new Error(href);
    const head = await page.evaluate(async url => {
      const r = await fetch(url);
      const b = new Uint8Array(await r.arrayBuffer());
      return [r.status, r.headers.get('content-type'), String.fromCharCode(b[0], b[1])];
    }, href);
    if (head[0] !== 200 || !head[1].includes('spreadsheetml') || head[2] !== 'PK') throw new Error(JSON.stringify(head));
  });

  await step('print-layout', async () => {
    await page.emulateMedia({ media: 'print' });
    if (await page.getByRole('navigation', { name: 'Ana menü' }).isVisible()) throw new Error('menü baskıda görünüyor');
    if (await page.getByRole('button', { name: 'Yazdır' }).isVisible()) throw new Error('seçenekler baskıda görünüyor');
    await page.pdf({ path: `${out}/reports-ciro.pdf`, format: 'A4', landscape: true });
    await page.emulateMedia({ media: 'screen' });
  });

  await step('deep-link', async () => {
    await page.goto(BASE + '/raporlar/turnover?by=customer&currency=EUR');
    await page.locator('tfoot').getByText('500,00').waitFor();
    if (await page.getByRole('combobox', { name: 'Kırılım' }).inputValue() !== 'customer') throw new Error('kırılım adresten gelmedi');
  });

  // "Kırılım" yalnızca gerçek kırılımın adıdır; ilk N, sıralama ve gün eşiği kendi adını taşır.
  await step('option-labels', async () => {
    await page.goto(BASE + '/raporlar/top-products');
    await page.getByRole('combobox', { name: 'Sıralama' }).selectOption('quantity');
    await page.getByRole('heading', { name: 'En çok satan ürünler · Adede göre' }).waitFor();
    if (await page.getByRole('combobox', { name: 'Kırılım' }).count()) throw new Error('sıralama "Kırılım" diye etiketli');
    await page.goto(BASE + '/raporlar/customer-concentration');
    await page.getByRole('combobox', { name: 'Gösterilen müşteri' }).selectOption('top5');
    await page.goto(BASE + '/raporlar/dead-stock');
    await page.getByRole('combobox', { name: 'Çıkışsız geçen süre' }).selectOption('90');
    await page.screenshot({ path: `${out}/reports-3-olu-stok.png`, fullPage: true });
  });

  // Gider dağılımındaki satır gider dökümünü açar: aynı dönem, satırın belgeleri, aynı toplam.
  // Belgeden ve dökümden geri dönünce raporun seçenekleri yerinde durur.
  await step('expense-detail', async () => {
    const rent = await page.evaluate(async () => {
      const call = async (method, url, body) => {
        const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
        const t = await r.text();
        if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
        return t ? JSON.parse(t) : null;
      };
      const today = new Date();
      const date = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
      const till = await call('PUT', '/api/v1/money-accounts/' + crypto.randomUUID(), { kind: 'cash', name: 'Kasa TL', currency: 'TRY', iban: null, is_active: true });
      // Kasa eksiye düşemez: önce işletme sahibi kasaya para koyar.
      await call('PUT', '/api/v1/owner-movements/' + crypto.randomUUID(), { moved_on: date, money_account_id: till.id, direction: 'deposit', amount: '100000', notes: null });
      const categories = await call('GET', '/api/v1/expense-categories');
      const ids = {};
      for (const [category, description, amount] of [['Kira', 'Dükkân kirası', '10000'], ['Elektrik', 'Elektrik faturası', '2500']]) {
        ids[category] = crypto.randomUUID();
        await call('PUT', '/api/v1/expenses/' + ids[category], {
          expense_date: date, category_id: categories.find(c => c.name === category).id, description, document_no: 'F-' + amount,
          payee_id: null, money_account_id: till.id, currency: 'TRY', net_amount: amount, vat_percent: '0',
          vat_amount: null, vat_deductible: true, notes: null,
        });
      }
      return ids.Kira;
    });
    await page.goto(BASE + '/raporlar/expense-breakdown');
    await page.getByRole('heading', { name: 'Gider dağılımı · Kategori' }).waitFor();
    await page.locator('tfoot').getByText('250,00').waitFor();
    // Seçenek değişince adrese yazılır; ilk açılışta adres yalındır.
    if (new URL(page.url()).search !== '') throw new Error('ilk açılışta adres değişti: ' + page.url());
    await page.getByRole('combobox', { name: 'Para birimi' }).selectOption('TRY');
    await page.locator('tfoot').getByText('12.500,00').waitFor();
    await page.waitForURL(/expense-breakdown\?.*currency=TRY/);
    // Grafikteki ad da bağlantıdır; tablodakine basılır.
    if (await page.getByRole('link', { name: 'Kira', exact: true }).count() !== 2) throw new Error('grafikte ya da tabloda Kira bağlantısı yok');
    await page.locator('tbody').getByRole('link', { name: 'Kira', exact: true }).click();
    await page.getByRole('heading', { name: 'Gider dökümü · Kira' }).waitFor();
    const foot = page.locator('tfoot');
    await foot.getByText('1 satır').waitFor();
    await foot.getByText('10.000,00').waitFor();
    if (await page.getByRole('combobox', { name: 'Kategori' }).inputValue() !== 'Kira') throw new Error('kategori adresten gelmedi');
    if (await page.locator('tbody tr').count() !== 1) throw new Error('dökümde başka kategori var');
    await page.screenshot({ path: `${out}/reports-4-gider-dokumu.png`, fullPage: true });
    // Belge kendi sayfasında açılır; geri dönünce döküm aynı süzgeçle durur.
    await page.locator('tbody').getByRole('link', { name: 'Dükkân kirası' }).click();
    await page.waitForURL('**/giderler/' + rent);
    await page.goBack();
    await page.getByRole('heading', { name: 'Gider dökümü · Kira' }).waitFor();
    // Kategori kutusu listeyi değiştirir: "Tümü" iki fişi de gösterir.
    await page.getByRole('combobox', { name: 'Kategori' }).selectOption('');
    await foot.getByText('2 satır').waitFor();
    await foot.getByText('12.500,00').waitFor();
    await page.getByRole('combobox', { name: 'Sıralama' }).selectOption('amount');
    await page.locator('tbody tr').first().getByText('Dükkân kirası').waitFor();
    // Dökümden geri: gider dağılımı seçilen para birimiyle açılır.
    await page.goBack();
    await page.getByRole('heading', { name: 'Gider dağılımı · Kategori' }).waitFor();
    await page.locator('tfoot').getByText('12.500,00').waitFor();
    if (await page.getByRole('combobox', { name: 'Para birimi' }).inputValue() !== 'TRY') throw new Error('geri dönünce para birimi korunmadı');
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
