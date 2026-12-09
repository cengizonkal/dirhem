// Cariler: liste kartlarla, sağda işlem ikonları. Karta tıklanınca carinin sayfası açılır:
// bakiye, borç/alacak, son işlemler, son tahsilat, portföydeki çek, kart bilgileri. Düzenleme
// ayrı sayfada; hiçbir yerde pencere (modal) yok.
// Veri: e2e/seed.sql (Işık Tüp Bebek Merkezi: müşteri, EUR, 60 gün) + API ile bir havale ve
// bir çek tahsilatı (eşleşmesiz: avans).
const { chromium, exe, BASE, out } = require('./lib.cjs');

const C1 = '01900000-0000-7000-8000-0000000000c1';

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
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-cari-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/cari-${name}.png`, fullPage: true });
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı'); };
  const card = name => page.getByRole('list', { name: 'Cariler' }).getByRole('listitem').filter({ hasText: name });
  const href = async locator => locator.getAttribute('href');
  const main = () => page.getByRole('main');

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('seed-payments', async () => {
    await page.evaluate(async c1 => {
      const call = async (method, url, data) => {
        const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(data) });
        if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text());
      };
      const today = new Date().toLocaleDateString('sv-SE');
      const account = crypto.randomUUID();
      await call('PUT', '/api/v1/money-accounts/' + account, { kind: 'bank', name: 'Banka EUR', currency: 'EUR', iban: null, is_active: true });
      const base = { direction: 'in', party_id: c1, payment_date: today, currency: 'EUR', conversion_rate: null, import_file_id: null, notes: null, allocations: [] };
      for (const body of [
        { ...base, method: 'transfer', money_account_id: account, cheque: null, amount: '250' },
        { ...base, method: 'cheque', money_account_id: null, amount: '40',
          cheque: { cheque_no: 'CHK-77', bank_name: 'Akbank', drawer: null, due_date: today } },
      ]) {
        const id = crypto.randomUUID();
        await call('PUT', '/api/v1/payments/' + id, body);
        await call('POST', `/api/v1/payments/${id}/post`, {});
      }
    }, C1);
  });

  await step('cards-and-icons', async () => {
    await page.getByRole('navigation', { name: 'Ana menü' }).getByRole('link', { name: 'Cariler', exact: true }).click();
    const c = card('Işık Tüp Bebek Merkezi');
    await c.waitFor();
    await c.getByText('EUR · 60 gün vade').waitFor();
    // Kartta bakiye: eşleşmemiş 250 havale + 40 çek, avans.
    const balance = c.getByLabel('Bakiye');
    await balance.getByText('290,00 EUR').waitFor();
    await balance.getByText('biz borçluyuz').waitFor();
    if (await href(c.getByRole('link', { name: 'Ekstre' })) !== `/vade?ekstre=${C1}`) throw new Error('ekstre bağlantısı');
    if (await href(c.getByRole('link', { name: 'Tahsilat gir' })) !== `/tahsilat/yeni?cari=${C1}`) throw new Error('tahsilat bağlantısı');
    if (await c.getByRole('link', { name: 'Ödeme gir' }).count()) throw new Error('müşteride ödeme ikonu');
    if (await href(c.getByRole('link', { name: 'Düzenle' })) !== `/cariler/${C1}/duzenle`) throw new Error('düzenle bağlantısı');
    await shot('1-liste');
  });

  // Bakiye süzgeci: avans verdiği için Işık "biz borçluyuz"da var, "bize borçlu"da yok.
  // "En eski borç" sırası açık faturası olmayanı da gösterir (sonda).
  await step('balance-filter', async () => {
    const filter = page.getByRole('combobox', { name: 'Bakiye' });
    const order = page.getByRole('combobox', { name: 'Sıra' });
    const list = page.getByRole('list', { name: 'Cariler' });
    await filter.selectOption({ label: 'Biz borçluyuz' });
    await card('Işık Tüp Bebek Merkezi').waitFor();
    await order.selectOption({ label: 'En eski borç' });
    await card('Işık Tüp Bebek Merkezi').waitFor();
    await filter.selectOption({ label: 'Bize borçlu' });
    await main().getByText('Bize borçlu cari yok.').waitFor();
    if (await list.count()) throw new Error('süzgeç boş listeyi göstermedi');
    await filter.selectOption({ label: 'Tümü' });
    await order.selectOption({ label: 'Unvan' });
    await card('Işık Tüp Bebek Merkezi').waitFor();
  });

  // Hata: tıklanınca adres değişiyor ama kart açılmıyordu (yenileyince açılıyordu).
  await step('click-opens-overview', async () => {
    await page.getByRole('searchbox', { name: 'Cari ara' }).fill('ışık');
    await card('Işık Tüp Bebek Merkezi').getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).click();
    await page.waitForURL(`**/cariler/${C1}`);
    await page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }).waitFor({ timeout: 5000 });
    const account = main().getByRole('region', { name: 'Hesap özeti' });
    await account.getByText('EUR hesabı').waitFor();
    await account.getByText('290,00 EUR').waitFor();
    await account.getByText('Biz cariye borçluyuz').waitFor();
    // Eşlenmemiş tahsilatlar avans olarak yazar; bakiyenin açık tutardan farkını açıklar.
    await account.getByText('Carinin avansı').waitFor();
    await account.getByText(/avans kadar farklıdır/).waitFor();
    await main().getByText(/^Eşlenmemiş avans:/).first().waitFor();
    // Fatura ve teklif bu müşteriyle başlar.
    if (await href(main().getByRole('link', { name: 'Fatura kes' })) !== `/satis/yeni?cari=${C1}`) throw new Error('fatura kes bağlantısı');
    if (await href(main().getByRole('link', { name: 'Teklif ver' })) !== `/teklifler/yeni?cari=${C1}`) throw new Error('teklif ver bağlantısı');
    await main().getByText(/Son tahsilat: .*40,00 EUR · Çek/).waitFor();
    await main().getByText('1 adet · 40,00 EUR').waitFor();
    const recent = main().getByRole('region', { name: 'Son işlemler' });
    if (await recent.getByRole('listitem').count() !== 2) throw new Error('son işlem sayısı');
    if (await href(recent.getByRole('link', { name: 'Tüm hareketler →' })) !== `/vade?ekstre=${C1}`) throw new Error('tüm hareketler');
    const details = main().getByRole('region', { name: 'Kart bilgileri' });
    await details.getByText('60 gün').waitFor();
    await main().getByRole('link', { name: 'Eski faturalar' }).waitFor();
    await page.getByRole('button', { name: /Anlaşmalı fiyatlar/ }).waitFor();
    await page.getByRole('button', { name: /Geçmiş/ }).waitFor();
    // Özet sayfasında form yok.
    if (await page.getByRole('textbox', { name: 'Unvan' }).count()) throw new Error('özette form var');
    await noDialog();
    await shot('2-ozet');
  });

  // Ekstre bağlantısı carinin ekstresini açar: sekme "Cari ekstresi", cari seçili.
  const activeTab = async name => {
    await main().locator('button[aria-current=page]', { hasText: name }).waitFor({ timeout: 5000 });
  };
  const statementOf = async (id, name) => {
    await page.waitForURL(`**/vade?ekstre=${id}`);
    await activeTab('Cari ekstresi');
    await main().getByText(`Devir (${name})`).waitFor({ timeout: 5000 });
    await main().getByRole('link', { name: 'PDF olarak aç' }).waitFor();
  };
  await step('statement-link-click', async () => {
    await main().getByRole('region', { name: 'Son işlemler' }).getByRole('link', { name: 'Tüm hareketler →' }).click();
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    await shot('2b-ekstre');
    await page.goBack();
    await page.waitForURL(`**/cariler/${C1}`);
  });

  await step('edit-page', async () => {
    await main().getByRole('link', { name: 'Düzenle' }).first().click();
    await page.waitForURL(`**/cariler/${C1}/duzenle`);
    await page.getByRole('heading', { name: 'Cariyi düzenle' }).waitFor();
    const name = page.getByRole('textbox', { name: 'Unvan' });
    if (await name.inputValue() !== 'Işık Tüp Bebek Merkezi') throw new Error('unvan: ' + await name.inputValue());
    await noDialog();
    await page.getByRole('textbox', { name: 'Telefon' }).fill('0533 111 22 33');
    await shot('3-duzenle');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Cari kaydedildi: Işık Tüp Bebek Merkezi').waitFor();
    await page.waitForURL(`**/cariler/${C1}`);
    await main().getByRole('region', { name: 'Kart bilgileri' }).getByText('0533 111 22 33').waitFor();
    if (!/^tel:\+?9?0?5331112233$/.test(await href(main().getByRole('link', { name: 'Ara: 0533 111 22 33' })))) throw new Error('tel bağlantısı');
  });

  await step('back-to-list-keeps-search', async () => {
    await page.getByRole('link', { name: '← Cariler' }).click();
    await page.waitForURL(/\/cariler$/);
    if (await page.getByRole('searchbox', { name: 'Cari ara' }).inputValue() !== 'ışık') throw new Error('arama kayboldu');
    await card('Işık Tüp Bebek Merkezi').getByText('0533 111 22 33').waitFor();
    await card('Işık Tüp Bebek Merkezi').getByText('EUR · 60 gün vade').waitFor();
  });

  await step('card-body-click-and-cancel', async () => {
    // Kartın boş yerine tıklamak da açar (ad bağlantısı kartı kaplar).
    // (Metnin üstünü bağlantı kaplar; Playwright'ın denetimi bunu engel sayar, tıklama o noktaya.)
    await card('Işık Tüp Bebek Merkezi').getByText('60 gün vade').click({ force: true });
    await page.waitForURL(`**/cariler/${C1}`);
    await page.getByRole('link', { name: '← Cariler' }).click();
    await card('Işık Tüp Bebek Merkezi').getByRole('link', { name: 'Düzenle' }).click();
    await page.waitForURL(`**/cariler/${C1}/duzenle`);
    await page.getByRole('textbox', { name: 'Unvan' }).waitFor();
    // Vazgeç carinin sayfasına döner.
    await page.getByRole('button', { name: 'Vazgeç' }).click();
    await page.waitForURL(`**/cariler/${C1}`);
    await page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
  });

  let supplierId = null;
  await step('new-party', async () => {
    await page.goto(BASE + '/cariler');
    await page.getByRole('searchbox', { name: 'Cari ara' }).fill('');
    await page.getByRole('button', { name: 'Yeni cari' }).click();
    await page.waitForURL('**/cariler/yeni');
    await page.getByRole('heading', { name: 'Yeni cari' }).waitFor();
    const focused = await page.evaluate(() => document.activeElement?.closest('label')?.innerText || '');
    if (!focused.startsWith('Unvan')) throw new Error('odak unvanda değil: ' + focused);
    await noDialog();
    await page.getByRole('textbox', { name: 'Unvan' }).fill('Deniz Laboratuvar Ltd.');
    await page.getByRole('checkbox', { name: 'Müşteri' }).uncheck();
    await page.getByRole('checkbox', { name: 'Tedarikçi' }).check();
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Cari eklendi: Deniz Laboratuvar Ltd.').waitFor();
    // Yeni carinin sayfası açılır.
    await page.waitForURL(/\/cariler\/[0-9a-f-]{36}$/);
    supplierId = page.url().split('/').pop();
    await page.getByRole('heading', { name: 'Deniz Laboratuvar Ltd.' }).waitFor();
    await main().getByText('Henüz cari hareketi yok.').waitFor();
    await main().getByText('Kart bilgisi girilmemiş.').waitFor();
    await page.goto(BASE + '/cariler');
    const c = card('Deniz Laboratuvar Ltd.');
    await c.getByText('tedarikçi').waitFor();
    await c.getByText('Bakiye yok').waitFor();
    if (await href(c.getByRole('link', { name: 'Ödeme gir' })) !== `/odemeler/yeni?cari=${supplierId}`) throw new Error('ödeme bağlantısı');
    if (await c.getByRole('link', { name: 'Tahsilat gir' }).count()) throw new Error('tedarikçide tahsilat ikonu');
  });

  // Bir carinin sayfasından aramayla ötekine geçince sayfa yeni cariyi gösterir.
  await step('search-switches-party', async () => {
    await page.goto(BASE + `/cariler/${C1}`);
    await page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
    const box = page.getByPlaceholder('Ara ( / )');
    await box.fill('Deniz');
    await page.getByRole('option', { name: /Deniz Laboratuvar/ }).waitFor();
    await box.press('Enter');
    await page.waitForURL(`**/cariler/${supplierId}`);
    await page.getByRole('heading', { name: 'Deniz Laboratuvar Ltd.' }).waitFor();
    await main().getByText('Henüz cari hareketi yok.').waitFor();
    await main().getByRole('link', { name: 'Ödeme gir' }).waitFor();
  });

  await step('collect-icon', async () => {
    await page.goto(BASE + '/cariler');
    await card('Işık Tüp Bebek Merkezi').getByRole('link', { name: 'Tahsilat gir' }).click();
    await page.waitForURL(`**/tahsilat/yeni?cari=${C1}`);
    await page.getByRole('heading', { name: /tahsilat/i }).first().waitFor();
  });

  // Hata: Vade sayfası açıkken adres değişince (sayfadaki cari bağlantısı, menü, geri/ileri)
  // ekran aynı kalıyordu; adreste cari varken vade listesi görünüyordu.
  await step('statement-follows-address', async () => {
    const nav = page.getByRole('navigation', { name: 'Ana menü' });
    // Doğrudan adres.
    await page.goto(`${BASE}/vade?ekstre=${C1}`);
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    // Menüden aynı sayfa: adres /vade, ekran vade listesi.
    await nav.getByRole('link', { name: 'Vade ve bakiyeler' }).click();
    await page.waitForURL(/\/vade$/);
    await activeTab('Vade listesi');
    await main().getByRole('combobox', { name: 'Yön' }).waitFor();
    // Sekme adrese yazılır; bakiye listesindeki cari bağlantısı ekstreyi açar.
    await main().getByRole('button', { name: 'Bakiye listesi' }).click();
    await page.waitForURL('**/vade?sekme=bakiye');
    await activeTab('Bakiye listesi');
    await main().getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).click();
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    // Ekstrede başka cari seçilince adres de değişir.
    const picker = main().getByRole('searchbox', { name: 'Cari' });
    await picker.fill('Deniz');
    await main().getByRole('option', { name: /Deniz Laboratuvar/ }).click();
    await statementOf(supplierId, 'Deniz Laboratuvar Ltd.');
    // Geri: önceki cari, sonra bakiye listesi; ileri: yine ekstre.
    await page.goBack();
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    await page.goBack();
    await page.waitForURL('**/vade?sekme=bakiye');
    await activeTab('Bakiye listesi');
    await page.goForward();
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    // Cari seçilmemiş ekstre sekmesi.
    await main().getByRole('button', { name: 'Vade listesi' }).click();
    await main().getByRole('button', { name: 'Cari ekstresi' }).click();
    await page.waitForURL('**/vade?sekme=ekstre');
    await main().getByText('Ekstre için cariyi seçin.').waitFor();
  });

  // Hesap bildirisi: ekstrede "Açık faturalar" carinin açık faturalarını bekleme günü,
  // gecikmesi ve durumuyla gösterir; PDF'i aynı görünümdür. Veri: geçişten kalan iki eski
  // fatura (75 ve 40 gün önce) ve baştaki eşlenmemiş tahsilatlar (290 EUR).
  await step('open-statement', async () => {
    await page.evaluate(async c1 => {
      const daysAgo = n => new Date(Date.now() - n * 864e5).toLocaleDateString('sv-SE');
      const item = (no, age, amount) => ({
        id: crypto.randomUUID(), party_id: c1, direction: 'receivable', doc_no: no,
        doc_date: daysAgo(age), due_date: daysAgo(age - 30), currency: 'EUR', amount,
      });
      const r = await fetch('/api/v1/opening/items', {
        method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ id: crypto.randomUUID(), as_of: daysAgo(0), items: [item('155', 75, '1774.50'), item('185', 40, '1302')] }),
      });
      if (!r.ok) throw new Error('açılış ' + r.status + ' ' + await r.text());
    }, C1);
    await page.goto(`${BASE}/vade?ekstre=${C1}`);
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    await main().getByRole('button', { name: 'Açık faturalar' }).click();
    await page.waitForURL(`**/vade?ekstre=${C1}&tur=acik`);
    const section = main().getByRole('region', { name: 'Açık faturalar · EUR' });
    await section.waitFor({ timeout: 5000 });
    const row = no => section.getByRole('listitem').filter({ hasText: no }).first();
    if (!/GECİKMİŞ/.test(await row('155').innerText())) throw new Error('155 GECİKMİŞ değil: ' + await row('155').innerText());
    if (!/DİKKAT/.test(await row('185').innerText())) throw new Error('185 DİKKAT değil: ' + await row('185').innerText());
    if (!/\d+ gün/.test(await row('155').innerText())) throw new Error('bekleme günü yok');
    await section.getByText('Eşlenmemiş tahsilat').waitFor();
    await section.getByText('Net bakiye').waitFor();
    // Tarih aralığı yalnız hareketlerde; PDF bağlantısı hesap bildirisidir.
    if (await main().getByLabel('Başlangıç').count()) throw new Error('tarih kutusu görünüyor');
    const pdf = await href(main().getByRole('link', { name: 'PDF olarak aç' }));
    if (pdf !== `/api/v1/parties/${C1}/open-statement.pdf`) throw new Error('pdf: ' + pdf);
    const head = await page.evaluate(async url => {
      const r = await fetch(url);
      return r.status + ' ' + new TextDecoder().decode((await r.arrayBuffer()).slice(0, 4));
    }, pdf);
    if (head !== '200 %PDF') throw new Error('pdf yanıtı: ' + head);
    await shot('6-hesap-bildirisi');
    // Geri dönüş: hareketler ve adres.
    await main().getByRole('button', { name: 'Hareketler' }).click();
    await statementOf(C1, 'Işık Tüp Bebek Merkezi');
    await page.goBack();
    await page.waitForURL(`**/vade?ekstre=${C1}&tur=acik`);
    await section.waitFor({ timeout: 5000 });
  });

  await step('mobile', async () => {
    const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 })).newPage();
    watch(phone);
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ali');
    await phone.fill('input[name=password]', 'deneme-parola-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Çıkış' }).waitFor();
    await phone.goto(BASE + '/cariler');
    const c = phone.getByRole('list', { name: 'Cariler' }).getByRole('listitem').filter({ hasText: 'Işık Tüp Bebek Merkezi' });
    await c.waitFor();
    await phone.screenshot({ path: `${out}/cari-4-mobil-liste.png`, fullPage: true });
    await c.getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).tap();
    await phone.waitForURL(`**/cariler/${C1}`);
    await phone.getByText('EUR hesabı').waitFor();
    await phone.waitForLoadState('networkidle');
    await phone.screenshot({ path: `${out}/cari-5-mobil-ozet.png`, fullPage: true });
    for (const url of [`/cariler/${C1}`, `/cariler/${C1}/duzenle`, `/vade?ekstre=${C1}&tur=acik`]) {
      await phone.goto(BASE + url);
      await phone.waitForLoadState('networkidle');
      const extra = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      if (extra > 1) throw new Error(`${url} ${extra} px taşıyor`);
    }
    await phone.getByRole('region', { name: 'Açık faturalar · EUR' }).waitFor();
    await phone.screenshot({ path: `${out}/cari-7-mobil-hesap-bildirisi.png`, fullPage: true });
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
