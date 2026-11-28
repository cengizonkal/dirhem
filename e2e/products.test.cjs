// Ürünler: liste kartlarla (eldeki stokla), sağda işlem ikonları. Karta tıklanınca ürünün
// sayfası açılır (stok, partiler, kart bilgileri); düzenleme ayrı sayfada, pencere (modal) yok.
// Veri: e2e/seed.sql (100 MM DISH: 6 + 10 adet iki parti; ICSI PIPET: 3 adet).
const { chromium, exe, BASE, out } = require('./lib.cjs');

const A1 = '01900000-0000-7000-8000-0000000000a1';

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 300)); });
  };
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  watch(page);
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-urun-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/urun-${name}.png`, fullPage: true });
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı'); };
  const card = name => page.getByRole('list', { name: 'Ürünler' }).getByRole('listitem').filter({ hasText: name });
  const main = () => page.getByRole('main');

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('cards', async () => {
    await page.getByRole('navigation', { name: 'Ana menü' }).getByRole('link', { name: 'Ürünler', exact: true }).click();
    const c = card('100 MM DISH');
    await c.getByText('DSH-100 · Marka A · KDV %5 · 42,50 €').waitFor();
    await c.getByText('Stok: 16 adet', { exact: true }).waitFor();
    if (await c.getByRole('link', { name: 'Düzenle' }).getAttribute('href') !== `/urunler/${A1}/duzenle`) throw new Error('düzenle bağlantısı');
    await shot('1-liste');
  });

  // Hata: tıklanınca adres değişiyor ama kart açılmıyordu (yenileyince açılıyordu).
  await step('click-opens-overview', async () => {
    await page.getByRole('searchbox', { name: 'Ürün ara' }).fill('dish');
    await card('100 MM DISH').getByRole('link', { name: '100 MM DISH' }).click();
    await page.waitForURL(`**/urunler/${A1}`);
    await page.getByRole('heading', { name: '100 MM DISH' }).waitFor({ timeout: 5000 });
    const stock = main().getByRole('region', { name: 'Stok' });
    await stock.getByText('16 adet', { exact: true }).waitFor();
    if (await stock.getByRole('list', { name: 'Partiler' }).getByRole('listitem').count() !== 2) throw new Error('parti sayısı');
    await stock.getByText(/SKT .* · 40 gün/).waitFor();
    // "Stok durumu →" stok listesini bu ürünle açar.
    if (await stock.getByRole('link', { name: 'Stok durumu →' }).getAttribute('href') !== '/stok?ara=DSH-100') throw new Error('stok bağlantısı');
    // SKT uyarısı stok listesindeki eşiklerle (firma ayarı: 180 ve 90 gün) ve aynı sözlerle.
    const lots = stock.getByRole('list', { name: 'Partiler' }).getByRole('listitem');
    await lots.filter({ hasText: /· 40 gün/ }).getByText('SKT yakın', { exact: true }).waitFor();
    if (await lots.filter({ hasText: /· 400 gün/ }).getByText(/^SKT (yakın|yaklaşıyor|geçti)$/).count()) throw new Error('400 gün kalan partide uyarı var');
    const details = main().getByRole('region', { name: 'Kart bilgileri' });
    await details.getByText('DSH-100').waitFor();
    await details.getByText('Mal (stoklu)').waitFor();
    await page.getByRole('button', { name: /Geçmiş/ }).waitFor();
    if (await page.getByRole('textbox', { name: 'Ürün adı' }).count()) throw new Error('özette form var');
    await noDialog();
    await shot('2-ozet');
  });

  await step('edit-page', async () => {
    await main().getByRole('link', { name: 'Düzenle' }).first().click();
    await page.waitForURL(`**/urunler/${A1}/duzenle`);
    await page.getByRole('heading', { name: 'Ürünü düzenle' }).waitFor();
    if (await page.getByRole('textbox', { name: 'Ürün adı' }).inputValue() !== '100 MM DISH') throw new Error('ad');
    await noDialog();
    await page.getByRole('textbox', { name: /Kritik stok/ }).fill('20');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Ürün kaydedildi: 100 MM DISH · Marka A · DSH-100').waitFor();
    await page.waitForURL(`**/urunler/${A1}`);
    await main().getByText('Kritik stok (20 adet) altında').waitFor();
    // Vazgeç ürünün sayfasına döner.
    await main().getByRole('link', { name: 'Düzenle' }).first().click();
    await page.getByRole('button', { name: 'Vazgeç' }).click();
    await page.waitForURL(`**/urunler/${A1}`);
  });

  await step('back-to-list-keeps-search', async () => {
    await page.getByRole('link', { name: '← Ürünler' }).click();
    await page.waitForURL(/\/urunler$/);
    if (await page.getByRole('searchbox', { name: 'Ürün ara' }).inputValue() !== 'dish') throw new Error('arama kayboldu');
    await card('100 MM DISH').getByText('Stok: 16 adet · kritik stok altında').waitFor();
    // Kartın boş yerine tıklamak da açar.
    await card('100 MM DISH').getByText('Stok: 16 adet').click({ force: true });
    await page.waitForURL(`**/urunler/${A1}`);
  });

  await step('new-product', async () => {
    await page.goto(BASE + '/urunler');
    await page.getByRole('button', { name: 'Yeni ürün' }).click();
    await page.waitForURL('**/urunler/yeni');
    await page.getByRole('heading', { name: 'Yeni ürün' }).waitFor();
    const focused = await page.evaluate(() => document.activeElement?.closest('label')?.innerText || '');
    if (!focused.startsWith('Stok kodu')) throw new Error('odak stok kodunda değil: ' + focused);
    await noDialog();
    // KDV oranı kartlarda en çok kullanılan oranla gelir.
    const vat = page.getByLabel('KDV oranı');
    for (let i = 0; i < 50 && await vat.inputValue() === ''; i++) await page.waitForTimeout(100);
    if (await vat.inputValue() === '') throw new Error('KDV oranı boş geldi');
    // Boş kayıt: stok kodu ve ad birlikte söylenir.
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('2 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    await page.getByText('Stok kodunu yazın.').waitFor();
    await page.getByText('Ürün adını yazın.').waitFor();
    await page.getByRole('textbox', { name: 'Stok kodu' }).fill('YNI-1');
    await page.getByRole('textbox', { name: 'Ürün adı' }).fill('Yeni Pipet');
    await page.getByLabel('KDV oranı').selectOption({ index: 1 });
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Ürün eklendi: Yeni Pipet · YNI-1').waitFor();
    await page.waitForURL(/\/urunler\/[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: 'Yeni Pipet' }).waitFor();
    await main().getByText('Elde stok yok.').waitFor();
  });

  // Ürün stoğa alış faturasıyla girer: listedeki "Alış faturası gir" yeni alış faturasını açar,
  // ürünün sayfasındaki "Alış faturası gir" ürünü kalem olarak (karttaki KDV'yle) getirir.
  await step('add-via-purchase', async () => {
    await page.goto(BASE + '/urunler');
    await page.getByRole('link', { name: 'Alış faturası gir' }).click();
    await page.waitForURL('**/alis/yeni');
    await page.getByRole('heading', { name: 'Yeni alış' }).waitFor();
    await page.goto(BASE + `/urunler/${A1}`);
    await page.getByRole('link', { name: 'Alış faturası gir' }).click();
    await page.waitForURL(`**/alis/yeni?urun=${A1}`);
    await main().getByText('1. 100 MM DISH · Marka A · DSH-100').waitFor();
    if (await main().getByLabel('KDV', { exact: true }).inputValue() !== '5') throw new Error('KDV karttan gelmedi');
    await noDialog();
    await shot('3-alis-kisayol');
  });

  await step('search-switches-product', async () => {
    await page.goto(BASE + `/urunler/${A1}`);
    await page.getByRole('heading', { name: '100 MM DISH' }).waitFor();
    const box = page.getByPlaceholder('Ara ( / )');
    await box.fill('PIP-1');
    await page.getByRole('option', { name: /ICSI PIPET/ }).waitFor();
    await box.press('Enter');
    await page.getByRole('heading', { name: 'ICSI PIPET' }).waitFor();
    // Tek parti: toplam ve parti aynı adet.
    await main().getByRole('region', { name: 'Stok' }).getByText('3 adet', { exact: true }).first().waitFor();
  });

  // Ürün sayfası ve stok listesi SKT uyarısında aynı eşikleri (firma ayarı) kullanır.
  await step('expiry-thresholds-from-settings', async () => {
    const setThresholds = days => page.evaluate(async days => {
      const r = await fetch('/api/v1/settings', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ legal_name: 'Firma', tax_office: null, tax_no: null, address: null, phone: null, rate_kind: 'buying', rate_date_rule: 'same_day', expiry_warn_days: days, invoice_max_lines: 15 }) });
      if (!r.ok) throw new Error('ayar: ' + r.status + ' ' + await r.text());
    }, days);
    const badges = async text => main().getByText(text, { exact: true }).count();
    const expect = async (where, near, approaching) => {
      const found = [await badges('SKT yakın'), await badges('SKT yaklaşıyor')];
      if (found[0] !== near || found[1] !== approaching) throw new Error(`${where}: ${found} (beklenen ${near},${approaching})`);
    };
    // Varsayılan eşikler 180 ve 90 gün: yalnızca 40 gün kalan parti "SKT yakın".
    await page.goto(BASE + '/stok');
    await page.getByRole('cell', { name: /100 MM DISH/ }).waitFor();
    await main().getByText('SKT yakın', { exact: true }).first().waitFor();
    // /stok?ara= arama dolu açılır; ürünün adı ürünün sayfasını açar.
    await page.goto(BASE + '/stok?ara=DSH-100');
    if (await page.getByRole('searchbox', { name: 'Stokta ara' }).inputValue() !== 'DSH-100') throw new Error('arama dolmadı');
    await page.getByRole('link', { name: /100 MM DISH/ }).click();
    await page.waitForURL(`**/urunler/${A1}`);
    await page.goto(BASE + '/stok');
    await page.getByRole('cell', { name: /100 MM DISH/ }).waitFor();
    await expect('stok (180, 90)', 1, 0);
    // Eşikler 450 ve 250 gün olunca iki sayfa da aynı partileri işaretler.
    await setThresholds([450, 250]);
    await page.reload();
    await main().getByText('SKT yaklaşıyor', { exact: true }).first().waitFor();
    await expect('stok (450, 250)', 3, 1);
    await page.goto(BASE + `/urunler/${A1}`);
    await main().getByRole('region', { name: 'Stok' }).getByText('SKT yaklaşıyor', { exact: true }).waitFor();
    await expect('ürün sayfası (450, 250)', 1, 1);
    await setThresholds([180, 90]);
    await page.reload();
    await main().getByRole('region', { name: 'Stok' }).getByText('SKT yakın', { exact: true }).waitFor();
    await expect('ürün sayfası (180, 90)', 1, 0);
  });

  await step('list-empty-states', async () => {
    // Arama her şeyi gizlerse liste bunu söyler ve süzgeci temizletir.
    await page.goto(BASE + '/urunler');
    await page.getByRole('searchbox', { name: 'Ürün ara' }).fill('boyle-bir-urun-yok');
    await page.getByText('"boyle-bir-urun-yok" için ürün bulunamadı.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await card('100 MM DISH').waitFor();
    if (await page.getByRole('searchbox', { name: 'Ürün ara' }).inputValue() !== '') throw new Error('arama temizlenmedi');
  });

  await step('mobile', async () => {
    const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 })).newPage();
    watch(phone);
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ali');
    await phone.fill('input[name=password]', 'deneme-parola-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Çıkış' }).waitFor();
    await phone.goto(BASE + '/urunler');
    await phone.getByRole('list', { name: 'Ürünler' }).waitFor();
    await phone.waitForLoadState('networkidle');
    await phone.screenshot({ path: `${out}/urun-3-mobil-liste.png`, fullPage: true });
    await phone.getByRole('link', { name: '100 MM DISH' }).tap();
    await phone.waitForURL(`**/urunler/${A1}`);
    await phone.getByRole('region', { name: 'Stok' }).waitFor();
    await phone.waitForLoadState('networkidle');
    await phone.screenshot({ path: `${out}/urun-4-mobil-ozet.png`, fullPage: true });
    for (const url of ['/urunler', `/urunler/${A1}`, `/urunler/${A1}/duzenle`]) {
      await phone.goto(BASE + url);
      await phone.waitForLoadState('networkidle');
      const extra = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (extra > 1) throw new Error(`${url} ${extra} px taşıyor`);
    }
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
