// Hazırlık ve teslimat (Faz 3 3.2) telefon boyutunda (390 × 800, dokunmatik): teslimat listesi
// → hazırlık listesi → teslim edildi → tahsilat formu (müşteri seçili) → fatura görünümü →
// sayım; ana ekran kısayolu (manifest). Telefona özel ekran yoktur (25.11.2026 kararı): normal
// sayfalar telefonda da kullanılır.
// Veri: e2e/seed.sql, e2e/delivery.seed.sql (bir partinin lot no'su) ve betiğin API ile açtığı
// kayıtlar (kasa, çalışan, iki fatura).
const { chromium, exe, BASE, out, action, hasAction, actionNames } = require('./lib.cjs');

const DAY = 86400000;
const iso = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const daysFromToday = n => iso(new Date(Date.now() + n * DAY));
const PHONE = { viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 };

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900)); if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const page = await (await browser.newContext(PHONE)).newPage();
  watch(page);
  let failed = 0;
  let current = page;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await current.screenshot({ path: `${out}/fail-delivery-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  const shot = (name, p = page) => p.screenshot({ path: `${out}/delivery-${name}.png`, fullPage: true });
  // Sayfa yatay kaymamalı: telefon genişliğine sığar.
  const fits = async (p = page) => {
    const extra = await p.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (extra > 1) throw new Error(`sayfa ${extra} px taşıyor`);
  };
  const api = (p, method, url, body) => p.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
    return t ? JSON.parse(t) : null;
  }, [method, url, body]);

  await login(page, 'ali', 'deneme-parola-1');

  await step('empty-lists', async () => {
    // Henüz fatura kesilmedi: boş liste neyin burada görüneceğini söyler.
    await page.goto(BASE + '/teslimat');
    await page.getByText('Teslim bekleyen fatura yok: kesilen faturalar burada görünür.').waitFor();
    await page.getByRole('tab', { name: 'Teslim edilenler' }).tap();
    await page.getByText('Henüz teslim edilen fatura yok: "Teslim edildi" ile işaretlenen faturalar burada görünür.').waitFor();
    await fits();
  });
  await shot('4-teslimat-bos');

  // Deneme verisi: EUR kasası, çalışan, iki fatura. Eski fatura (116,00 EUR) vadesi geçmiş,
  // yeni fatura (8 × 50 + %5 = 420,00 EUR) iki partiden çıkar: SKT'si yakın partiden 6, sonrakinden 2.
  const old = daysFromToday(-75);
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
    await call('PUT', '/api/v1/money-accounts/' + uuid(), { kind: 'cash', name: 'Kasa EUR', currency: 'EUR', iban: null, is_active: true });
    await call('PUT', '/api/v1/money-accounts/' + uuid(), { kind: 'cash', name: 'Kasa TL', currency: 'TRY', iban: null, is_active: true });
    const customer = '01900000-0000-7000-8000-0000000000c1';
    const sale = async (date, product, description, quantity, price, vat) => {
      const id = uuid();
      await call('PUT', '/api/v1/sales-invoices/' + id, { customer_id: customer, invoice_date: date, currency: 'EUR', notes: 'Kapıda teslim', lines: [{ id: uuid(), product_id: product, description, quantity, unit_price: price, discount_percent: '0', vat_percent: vat }] });
      const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
      const posted = await call('POST', `/api/v1/sales-invoices/${id}/post`, { form_no: preview.suggested_form_no });
      return { id, no: posted.invoice_no };
    };
    const first = await sale(old, '01900000-0000-7000-8000-0000000000a3', 'KÜLTÜR BESİYERİ', 1, '100', '16');
    // İlk fatura teslim edilmiş sayılır; teslimat listesinde yalnızca yenisi bekler.
    await call('POST', `/api/v1/sales-invoices/${first.id}/deliver`, {});
    const second = await sale(new Date().toISOString().slice(0, 10), '01900000-0000-7000-8000-0000000000a1', '100 MM DISH', 8, '50', '5');
    return { first, second };
  }, old);

  // Teslimatı çalışan yapar.
  const emp = await (await browser.newContext(PHONE)).newPage();
  watch(emp);
  await login(emp, 'ayse', 'calisan-parola-1');
  current = emp;
  await step('picking-list', async () => {
    await emp.goto(BASE + '/teslimat');
    await emp.getByText(ids.second.no).waitFor();
    if (await emp.getByText(ids.first.no).count()) throw new Error('teslim edilen fatura bekleyenlerde');
    // Kartta fatura no'nun yanında matbu no yazar.
    await emp.getByRole('link', { name: new RegExp(`^${ids.second.no} · matbu no \\d+$`) }).waitFor();
    await shot('5-teslimat-bekleyen', emp);
    // Arama her şeyi gizlerse liste bunu söyler; "Süzgeci temizle" aramayı boşaltır.
    await emp.getByRole('searchbox', { name: 'Teslimatta ara' }).fill('böyle bir fatura yok');
    await emp.getByText('Bu aramaya uyan teslim bekleyen fatura yok.').waitFor();
    await emp.getByRole('button', { name: 'Süzgeci temizle' }).tap();
    await emp.getByText(ids.second.no).waitFor();
    if (await emp.getByRole('searchbox', { name: 'Teslimatta ara' }).inputValue() !== '') throw new Error('arama temizlenmedi');
    await emp.getByRole('link', { name: 'Hazırlık listesi' }).tap();
    await emp.waitForURL(`**/hazirlik/${ids.second.id}`);
    await emp.getByRole('heading', { name: 'Hazırlık listesi' }).waitFor();
    // Sağ üstte iki işlem var: "İşlemler" menüsündedir. "Teslim edildi" önce onay ister; "Vazgeç"
    // faturayı işaretlemez.
    const pickingActions = (await actionNames(emp)).join(' | ');
    if (pickingActions !== 'Yazdır | Teslim edildi') throw new Error('hazırlık işlemleri: ' + pickingActions);
    await (await action(emp, 'Teslim edildi')).tap();
    const sure = emp.getByRole('alertdialog', { name: 'Onay' });
    await sure.getByText(`${ids.second.no} numaralı fatura`, { exact: false }).waitFor();
    await sure.getByRole('button', { name: 'Vazgeç' }).tap();
    await sure.waitFor({ state: 'detached' });
    if ((await actionNames(emp)).join(' | ') !== 'Yazdır | Teslim edildi') throw new Error('vazgeçince fatura işaretlendi');
    const skt = d => { const [y, m, dd] = daysFromToday(d).split('-'); return `SKT ${dd}.${m}.${y}`; };
    await emp.getByText(skt(40)).waitFor();
    await emp.getByText(skt(400)).waitFor();
    await emp.getByText('6 adet').waitFor();
    await emp.getByText('2 adet').waitFor();
    await emp.getByText('Kapıda teslim').waitFor();
    if (await emp.getByText(/50,00|420,00/).count()) throw new Error('hazırlık listesinde fiyat var');
    // Üreticinin numarası "lot …" diye yazar ("parti" stoğa girişin adıdır).
    await emp.getByText(`${skt(40)} · lot L-2401`).waitFor();
    if (await emp.getByText(/parti L-2401/).count()) throw new Error('lot no "parti" diye yazıyor');
    // İşaretlerin kaydedilmediği sayfada yazar; işaret sayfa yenilenince silinir.
    await emp.getByText('İşaretler kaydedilmez: yalnızca toplarken yardımcı olur, sayfa yenilenince silinir.').waitFor();
    const tick = emp.getByRole('checkbox', { name: 'Alındı: 100 MM DISH' });
    await tick.tap();
    if (!(await tick.isChecked())) throw new Error('işaretlenmedi');
    await emp.reload();
    await emp.getByRole('heading', { name: 'Hazırlık listesi' }).waitFor();
    if (await tick.isChecked()) throw new Error('işaret yenilemeden sonra duruyor');
    await tick.tap();
    await fits(emp);
  });
  await shot('6-hazirlik', emp);

  await step('mark-delivered', async () => {
    await emp.getByRole('link', { name: '← Fatura' }).tap();
    await emp.waitForURL(`**/satis/${ids.second.id}`);
    await emp.goto(BASE + '/teslimat');
    await emp.getByRole('button', { name: 'Teslim edildi' }).tap();
    // Yanlış faturaya basılmasın: önce hangi faturanın işaretleneceği sorulur.
    const ask = emp.getByRole('alertdialog', { name: 'Onay' });
    await ask.getByText(`${ids.second.no} numaralı fatura`, { exact: false }).waitFor();
    await ask.getByRole('button', { name: 'Teslim edildi olarak işaretle' }).tap();
    await emp.getByText(/Teslim edildi · \d\d\.\d\d\.\d{4} \d\d:\d\d · Ayşe Kaya/).waitFor();
    // Teslimatta alınan para normal tahsilat formuyla girilir; müşteri seçili gelir.
    const collect = await emp.getByRole('link', { name: 'Tahsilat gir' }).getAttribute('href');
    if (collect !== `/tahsilat/yeni?cari=01900000-0000-7000-8000-0000000000c1&fatura=${ids.second.id}`) throw new Error('tahsilat bağlantısı ' + collect);
    await emp.getByRole('tab', { name: 'Teslim edilenler' }).tap();
    await emp.getByText(ids.second.no).waitFor();
    await emp.getByText(ids.first.no).waitFor();
    await emp.getByRole('searchbox', { name: 'Teslimatta ara' }).fill('böyle bir fatura yok');
    await emp.getByText('Bu aramaya uyan teslim edilen fatura yok.').waitFor();
    await emp.getByRole('button', { name: 'Süzgeci temizle' }).tap();
    await emp.getByText(ids.first.no).waitFor();
    // Bekleyen kalmadı.
    await emp.getByRole('tab', { name: 'Bekleyenler' }).tap();
    await emp.getByText('Teslim bekleyen fatura yok: kesilen faturalar burada görünür.').waitFor();
    await emp.getByRole('tab', { name: 'Teslim edilenler' }).tap();
    await emp.getByText(ids.first.no).waitFor();
    await fits(emp);
  });
  await shot('7-teslim-edilenler', emp);

  await step('collection-form', async () => {
    await emp.goto(BASE + '/tahsilat/yeni?cari=01900000-0000-7000-8000-0000000000c1');
    await emp.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]')?.placeholder.includes('Işık'));
    await emp.getByRole('heading', { name: /Yeni tahsilat/ }).waitFor();
    // İşlem düğmeleri telefonda ekranın altında durur; silme onay ister.
    await emp.getByRole('button', { name: 'Kesinleştir' }).waitFor();
    await emp.getByRole('button', { name: 'Taslağı sil' }).waitFor();
    await fits(emp);
    // Adresle seçili gelen müşteri kaydedilmemiş değişiklik sayılmaz: listeye dönmek sorulmaz.
    await emp.getByRole('link', { name: '← Tahsilatlar' }).tap();
    await emp.waitForURL(/\/tahsilat$/);
    if (await emp.getByRole('alertdialog').count()) throw new Error('değişiklik yokken çıkış soruldu');
    await emp.goto(BASE + '/tahsilat/yeni?cari=01900000-0000-7000-8000-0000000000c1');
    await emp.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]')?.placeholder.includes('Işık'));
    // Yazılınca sorulur.
    await emp.getByLabel('Tutar', { exact: true }).fill('10,00');
    await emp.getByRole('link', { name: '← Tahsilatlar' }).tap();
    await emp.getByRole('alertdialog', { name: 'Kaydedilmemiş değişiklikler' }).getByRole('button', { name: 'Sayfada kal' }).tap();
    await fits(emp);
  });
  await shot('7b-tahsilat-formu', emp);

  await step('employee-invoice-view', async () => {
    await emp.goto(`${BASE}/satis/${ids.second.id}`);
    const box = emp.getByRole('region', { name: 'Teslimat' });
    await box.getByText(/Teslim edildi · .* · Ayşe Kaya/).waitFor();
    if (await box.getByRole('button', { name: 'Teslimi geri al' }).count()) throw new Error('çalışan geri alabiliyor');
    const copy = await box.getByRole('link', { name: 'Suret (PDF)' }).getAttribute('href');
    const head = await emp.evaluate(async url => { const r = await fetch(url); const b = new Uint8Array(await r.arrayBuffer()); return [r.headers.get('content-type'), String.fromCharCode(...b.slice(0, 4))]; }, copy);
    if (head[0] !== 'application/pdf' || head[1] !== '%PDF') throw new Error('suret ' + head);
    await fits(emp);
  });
  await shot('8-fatura', emp);

  await step('stock-count', async () => {
    await emp.goto(BASE + '/sayim');
    await emp.getByRole('button', { name: 'Yeni sayım' }).tap();
    await emp.getByRole('button', { name: 'Sayımı başlat' }).tap();
    await emp.waitForURL(/\/sayim\/[0-9a-f-]{36}$/);
    const box = emp.getByRole('textbox', { name: /^Sayılan: 100 MM DISH/ }).first();
    await box.fill('7');
    await emp.getByText('-1', { exact: true }).waitFor();
    await emp.getByRole('button', { name: 'Kaydet' }).tap();
    await emp.getByText('Sayım kaydedildi.').waitFor();
    await fits(emp);
  });
  await shot('10-sayim', emp);

  current = page;
  await step('manager-undo-delivery', async () => {
    await page.goto(`${BASE}/satis/${ids.second.id}`);
    const box = page.getByRole('region', { name: 'Teslimat' });
    await box.getByRole('button', { name: 'Teslimi geri al' }).tap();
    const dialog = page.getByRole('region', { name: /teslim geri alınsın mı/ });
    await dialog.getByLabel('Neden').fill('Yanlış işaretlendi');
    await dialog.getByRole('button', { name: 'Teslimi geri al' }).tap();
    await box.getByText('Hazırlanıyor').waitFor();
    await box.getByRole('button', { name: 'Teslim edildi' }).tap();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Teslim edildi olarak işaretle' }).tap();
    await box.getByText(/Teslim edildi · .* · Ali Yılmaz/).waitFor();
    const trail = await api(page, 'GET', `/api/v1/audit?entity_type=sales_invoice&entity_id=${ids.second.id}`);
    const actions = trail.entries.map(e => e.action).filter(a => /deliver/.test(a));
    if (actions.join(',') !== 'deliver,undeliver,deliver') throw new Error('iz ' + actions);
  });
  await shot('11-fatura-yonetici');

  await step('manifest', async () => {
    const links = await page.evaluate(() => [document.querySelector('link[rel=manifest]')?.getAttribute('href'), document.querySelector('link[rel=apple-touch-icon]')?.getAttribute('href')]);
    if (links[0] !== '/manifest.webmanifest' || links[1] !== '/apple-touch-icon.png') throw new Error('bağlantılar ' + links);
    const result = await page.evaluate(async () => {
      const r = await fetch('/manifest.webmanifest');
      const manifest = await r.json();
      const icons = [];
      for (const icon of [...manifest.icons, { src: '/apple-touch-icon.png' }]) {
        const i = await fetch(icon.src);
        const bitmap = await createImageBitmap(await i.blob());
        icons.push([icon.src, i.headers.get('content-type'), bitmap.width, icon.sizes || '180x180']);
      }
      return { type: r.headers.get('content-type'), manifest, icons };
    });
    if (result.type !== 'application/manifest+json') throw new Error('manifest türü ' + result.type);
    const m = result.manifest;
    if (m.name !== 'Dirhem' || m.display !== 'standalone' || m.start_url !== '/') throw new Error('manifest ' + JSON.stringify(m));
    for (const [src, type, width, sizes] of result.icons) {
      if (type !== 'image/png' || `${width}x${width}` !== sizes) throw new Error(`ikon ${src} ${type} ${width} ${sizes}`);
    }
  });

  // Stoğu bekleyen adedi olan, bütünüyle ödenmiş fatura: onay bekleyen adedi söyler, teslimden
  // sonra "Tahsilat gir" önerilmez. PIP'ten 3 var, 5 satılır (2 adet bekler); 5 × 10 + %5 = 52,50.
  await step('waiting-and-paid', async () => {
    const id = await page.evaluate(async () => {
      const call = async (method, url, body) => {
        const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
        const t = await r.text();
        if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
        return t ? JSON.parse(t) : null;
      };
      const uuid = () => crypto.randomUUID();
      const customer = '01900000-0000-7000-8000-0000000000c1';
      const id = uuid();
      const line = uuid();
      await call('PUT', '/api/v1/sales-invoices/' + id, { customer_id: customer, invoice_date: new Date().toLocaleDateString('sv-SE'), currency: 'EUR', lines: [{ id: line, product_id: '01900000-0000-7000-8000-0000000000a2', description: 'ICSI PIPET', quantity: 5, unit_price: '10', discount_percent: '0', vat_percent: '5' }] });
      const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
      await call('POST', `/api/v1/sales-invoices/${id}/post`, { form_no: preview.suggested_form_no, pending: [{ line_id: line, reason: 'loan_expected' }] });
      const account = (await call('GET', '/api/v1/money-accounts')).find(a => a.currency === 'EUR').id;
      const payment = uuid();
      await call('PUT', '/api/v1/payments/' + payment, {
        direction: 'in', party_id: customer, payment_date: new Date().toLocaleDateString('sv-SE'), method: 'cash',
        money_account_id: account, cheque: null, currency: 'EUR', amount: '52.50', conversion_rate: null, import_file_id: null,
        notes: null, allocations: [{ document_id: id, settled_amount: '52.50' }],
      });
      await call('POST', `/api/v1/payments/${payment}/post`, {});
      return id;
    });
    await page.goto(BASE + '/teslimat');
    await page.getByRole('button', { name: 'Teslim edildi' }).tap();
    const ask = page.getByRole('alertdialog', { name: 'Onay' });
    await ask.getByText('Dikkat: 2 adet stoğu bekliyor.', { exact: false }).waitFor();
    await fits();
    await shot('13-bekleyen-adet-onayi');
    await ask.getByRole('button', { name: 'Teslim edildi olarak işaretle' }).tap();
    await page.getByText(/Teslim edildi · \d\d\.\d\d\.\d{4} \d\d:\d\d · Ali Yılmaz/).waitFor();
    if (await page.getByRole('link', { name: 'Tahsilat gir' }).count()) throw new Error('ödenen faturada "Tahsilat gir" var');
    // Faturanın sayfasında da ödendi yazar, tahsilat düğmesi yoktur.
    await page.goto(`${BASE}/satis/${id}`);
    await page.getByRole('heading').getByText('ödendi', { exact: true }).waitFor();
    if (await hasAction(page, 'Tahsilat gir')) throw new Error('fatura sayfasında "Tahsilat gir" var');
  });

  // Hazırlık listesinin kâğıt hali: bilgisayardan yazdırılır; menü ve üst çubuk basılmaz.
  const desk = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  watch(desk);
  current = desk;
  await login(desk, 'ali', 'deneme-parola-1');
  await step('picking-print', async () => {
    await desk.goto(`${BASE}/hazirlik/${ids.second.id}`);
    await desk.getByRole('heading', { name: 'Hazırlık listesi' }).waitFor();
    await desk.emulateMedia({ media: 'print' });
    if (await desk.getByRole('navigation', { name: 'Ana menü' }).isVisible()) throw new Error('menü basılıyor');
    if (await desk.getByRole('button', { name: 'Yazdır' }).isVisible()) throw new Error('düğme basılıyor');
    if (await desk.getByText(/İşaretler kaydedilmez/).isVisible()) throw new Error('işaret notu basılıyor');
    await desk.getByText('Teslim alan (ad, imza)').waitFor();
    await desk.pdf({ path: `${out}/delivery-hazirlik.pdf`, format: 'A4' });
    await desk.screenshot({ path: `${out}/delivery-12-hazirlik-baski.png`, fullPage: true });
    await desk.emulateMedia({ media: 'screen' });
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
