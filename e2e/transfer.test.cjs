// Aktarım dosyası (`/aktarim`): şablonun ve örnek dosyanın indirilmesi, dosyanın denetlenmesi.
// Örnek dosya sahte bir firmanın verisidir (server/src/transfer/sample.rs). Veri: e2e/seed.sql.
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, locale: 'tr-TR' });
  const problems = [];
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-transfer-${name}.png`, fullPage: true }); }
  };
  const XLSX = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet';

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  let sample;
  await step('downloads', async () => {
    await page.getByRole('link', { name: 'Aktarım', exact: true }).click();
    await page.waitForURL('**/aktarim');
    await page.getByRole('heading', { name: '1. Şablon' }).waitFor();
    for (const [name, file] of [['Boş şablonu indir', 'dirhem-aktarim-sablonu.xlsx'], ['Örnek dosyayı indir', 'dirhem-aktarim-ornegi.xlsx']]) {
      const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('link', { name }).click()]);
      if (download.suggestedFilename() !== file) throw new Error(`${name}: ${download.suggestedFilename()}`);
    }
    // Oturum çerezi tarayıcıda: dosya sayfanın içinden indirilir.
    const base64 = await page.evaluate(async () => {
      const reply = await fetch('/api/v1/transfer/sample');
      if (!reply.ok) throw new Error('örnek indirilemedi: ' + reply.status);
      const bytes = new Uint8Array(await reply.arrayBuffer());
      let text = '';
      for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
      return btoa(text);
    });
    sample = Buffer.from(base64, 'base64');
  });

  await step('check-sample', async () => {
    await page.getByLabel('Aktarım dosyası').setInputFiles({ name: 'ornek.xlsx', mimeType: XLSX, buffer: sample });
    await page.getByRole('heading', { name: 'Denetim' }).waitFor();
    await page.getByRole('status').getByText('Dosyada hata yok', { exact: false }).waitFor();
    await page.getByText('01.12.2026').waitFor();
    const sheets = page.getByRole('list', { name: 'Okunan sayfalar' });
    await sheets.getByText('Ürünler').waitFor();
    await sheets.getByText('5 satır').first().waitFor();
    // Denetim hiçbir şey yazmaz.
    await page.screenshot({ path: `${out}/transfer-check.png`, fullPage: true });
    const products = await page.evaluate(async () => (await (await fetch('/api/v1/products?q=KH-100')).json()));
    const list = Array.isArray(products) ? products : (products.items ?? products.products ?? []);
    if (list.some(p => p.code === 'KH-100')) throw new Error('denetim ürün yazdı');
  });

  await step('import', async () => {
    await page.getByRole('heading', { name: 'Yazılacaklar' }).waitFor();
    await page.getByRole('row', { name: /Ürünler/ }).getByRole('cell', { name: '5', exact: true }).first().waitFor();
    await page.getByText('KM-2026-00121', { exact: false }).waitFor();
    await page.getByRole('button', { name: 'Aktar…' }).click();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Aktar', exact: true }).click();
    await page.getByRole('heading', { name: 'Yazılanlar' }).waitFor();
    await page.getByRole('status').getByText('Aktarıldı', { exact: false }).waitFor();
    // Açılışlar yazıldı; Kontrol sayfasının toplamları tutuyor.
    await page.getByRole('row', { name: /Açılış: stok/ }).waitFor();
    const controls = page.getByRole('region', { name: 'Kontrol' });
    if ((await controls.getByText('✓ tutuyor').count()) !== 7) throw new Error('kontrol toplamları tutmuyor');
    await page.screenshot({ path: `${out}/transfer-imported.png`, fullPage: true });
    if (await page.getByRole('button', { name: 'Aktar…' }).count()) throw new Error('aktarımdan sonra Aktar düğmesi duruyor');
    await page.getByRole('heading', { name: 'Sonraki işler' }).waitFor();
    const products = await page.evaluate(async () => (await (await fetch('/api/v1/products?q=KH-100')).json()));
    const list = Array.isArray(products) ? products : (products.items ?? products.products ?? []);
    if (!list.some(p => p.code === 'KH-100')) throw new Error('ürün yazılmadı');
  });

  await step('statement', async () => {
    // Ekstre: geçiş öncesi faturalar ve tahsilat devrin üstünde, bakiyeye girmeden.
    const parties = await page.evaluate(async () => (await (await fetch('/api/v1/parties?q=Deniz')).json()));
    const list = Array.isArray(parties) ? parties : (parties.items ?? parties.parties ?? []);
    const party = list.find(p => p.name === 'Deniz Otel Ltd.');
    if (!party) throw new Error('cari bulunamadı');
    await page.goto(`${BASE}/vade?ekstre=${party.id}`);
    const summary = page.getByText('Geçiş öncesi: 3 hareket');
    await summary.click();
    await page.getByText('Tahsilat · TH-77', { exact: false }).waitFor();
    await page.getByText('Faturalar 1.972,00 EUR · tahsilatlar 300,00 EUR').waitFor();
    await page.screenshot({ path: `${out}/transfer-statement.png`, fullPage: true });
    await page.goto(`${BASE}/aktarim`);
    await page.getByRole('heading', { name: '1. Şablon' }).waitFor();
  });

  await step('past-purchases', async () => {
    // Geçmiş alışlar alış listesinde "eski program" rozetiyle; taslak süzgecinde görünmez.
    await page.goto(`${BASE}/alis`);
    const list = page.getByRole('list', { name: 'Alış faturaları' });
    const card = list.getByRole('listitem').filter({ hasText: 'Örnek Kağıt A.Ş.' });
    await card.getByText('eski program', { exact: true }).waitFor();
    await card.getByText('Fatura no A-4411').waitFor();
    await card.getByText('13.920,00 TRY').waitFor();
    await page.getByText('eski programdan 2 alış').waitFor();
    await page.getByLabel('Alışlarda ara').fill('ES-2026');
    await page.getByText('eski programdan 1 alış').waitFor();
    await list.getByText('Euro Supplies GmbH').waitFor();
    if (await list.getByText('Örnek Kağıt A.Ş.').count()) throw new Error('arama eski alışları süzmedi');
    await page.getByLabel('Alışlarda ara').fill('');
    await page.getByLabel('Durum').selectOption('draft');
    await page.getByText('Bu aramaya ve süzgece uyan alış yok.').waitFor();
    await page.screenshot({ path: `${out}/transfer-past-purchases.png`, fullPage: true });
    await page.goto(`${BASE}/aktarim`);
    await page.getByRole('heading', { name: '1. Şablon' }).waitFor();
  });

  await step('again', async () => {
    // Aynı dosya ikinci kez: hiçbir şey eklenmez.
    await page.getByLabel('Aktarım dosyası').setInputFiles({ name: 'ornek.xlsx', mimeType: XLSX, buffer: sample });
    await page.getByRole('heading', { name: 'Yazılacaklar' }).waitFor();
    const row = page.getByRole('row', { name: /Ürünler/ });
    const cells = await row.getByRole('cell').allTextContents();
    if (cells[1] !== '0' || cells[3] !== '5') throw new Error('ikinci yükleme: ' + cells.join(' | '));
    const stock = await page.getByRole('row', { name: /Açılış: stok/ }).getByRole('cell').allTextContents();
    if (stock[3] !== '5') throw new Error('stok açılışı yeniden yazılıyor: ' + stock.join(' | '));
  });

  await step('export', async () => {
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('link', { name: 'Tüm verimi indir' }).click(),
    ]);
    if (!/^dirhem-tum-veri-\d{4}-\d{2}-\d{2}\.xlsx$/.test(download.suggestedFilename())) throw new Error(download.suggestedFilename());
  });

  await step('marked', async () => {
    // Dönem kilidi geçiş gününden sonra: dosya hata verir; hatalar dosyada işaretlenir.
    const lock = date => page.evaluate(async d => (await fetch('/api/v1/settings/period-lock', {
      method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ lock_date: d }),
    })).status, date);
    // Kilit için firma ayarları kayıtlı olmalı.
    const saved = await page.evaluate(async () => {
      const settings = await (await fetch('/api/v1/settings')).json();
      if (!settings.legal_name) settings.legal_name = 'Deneme Ltd.';
      return (await fetch('/api/v1/settings', {
        method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(settings),
      })).status;
    });
    if (saved >= 300) throw new Error('ayarlar kaydedilmedi: ' + saved);
    const status = await lock('2026-12-05');
    if (status >= 300) throw new Error('kilit konmadı: ' + status);
    await page.getByLabel('Aktarım dosyası').setInputFiles({ name: 'ornek.xlsx', mimeType: XLSX, buffer: sample });
    await page.getByRole('heading', { name: /^Hatalar \(/ }).waitFor();
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: 'Hataları dosyada işaretle' }).click(),
    ]);
    if (download.suggestedFilename() !== 'ornek-hatalar.xlsx') throw new Error(download.suggestedFilename());
    await lock(null);
  });

  await step('not-excel', async () => {
    await page.getByLabel('Aktarım dosyası').setInputFiles({ name: 'yedek.dump', mimeType: 'application/octet-stream', buffer: Buffer.from('PGDMP') });
    await page.getByText('Dosya açılamadı', { exact: false }).waitFor();
    if (await page.getByRole('heading', { name: 'Denetim' }).count()) throw new Error('eski rapor duruyor');
    await page.screenshot({ path: `${out}/transfer.png`, fullPage: true });
  });

  if (problems.length) { failed++; console.log('FAIL console', problems.join(' | ')); }
  await browser.close();
  console.log(failed ? `${failed} adım başarısız` : 'aktarım: hepsi geçti');
  process.exit(failed ? 1 : 0);
})();
