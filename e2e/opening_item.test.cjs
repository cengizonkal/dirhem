// Açılış kalemi: geçişte devralınan açık borç kendi sayfasında kontrol edilir, düzeltilir, silinir.
// Senaryo (ofisin sorusu): tedarikçinin üç açılış borcundan biri "TRY" yazılmış ama EUR. Cari
// sayfasındaki "Son işlemler"den kalem açılır, para birimi düzeltilir; bakiye EUR hesabına
// geçer. Ödeme ekranı açık tutarların toplamını para birimi başına gösterir. Hesap kutusundaki
// açık tutar, onu oluşturan belgelerin listesini açar. Yanlış kalem onayla silinir.
// Veri: API ile bir tedarikçi ve bugünün tarihiyle (kur 50) üç açılış borcu.
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 300)); });
  };
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  watch(page);
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-acilis-kalemi-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/acilis-kalemi-${name}.png`, fullPage: true });
  const main = () => page.getByRole('main');
  const account = () => main().getByRole('region', { name: 'Hesap özeti' });
  const recent = () => main().getByRole('region', { name: 'Son işlemler' });

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  const ids = await page.evaluate(async () => {
    const send = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
      if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text());
      return r.json();
    };
    const id = () => crypto.randomUUID();
    const today = new Date().toLocaleDateString('sv-SE');
    const supplier = (await send('PUT', '/api/v1/parties/' + id(), { name: 'Elden Tedarik', is_customer: false, is_supplier: true, tax_office: null, tax_no: null, address: null, phone: null, email: null, default_currency: 'EUR', payment_term_days: 30, default_discount_percent: '0', credit_limits: [], supplier_origin: null, supplier_payment_terms: null, iban: null, swift: null, notes: null, is_active: true })).id;
    const item = (doc_no, currency, amount) => ({ id: id(), party_id: supplier, direction: 'payable', doc_no, doc_date: today, due_date: today, currency, amount });
    const items = [item('AK-1', 'TRY', '510.40'), item('AK-2', 'TRY', '300'), item('AK-3', 'EUR', '100')];
    await send('POST', '/api/v1/opening/items', { id: id(), as_of: today, items });
    return { supplier, wrong: items[0].id, lira: items[1].id };
  });
  const partyUrl = `/cariler/${ids.supplier}`;

  // Cari sayfası: açılış kalemleri bağlantıdır; hesap kutusundaki açık tutar da.
  await step('recent-links-to-the-item', async () => {
    await page.goto(BASE + partyUrl);
    await account().getByText('810,40 TRY').waitFor();
    await account().getByText('100,00 EUR').waitFor();
    const link = recent().getByRole('link', { name: /Açılış kalemi AK-1/ });
    if (await link.getAttribute('href') !== `/acilis-kalemi/${ids.wrong}`) throw new Error('kalem bağlantısı');
    await shot('1-cari-once');
    await link.click();
    await page.waitForURL(`**/acilis-kalemi/${ids.wrong}`);
    await page.getByRole('heading', { name: 'Açılış kalemi AK-1' }).waitFor();
    const summary = main().getByRole('region', { name: 'Kalemin özeti' });
    await summary.getByText('Borcumuz').waitFor();
    await summary.getByText('510,40 TRY').waitFor();
    await summary.getByRole('link', { name: 'Elden Tedarik' }).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı');
    await shot('2-kalem');
  });

  // Düzeltme: para birimi EUR olur; kaydedince carinin sayfası açılır ve bakiye yer değiştirir.
  await step('currency-is-corrected', async () => {
    // Hatalı tutar alanın altında yazar.
    await page.getByLabel('Tutar').fill('0');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Tutar sıfırdan büyük, en çok iki ondalık olmalı.').waitFor();
    await page.getByLabel('Tutar').fill('510,40');
    await page.getByLabel('Para birimi').selectOption('EUR');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL('**' + partyUrl);
    await page.getByText('Açılış kalemi kaydedildi: AK-1 · 510,40 EUR').waitFor();
    await account().getByText('610,40 EUR').waitFor();
    await account().getByText('300,00 TRY').waitFor();
    // Eski TL satırı ve geri alma satırı görünmez: üç kalem, üç satır.
    if (await recent().getByRole('listitem').count() !== 3) throw new Error('son işlem sayısı');
    await recent().getByText('−510,40 EUR').waitFor();
    await shot('3-cari-sonra');
  });

  // Ödeme ekranı: açık tutarların ve yazılan tutarların toplamı, para birimi başına.
  await step('payment-page-totals', async () => {
    await main().getByRole('link', { name: 'Ödeme gir' }).click();
    await page.getByRole('heading', { name: 'Kapatılacak belgeler' }).waitFor();
    const foot = main().locator('tfoot');
    const eur = foot.getByRole('row', { name: /Toplam açık · EUR/ });
    const lira = foot.getByRole('row', { name: /Toplam açık · TRY/ });
    // Geniş ekranda toplam "Açık tutar" sütunundadır (telefondaki kopyası gizlidir).
    await eur.getByRole('cell', { name: '610,40 EUR', exact: true }).waitFor();
    await lira.getByRole('cell', { name: '300,00 TRY', exact: true }).waitFor();
    await page.getByRole('textbox', { name: 'AK-3 kapatılan' }).fill('40');
    await page.getByRole('textbox', { name: 'AK-1 kapatılan' }).fill('10,40');
    await eur.getByRole('cell', { name: '50,40 EUR', exact: true }).waitFor();
    // Açılış kalemi bu listeden de açılır.
    const link = main().getByRole('link', { name: 'AK-1 (açılış)' });
    if (await link.getAttribute('href') !== `/acilis-kalemi/${ids.wrong}`) throw new Error('ödeme ekranı bağlantısı');
    await shot('4-odeme-toplam');
  });

  // Hesap kutusundaki açık tutar açık belgeleri açar; kalem oradan da açılır.
  await step('open-amount-opens-the-list', async () => {
    await page.goto(BASE + partyUrl);
    await account().getByRole('link', { name: /Açık borcumuz 300,00 TRY/ }).click();
    await page.waitForURL(`**/vade?ekstre=${ids.supplier}&tur=acik`);
    const section = main().getByRole('region', { name: 'Ödenecek alış faturaları · TRY' });
    await section.getByRole('link', { name: 'AK-2' }).click();
    await page.waitForURL(`**/acilis-kalemi/${ids.lira}`);
    await page.getByRole('heading', { name: 'Açılış kalemi AK-2' }).waitFor();
    // Yardım bu sayfanın kendi konusunu açar.
    await page.getByRole('button', { name: 'Yardım', exact: true }).click();
    await page.getByText('Bu sayfa geçiş gününde devralınan bir açık alacağı ya da borcu gösterir.').waitFor();
    await page.keyboard.press('Escape');
    // Geçmiş: düzeltme kayıtlıdır.
    await page.goto(BASE + `/acilis-kalemi/${ids.wrong}`);
    await page.getByRole('button', { name: /Geçmiş/ }).click();
    await page.getByText(/Açılış kalemi düzeltildi: AK-1 · Elden Tedarik · 510,40 TRY → 510,40 EUR/).waitFor();
  });

  // Silme: onay penceresi sorar; vazgeçince kalem durur, onaylayınca TL hesabı kapanır.
  await step('item-is-removed-after-confirmation', async () => {
    await page.goto(BASE + `/acilis-kalemi/${ids.lira}`);
    await page.getByRole('button', { name: 'Kalemi sil' }).click();
    const dialog = page.getByRole('alertdialog');
    await dialog.getByText(/"AK-2 · 300,00 TRY" açılış kalemi silinsin mi\?/).waitFor();
    await dialog.getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByRole('heading', { name: 'Açılış kalemi AK-2' }).waitFor();
    await page.getByRole('button', { name: 'Kalemi sil' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Sil', exact: true }).click();
    await page.waitForURL('**' + partyUrl);
    await page.getByText('Açılış kalemi silindi: AK-2 · 300,00 TRY').waitFor();
    await account().getByText('610,40 EUR').waitFor();
    if (await account().getByText('TRY hesabı').count()) throw new Error('TL hesabı hâlâ görünüyor');
    if (await recent().getByRole('listitem').count() !== 2) throw new Error('son işlem sayısı');
    // Ekstrede de yalnız EUR bölümü kalır.
    await recent().getByRole('link', { name: 'Tüm hareketler →' }).click();
    await main().getByRole('region', { name: 'EUR ekstresi' }).waitFor();
    if (await main().getByRole('region', { name: 'TRY ekstresi' }).count()) throw new Error('TL ekstresi hâlâ görünüyor');
    await shot('5-ekstre');
    // Silinen kalemin sayfası yok.
    await page.goto(BASE + `/acilis-kalemi/${ids.lira}`);
    await page.getByRole('alert').waitFor();
  });

  // Telefon: sayfa 390 px'e sığar.
  await step('fits-the-phone', async () => {
    const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, storageState: await context.storageState() })).newPage();
    watch(phone);
    for (const url of [`/acilis-kalemi/${ids.wrong}`, `/odemeler/yeni?cari=${ids.supplier}`]) {
      await phone.goto(BASE + url);
      await phone.waitForLoadState('networkidle');
      const extra = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (extra > 1) throw new Error(`${url} ${extra} px taşıyor`);
    }
    await phone.getByText('Toplam açık · EUR').waitFor();
    await phone.screenshot({ path: `${out}/acilis-kalemi-6-mobil-odeme.png`, fullPage: true });
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
