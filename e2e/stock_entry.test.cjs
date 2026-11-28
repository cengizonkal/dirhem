// Stok girişi: "Stok durumu"ndaki "Stok ekle" girişin yollarını gösteren sayfayı açar (alış
// faturası, üretim, faturasız giriş). Faturasız giriş tek satırlık bir sayım olarak kesinleşir:
// mal yeni bir parti olur, kayıt "Sayım"da görünür.
// Veri: e2e/seed.sql (ICSI PIPET: SKT takipli, stokta 3 adet; EUR kuru 50).
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-stock-entry-${name}.png`, fullPage: true }); }
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Yardım', exact: true }).waitFor();

  const form = page.getByRole('region', { name: 'Faturasız stok girişi' });

  await step('stok-ekle-yollari', async () => {
    await page.goto(BASE + '/stok');
    await page.getByRole('link', { name: 'Stok ekle' }).click();
    await page.waitForURL('**/stok/giris');
    await page.getByRole('heading', { name: 'Stok girişi', level: 1 }).waitFor();
    // Üç yol: alış faturası, üretim, faturasız giriş.
    if (await page.getByRole('link', { name: 'Alış faturası gir' }).getAttribute('href') !== '/alis/yeni') throw new Error('alış bağlantısı');
    if (await page.getByRole('link', { name: 'Üretim girişi' }).getAttribute('href') !== '/uretim/yeni') throw new Error('üretim bağlantısı');
    await form.waitFor();
  });

  const pick = async text => {
    await form.getByRole('searchbox', { name: 'Ürün ekle' }).fill(text);
    await form.getByRole('searchbox', { name: 'Ürün ekle' }).press('Enter');
  };
  const add = () => form.getByRole('button', { name: 'Stoğa ekle' });

  await step('eksik-alanlar-kaydedilmez', async () => {
    // Boş form: bütün eksikler birden, kendi alanlarının altında; onay sorulmaz.
    await add().click();
    await form.getByText('3 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    await form.getByText('Ürünü seçin.').waitFor();
    await form.getByText('Adedi yazın. Örnek: 30').waitFor();
    await form.getByText('Birim maliyeti yazın. Örnek: 12,50').waitFor();
    if (await page.getByRole('alertdialog').count()) throw new Error('hatalı formda onay soruldu');
    if (await form.getByRole('searchbox', { name: 'Ürün ekle' }).getAttribute('aria-invalid') !== 'true') throw new Error('ürün seçici işaretli değil');
    await pick('PIP');
    await form.getByText('ICSI PIPET · PIP-1').waitFor();
    await form.getByLabel('Adet').fill('7');
    await form.getByLabel('Birim maliyet').fill('4,50');
    // Öteki para birimindeki karşılığı giriş gününün kuruyla görünür.
    await form.getByText('≈ 225,00 TL · 1 EUR = 50,0000 TL').waitFor();
    // SKT takipli üründe SKT zorunlu: onaydan önce söylenir.
    await add().click();
    await form.getByText("Bu üründe SKT takip ediliyor; SKT'yi yazın.").waitFor();
    if (await page.getByRole('alertdialog').count()) throw new Error('SKT yokken onay soruldu');
    if (!page.url().endsWith('/stok/giris')) throw new Error('sayfadan çıkıldı');
  });
  await page.screenshot({ path: `${out}/stock-entry-1-form.png`, fullPage: true });

  await step('vazgec-kaydetmez', async () => {
    await form.getByLabel('SKT').fill('2028-06-30');
    await add().click();
    // Onay sorusu yazılanı geri okur.
    await form.getByText('7 adet ICSI PIPET stoğa eklenecek.').waitFor();
    await form.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Vazgeç' }).click();
    await add().waitFor();
    const lots = await page.evaluate(async () => (await (await fetch('/api/v1/stock?q=PIP-1')).json()).length);
    if (lots !== 1) throw new Error('vazgeçince parti açıldı: ' + lots);
  });

  await step('faturasiz-giris', async () => {
    await form.getByLabel('Not').fill('raf arkasında bulundu');
    await add().click();
    await form.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Stoğa ekle' }).click();
    await page.getByText('Stoğa eklendi: 7 adet · ICSI PIPET').waitFor();
    await page.waitForURL('**/stok');
    // Yeni parti: 7 adet, SKT 30.06.2028, tahmini maliyet; ürün toplamı 3 + 7.
    const lots = await page.evaluate(async () => (await (await fetch('/api/v1/stock?q=PIP-1')).json()));
    const added = lots.find(l => l.quantity === 7);
    if (!added || added.expiry_date !== '2028-06-30') throw new Error('parti: ' + JSON.stringify(lots.map(l => [l.quantity, l.expiry_date])));
    if (!added.cost || !added.cost.estimated) throw new Error('maliyet tahmini işaretli değil: ' + JSON.stringify(added.cost));
    if (lots.reduce((sum, l) => sum + l.quantity, 0) !== 10) throw new Error('toplam 10 değil');
    await page.getByRole('cell', { name: '30.06.2028' }).waitFor();
  });
  await page.screenshot({ path: `${out}/stock-entry-2-stok.png`, fullPage: true });

  await step('sayimda-gorunur', async () => {
    // Kayıt tek satırlık, kesinleşmiş bir sayımdır; yarım taslak kalmaz.
    const counts = await page.evaluate(async () => (await (await fetch('/api/v1/stock-counts')).json()));
    if (counts.length !== 1) throw new Error('sayım sayısı ' + counts.length);
    if (counts[0].status !== 'posted' || counts[0].line_count !== 1) throw new Error(JSON.stringify(counts[0]));
  });

  await step('hizmet-secilmez', async () => {
    const product = await page.evaluate(async () => {
      const lookups = await (await fetch('/api/v1/lookups')).json();
      const id = crypto.randomUUID();
      const reply = await fetch('/api/v1/products/' + id, { method: 'PUT', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ code: 'HZM-1', name: 'Kurulum hizmeti', brand: null, kind: 'service', category: null,
          tax_rate_id: lookups.tax_rates[0].id, default_currency: 'EUR', list_price: null, expiry_tracked: false,
          units_per_box: null, reorder_level: null, is_active: true }) });
      return reply.status;
    });
    if (product >= 300) throw new Error('hizmet kartı açılamadı: ' + product);
    await page.goto(BASE + '/stok/giris');
    await pick('HZM');
    await form.getByText('Hizmet stok tutmaz; stoklu bir ürün seçin.').waitFor();
  });

  // Telefon: sayfa ve onay satırı ekrana sığar.
  const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  phone.on('pageerror', e => problems.push('pageerror (telefon): ' + e.message));
  await step('telefon', async () => {
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ali');
    await phone.fill('input[name=password]', 'deneme-parola-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Yardım', exact: true }).waitFor();
    await phone.goto(BASE + '/stok/giris');
    const box = phone.getByRole('region', { name: 'Faturasız stok girişi' });
    await box.getByRole('searchbox', { name: 'Ürün ekle' }).fill('PIP');
    await box.getByRole('searchbox', { name: 'Ürün ekle' }).press('Enter');
    await box.getByText('ICSI PIPET · PIP-1').waitFor();
    await box.getByLabel('SKT').fill('2028-06-30');
    await box.getByLabel('Adet').fill('2');
    await box.getByLabel('Birim maliyet').fill('4,50');
    await box.getByRole('button', { name: 'Stoğa ekle' }).click();
    await box.getByRole('alertdialog', { name: 'Onay' }).waitFor();
    const extra = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (extra > 1) throw new Error(`sayfa ${extra} px taşıyor`);
  });
  await phone.screenshot({ path: `${out}/stock-entry-3-telefon.png`, fullPage: true });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
