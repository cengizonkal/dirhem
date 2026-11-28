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

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
