// Muhasebe raporları, ana ekran panosu ve müşavir paketi (Faz 4 3.6–3.8): pano masaüstünde ve
// telefonda (390 px), panonun grafikleri (son 12 ay, açık alacaklar), yedek uyarısı, çalışanın
// panosu (kâr yok), mizan, KDV listesi, paketin indirilmesi ve dönem kilidi önerisi.
// Veri: e2e/seed.sql; faturalar API ile bugüne kesilir (kur sabit: EUR 50).
const fs = require('fs');
const path = require('path');
const { chromium, exe, BASE, out } = require('./lib.cjs');

// Grafikler veriyle çizilince axe ile denetlenir (`axe.test.cjs` sayfaları verisiz gezer).
const AXE = path.join(path.dirname(require.resolve('axe-core')), 'axe.min.js');
const axe = async p => {
  await p.addScriptTag({ path: AXE });
  const found = await p.evaluate(async () => {
    const tags = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'];
    const result = await window.axe.run({ include: ['main'] }, { runOnly: { type: 'tag', values: tags } });
    return result.violations.map(v => `${v.id}: ${v.nodes.slice(0, 3).map(n => n.target.join(' ')).join(', ')}`);
  });
  if (found.length) throw new Error('axe: ' + found.join(' | '));
};

const pad = n => String(n).padStart(2, '0');
const now = new Date();
const month = `${now.getFullYear()}-${pad(now.getMonth() + 1)}`;
const lastDay = new Date(now.getFullYear(), now.getMonth() + 1, 0);
const lastText = `${pad(lastDay.getDate())}.${pad(lastDay.getMonth() + 1)}.${lastDay.getFullYear()}`;
const MONTHS = ['Ocak', 'Şubat', 'Mart', 'Nisan', 'Mayıs', 'Haziran', 'Temmuz', 'Ağustos', 'Eylül', 'Ekim', 'Kasım', 'Aralık'];
const monthName = `${MONTHS[now.getMonth()]} ${now.getFullYear()}`;
const PHONE = { viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 };

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, acceptDownloads: true })).newPage();
  watch(page);
  let failed = 0;
  let current = page;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await current.screenshot({ path: `${out}/fail-ledger-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  // Sayfa yatay kaymamalı: telefon genişliğine sığar.
  const fits = async p => {
    const extra = await p.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (extra > 1) throw new Error(`sayfa ${extra} px taşıyor`);
  };

  await login(page, 'ali', 'deneme-parola-1');

  // Firma ayarları (dönem kilidi ister), çalışan ve bugün iki fatura: 1 × 100 (KDV %16) ve
  // 8 × 50 (KDV %5) → ciro 500 EUR; maliyet 30 + 8 × 20 = 190 EUR → brüt kâr 310 EUR.
  await page.evaluate(async () => {
    const call = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const t = await r.text();
      if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
      return t ? JSON.parse(t) : null;
    };
    await call('PUT', '/api/v1/settings', { legal_name: 'Deneme Laboratuvar Ltd.', tax_office: null, tax_no: '1234567890', address: null, phone: null, rate_kind: 'buying', rate_date_rule: 'same_day', expiry_warn_days: [180, 90], invoice_max_lines: 15 });
    const roles = await call('GET', '/api/v1/roles');
    await call('PUT', '/api/v1/users/' + crypto.randomUUID(), { username: 'ayse', display_name: 'Ayşe Kaya', role_id: roles.find(r => r.name === 'Çalışan').id, is_active: true, new_password: 'calisan-parola-1' });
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

  await step('dashboard-desktop', async () => {
    await page.goto(BASE + '/');
    const turnover = page.getByRole('link', { name: /^Bu ayın cirosu/ });
    await turnover.getByText('500,00 EUR').waitFor();
    await turnover.getByText('2 fatura · KDV hariç').waitFor();
    const profit = page.getByRole('link', { name: /^Bu ayın brüt kârı/ });
    await profit.getByText('310,00 EUR').waitFor();
    await profit.getByText(/marj %62,0/).waitFor();
    await page.getByRole('link', { name: /^Bugünkü kur/ }).getByText('EUR 50,0000').waitFor();
    const backup = page.getByRole('group', { name: 'Son yedek' });
    await backup.getByText('Bilinmiyor').waitFor();
    // Yedek durumu bilinmiyorsa kırmızı uyarı yok; kartlar yerinde.
    if (await page.getByText(/Gece yedeği/).count()) throw new Error('yedek uyarısı çıktı');
    await page.getByRole('heading', { name: 'Vadesi geçen alacaklar' }).waitFor();
    await page.getByRole('heading', { name: 'Kritik stok' }).waitFor();
    if (!(await turnover.getAttribute('href')).startsWith('/raporlar/turnover?from=')) throw new Error('ciro bağlantısı');
  });
  await page.screenshot({ path: `${out}/ledger-1-pano.png`, fullPage: true });

  // Panonun grafikleri: adı içindekini söyler, sayılar kartın tablosunda da vardır.
  await step('dashboard-charts', async () => {
    const trend = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Son 12 ay: ciro ve brüt kâr' }) });
    await trend.getByRole('img', { name: `Son 12 ay: ciro ve brüt kâr, aylık sütun grafik. En yüksek ciro: ${monthName}, 500,00 EUR. Sayılar grafiğin altındaki tablodadır.` }).waitFor();
    const legend = trend.getByRole('list', { name: 'Gösterge' });
    await legend.getByText('Ciro', { exact: true }).waitFor();
    await legend.getByText('Brüt kâr', { exact: true }).waitFor();
    await trend.getByText(`${MONTHS[now.getMonth()]} sütunu soluktur: ay bitmedi.`).waitFor();
    // 12 ay, her ayda iki sütun; tablo kapalı başlar.
    if (await trend.getByRole('table').isVisible()) throw new Error('tablo açık başladı');
    await trend.getByText('Sayıları göster').click();
    const rows = trend.getByRole('table').locator('tbody tr');
    if (await rows.count() !== 12) throw new Error(`tabloda ${await rows.count()} ay var`);
    const thisMonth = trend.getByRole('row', { name: new RegExp(`^${monthName}`) });
    await thisMonth.getByText('500,00').waitFor();
    await thisMonth.getByText('310,00').waitFor();
    await thisMonth.getByText('%62,0').waitFor();
    const href = await thisMonth.getByRole('link', { name: monthName }).getAttribute('href');
    if (!href.startsWith(`/raporlar/turnover?from=${month}-01&to=`)) throw new Error('ay bağlantısı: ' + href);
    await trend.getByRole('row', { name: /^Toplam/ }).getByText('500,00').waitFor();
    await trend.screenshot({ path: `${out}/ledger-1b-son-12-ay.png` });

    // Açık alacaklar: iki fatura (KDV dahil 116 + 420 EUR), vadesi gelmemiş.
    const open = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Açık alacaklar' }) });
    await open.getByRole('img', { name: 'EUR: toplam 536,00 EUR. Vadesi gelmemiş 536,00 (%100).' }).waitFor();
    await open.getByRole('list', { name: 'Gösterge' }).getByText('31–60 gün').waitFor();
    await open.getByText('Tutarları göster').click();
    await open.getByRole('row', { name: /^Vadesi gelmemiş/ }).getByText('536,00').waitFor();
    await open.getByRole('row', { name: /^Toplam/ }).getByText('536,00').waitFor();
    if (await open.getByRole('link', { name: 'Müşterilere göre' }).getAttribute('href') !== '/raporlar/aging') throw new Error('müşterilere göre bağlantısı');
    await open.screenshot({ path: `${out}/ledger-1c-acik-alacaklar.png` });
    // İki grafik ve açık tabloları erişilebilirlik kurallarına uyar.
    await axe(page);

    // Bağlantı alacak yaşlandırma raporunu açar: aynı çubuk tablonun üstünde, altında müşteriler.
    await open.getByRole('link', { name: 'Müşterilere göre' }).click();
    await page.getByRole('heading', { name: 'Alacak yaşlandırma · Müşteri' }).waitFor();
    await page.getByRole('img', { name: 'EUR: toplam 536,00 EUR. Vadesi gelmemiş 536,00 (%100).' }).waitFor();
    await axe(page);
    await page.screenshot({ path: `${out}/ledger-1d-yaslandirma.png`, fullPage: false });
    await page.goto(BASE + '/');
    await page.getByRole('heading', { name: 'Açık alacaklar' }).waitFor();
  });

  await step('dashboard-backup-alert', async () => {
    // Eski yedek: sunucunun cevabı değiştirilir (yedek dizini e2e sunucusunda tanımlı değil;
    // dizin okuma sunucu testinde denetlenir).
    await page.route('**/api/v1/dashboard', async route => {
      const response = await route.fetch();
      const json = await response.json();
      json.backup = { state: 'stale', last_backup_at: '22.11.2026 02:30', file_name: 'dirhem-20261122-023000.dump', age_hours: 62 };
      await route.fulfill({ response, json });
    });
    await page.reload();
    const alert = page.getByRole('alert').filter({ hasText: 'Gece yedeği alınamıyor' });
    await alert.getByText('Gece yedeği alınamıyor: son yedek 22.11.2026 02:30 (62 saat önce). Geliştiriciye haber verin.').waitFor();
    const classes = await alert.getAttribute('class');
    if (!classes.includes('bg-red-50') || !classes.includes('text-red-800')) throw new Error('uyarı kırmızı değil: ' + classes);
    await page.getByRole('group', { name: 'Son yedek' }).getByText('02:30 · 62 saat önce · eski').waitFor();
    await page.screenshot({ path: `${out}/ledger-2-yedek-uyarisi.png`, fullPage: false });
    await page.unroute('**/api/v1/dashboard');
  });

  // İsteği başarısız olan kart ve arama "boş" görünmez: kırmızı hata satırı yazar.
  await step('errors-do-not-look-empty', async () => {
    const refuse = route => route.fulfill({
      status: 403, contentType: 'application/problem+json',
      body: JSON.stringify({ type: 'about:blank', title: 'Bu işlem için yetkiniz yok.', status: 403, code: 'forbidden' }),
    });
    await page.route('**/api/v1/open-items?*', refuse);
    await page.route('**/api/v1/search?*', refuse);
    await page.reload();
    const card = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Vadesi geçen alacaklar' }) });
    await card.getByRole('alert').getByText('Yüklenemedi: Bu işlem için yetkiniz yok.').waitFor();
    if (await card.getByText('Vadesi geçen alacak yok.').count()) throw new Error('yüklenemeyen kart boş liste gibi');
    const open = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Açık alacaklar' }) });
    await open.getByRole('alert').getByText('Yüklenemedi: Bu işlem için yetkiniz yok.').waitFor();
    if (await open.getByText('Açık alacak yok.').count()) throw new Error('yüklenemeyen grafik kartı boş gibi');
    const search = page.getByRole('combobox', { name: 'Genel arama' });
    await search.fill('ışık');
    await page.getByRole('listbox').getByRole('alert').getByText('Arama yapılamadı: Bu işlem için yetkiniz yok.').waitFor();
    if (await page.getByRole('listbox').getByText('Sonuç yok').count()) throw new Error('başarısız arama "sonuç yok" diyor');
    await page.screenshot({ path: `${out}/ledger-2b-hata-satirlari.png`, fullPage: false });
    await page.unroute('**/api/v1/open-items?*');
    await page.unroute('**/api/v1/search?*');
    await search.fill('');
    await page.reload();
    await page.getByRole('heading', { name: 'Vadesi geçen alacaklar' }).waitFor();
  });

  // Telefon: yönetici ve çalışan.
  const phone = await (await browser.newContext(PHONE)).newPage();
  watch(phone);
  current = phone;
  await step('dashboard-phone', async () => {
    await login(phone, 'ali', 'deneme-parola-1');
    await phone.getByRole('link', { name: /^Bu ayın cirosu/ }).getByText('500,00 EUR').waitFor();
    await phone.getByRole('link', { name: /^Bu ayın brüt kârı/ }).waitFor();
    await phone.getByRole('group', { name: 'Son yedek' }).waitFor();
    // İki sütun: ciro ve kâr yan yana.
    const a = await phone.getByRole('link', { name: /^Bu ayın cirosu/ }).boundingBox();
    const b = await phone.getByRole('link', { name: /^Bu ayın brüt kârı/ }).boundingBox();
    if (Math.abs(a.y - b.y) > 2 || b.x <= a.x) throw new Error('kutular yan yana değil');
    // Grafikler telefonda kartına sığar: 12 ayın adı tek satırda, yan yana.
    const trend = phone.locator('section').filter({ has: phone.getByRole('heading', { name: 'Son 12 ay: ciro ve brüt kâr' }) });
    const chart = await trend.getByRole('img').boundingBox();
    const box = await trend.boundingBox();
    if (chart.x < box.x || chart.x + chart.width > box.x + box.width + 1) throw new Error('grafik karttan taşıyor');
    await phone.getByRole('heading', { name: 'Açık alacaklar' }).waitFor();
    await fits(phone);
    await phone.screenshot({ path: `${out}/ledger-3-pano-telefon.png`, fullPage: true });
  });
  const employee = await (await browser.newContext(PHONE)).newPage();
  watch(employee);
  current = employee;
  await step('dashboard-employee', async () => {
    await login(employee, 'ayse', 'calisan-parola-1');
    await employee.getByRole('link', { name: /^Bu ayın cirosu/ }).getByText('500,00 EUR').waitFor();
    await employee.getByRole('link', { name: /^Bugünkü kur/ }).waitFor();
    if (await employee.getByText('Bu ayın brüt kârı').count()) throw new Error('çalışan kârı görüyor');
    // Grafikte de yalnız ciro: tek seri, gösterge yok.
    await employee.getByRole('heading', { name: 'Son 12 ay: ciro', exact: true }).waitFor();
    if (await employee.getByText(/Brüt kâr/).count()) throw new Error('çalışan grafikte kârı görüyor');
    await fits(employee);
    const status = await employee.evaluate(async m => (await fetch('/api/v1/accountant-package?month=' + m)).status, month);
    if (status !== 403) throw new Error('çalışan paketi indirebiliyor: ' + status);
    await employee.screenshot({ path: `${out}/ledger-4-pano-calisan.png`, fullPage: true });
  });
  current = page;

  await step('trial-balance', async () => {
    await page.getByRole('link', { name: 'Raporlar', exact: true }).click();
    await page.getByRole('heading', { name: 'Muhasebe' }).waitFor();
    await page.getByRole('link', { name: 'Mizan', exact: true }).click();
    await page.waitForURL('**/raporlar/trial-balance');
    // 120: 536 EUR × 50; 600: 25.000; 391: 1.800; 621 / 153: (30 + 160) × 55.
    const row = code => page.locator('tbody tr').filter({ has: page.getByRole('cell', { name: code, exact: true }) });
    await row('120').getByText('26.800,00').first().waitFor();
    await row('600').getByText('Yurt İçi Satışlar').waitFor();
    await row('391').getByText('1.800,00').first().waitFor();
    const totals = page.locator('tfoot');
    await totals.getByText('37.250,00').first().waitFor();
    // Dönem borcu = dönem alacağı = borç bakiye = alacak bakiye.
    if (await totals.getByText('37.250,00').count() !== 4) throw new Error('mizan dengesiz');
    await page.getByText('Tutarlar TL\'dir: defterdeki (yevmiye) tutarlar.', { exact: false }).waitFor();
  });
  await page.screenshot({ path: `${out}/ledger-5-mizan.png`, fullPage: true });

  await step('vat-list', async () => {
    await page.goto(BASE + '/raporlar/vat-list');
    await page.getByRole('cell', { name: 'Hesaplanan KDV · %5' }).waitFor();
    await page.getByRole('cell', { name: 'Hesaplanan KDV · %16' }).waitFor();
    await page.locator('tfoot').getByText('1.800,00').waitFor();
    await page.getByText('Ödenecek KDV: 1.800,00 TL', { exact: false }).waitFor();
  });
  await page.screenshot({ path: `${out}/ledger-6-kdv-listesi.png`, fullPage: true });

  await step('accountant-package', async () => {
    await page.getByRole('link', { name: 'Müşavir paketi' }).click();
    await page.waitForURL('**/musavir-paketi');
    await page.getByRole('heading', { name: 'İçindekiler' }).waitFor();
    await page.getByLabel('Ay', { exact: true }).fill(month);
    const contents = page.locator('ol');
    for (const title of ['Firma bazında ödemeler', 'Aylık firma durumu', 'Fatura listesi', 'KDV listesi', 'Alış ve ithalat listesi', 'Gider listesi', 'Mizan']) {
      await contents.getByRole('link', { name: title, exact: true }).waitFor();
    }
    const href = await contents.getByRole('link', { name: 'Mizan', exact: true }).getAttribute('href');
    if (!href.includes(`from=${month}-01`)) throw new Error(href);
    if (await page.getByRole('region', { name: 'Dönem kilidi önerisi' }).count()) throw new Error('öneri indirmeden önce çıktı');
    await page.screenshot({ path: `${out}/ledger-7-musavir-paketi.png`, fullPage: true });
    // Sunucu paketi vermezse nedeni yazar ve kilit önerisi çıkmaz.
    await page.route('**/api/v1/accountant-package?*', route => route.fulfill({
      status: 409, contentType: 'application/problem+json',
      body: JSON.stringify({ type: 'about:blank', title: 'Önce firma ayarlarını kaydedin.', status: 409, code: 'conflict' }),
    }));
    await page.getByRole('button', { name: 'Paketi indir (Excel)' }).click();
    await page.getByRole('alert').getByText('Paket indirilemedi: Önce firma ayarlarını kaydedin.').waitFor();
    if (await page.getByRole('region', { name: 'Dönem kilidi önerisi' }).count()) throw new Error('öneri başarısız indirmede çıktı');
    await page.unroute('**/api/v1/accountant-package?*');
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: 'Paketi indir (Excel)' }).click(),
    ]);
    if (download.suggestedFilename() !== `musavir-paketi-${month}.xlsx`) throw new Error(download.suggestedFilename());
    const file = `${out}/musavir-paketi-${month}.xlsx`;
    await download.saveAs(file);
    const head = fs.readFileSync(file).subarray(0, 2).toString();
    if (head !== 'PK') throw new Error('xlsx değil: ' + head);
  });

  await step('period-lock-suggestion', async () => {
    const box = page.getByRole('region', { name: 'Dönem kilidi önerisi' });
    await box.getByText(`Paket müşavire verildiyse ${lastText} ve öncesini kilitleyin`, { exact: false }).waitFor();
    await box.getByText('Şu an dönem kilidi yok.').waitFor();
    await page.screenshot({ path: `${out}/ledger-8-kilit-onerisi.png`, fullPage: true });
    await box.getByRole('button', { name: `${lastText} ve öncesini kilitle` }).click();
    // Ay bitmediyse (kilit tarihi bugünden sonra) kilit bugünün kayıtlarını da engeller: sorulur.
    if (lastDay > now) {
      const confirm = box.getByRole('alertdialog', { name: 'Onay' });
      await confirm.getByText('Ay henüz bitmedi', { exact: false }).waitFor();
      await confirm.getByRole('button', { name: 'Kilitle', exact: true }).click();
    }
    await page.getByText(`Dönem kilitlendi: ${lastText} ve öncesi.`).waitFor();
    await box.getByText(`Dönem ${lastText} ve öncesi için kilitli.`).waitFor();
    const lock = await page.evaluate(async () => (await (await fetch('/api/v1/settings')).json()).period_lock_date);
    const [y, m, d] = lock.split('-');
    if (`${d}.${m}.${y}` !== lastText) throw new Error('kilit: ' + lock);
    await box.getByRole('link', { name: /KDV ve dönem kilidi/ }).waitFor();
  });
  await page.screenshot({ path: `${out}/ledger-9-kilitlendi.png`, fullPage: true });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
