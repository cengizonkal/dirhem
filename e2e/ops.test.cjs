// Üretim girişi (malzemeli ve malzemesiz), demirbaş listesi ve haftalık özet (Faz 3 3.4–3.6).
// Veri: e2e/seed.sql (DSH-100, PIP-1, MED-1 ve partileri). Kasa hesabı ve demirbaş alımı
// masraf fişi API ile açılır.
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
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-ops-${name}.png`, fullPage: true }); }
  };
  const iso = days => { const d = new Date(Date.now() + days * 86400000); return d.toISOString().slice(0, 10); };
  const api = (method, url, body) => page.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    const text = await r.text();
    if (!r.ok) throw new Error(method + ' ' + url + ' ' + r.status + ' ' + text);
    return text ? JSON.parse(text) : null;
  }, [method, url, body]);
  const lotQuantity = async lot => (await api('GET', '/api/v1/stock?include_empty=true')).find(l => l.lot_id === lot).quantity;
  // Ürün seçici: yazılır, sonuç gelince Enter ilk sonucu ekler. Formda iki seçici vardır:
  // önce üretilen ürün (ilk), sonra malzeme (son; ürün seçilince tek kalır).
  const addProduct = async (scope, text, which = 'last') => {
    const input = scope.getByRole('searchbox', { name: 'Ürün ekle' })[which]();
    await input.fill(text);
    await scope.locator('li[role=option]', { hasText: text }).first().waitFor();
    await input.press('Enter');
  };
  // Üretim sayfaları: form ve ayrıntı kendi adresinde açılır, pencere (modal) yok.
  const main = page.getByRole('main');
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı'); };
  // Listedeki kart, üretilen ürünün adıyla (kartı açan bağlantı) bulunur.
  const entryCard = name => page.getByRole('list', { name: 'Üretim girişleri' }).getByRole('listitem').filter({ has: page.getByRole('link', { name }) });

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  // 1. Malzemeli üretim: 2 adet pipet (PIP-1, parti d3: 3 adet) kullanılarak 5 adet besiyeri.
  await step('production-with-materials', async () => {
    await page.getByRole('link', { name: 'Üretim', exact: true }).click();
    await page.waitForURL('**/uretim');
    await page.getByText('Henüz üretim girişi yok.').waitFor();
    await page.getByText('"Yeni üretim" ile üretilen malı stoğa alın.').waitFor();
    // Form kendi sayfasında açılır.
    await page.getByRole('button', { name: 'Yeni üretim' }).click();
    await page.waitForURL('**/uretim/yeni');
    await page.getByRole('heading', { name: 'Yeni üretim', level: 1 }).waitFor();
    await noDialog();
    await addProduct(main, 'MED-1', 'first');
    await main.getByText('KÜLTÜR BESİYERİ · MED-1').waitFor();
    await main.getByLabel('Üretilen miktar', { exact: true }).fill('5');
    await main.getByLabel('SKT', { exact: true }).fill(iso(120));
    await addProduct(main, 'PIP-1');
    const used = main.getByRole('textbox', { name: /^Kullanılan: ICSI PIPET/ });
    // Partide olandan çok malzeme: tarayıcıda yakalanır, kayıt açılmaz.
    await used.first().fill('99');
    await main.getByRole('button', { name: 'Kaydet ve stoğa al' }).click();
    await main.getByText('Partide 3 adet var.').waitFor();
    await main.getByRole('alert').filter({ hasText: '1 yerde düzeltme gerekiyor.' }).waitFor();
    if ((await api('GET', '/api/v1/production')).length !== 0) throw new Error('hatalı üretim kaydedildi');
    // Düzeltilip yeniden basılır: kayıt kesinleşir.
    await used.first().fill('2');
    // Maliyet önizlemesi: 2 × 5 EUR = 10 EUR; 5 adede 2 EUR.
    await main.getByText('Malzeme maliyeti 10,00 EUR · birim maliyet yaklaşık 2,00 EUR').waitFor();
    await page.screenshot({ path: `${out}/ops-1-uretim-formu.png`, fullPage: true });
    await main.getByRole('button', { name: 'Kaydet ve stoğa al' }).click();
    await page.getByText('Üretim kaydedildi; yeni parti stokta.').waitFor();
    // Kaydedince listeye dönülür; giriş kart olarak görünür.
    await page.waitForURL(/\/uretim$/);
    const card = entryCard('KÜLTÜR BESİYERİ');
    await card.getByRole('link', { name: 'KÜLTÜR BESİYERİ · MED-1' }).waitFor();
    await card.getByText('kesinleşti', { exact: true }).waitFor();
    await card.getByText('Malzeme: 2 × ICSI PIPET · PIP-1').waitFor();
    await card.getByText('5 adet', { exact: true }).waitFor();
    await card.getByText('birim maliyet 2,00 EUR').waitFor();
    if (await entryCard('KÜLTÜR BESİYERİ').count() !== 1) throw new Error('yeniden deneme ikinci kayıt açtı');
    if (await lotQuantity('01900000-0000-7000-8000-0000000000d3') !== 1) throw new Error('malzeme düşmedi');
    const produced = (await api('GET', '/api/v1/stock?q=MED-1')).filter(l => l.lot_id !== '01900000-0000-7000-8000-0000000000d4');
    if (produced.length !== 1 || produced[0].quantity !== 5 || produced[0].cost.unit_cost_eur !== '2') {
      throw new Error('üretilen parti: ' + JSON.stringify(produced));
    }
  });

  // 2. Malzemesiz üretim: maliyet elle (7,50 EUR).
  await step('production-manual-cost', async () => {
    await page.getByRole('button', { name: 'Yeni üretim' }).click();
    await page.waitForURL('**/uretim/yeni');
    await addProduct(main, 'DSH-100', 'first');
    await main.getByLabel('Üretilen miktar', { exact: true }).fill('4');
    await main.getByLabel('SKT', { exact: true }).fill(iso(300));
    await main.getByLabel('Maliyeti elle gir', { exact: true }).check();
    await main.getByLabel('Birim maliyet', { exact: true }).fill('7,50');
    await main.getByRole('button', { name: 'Kaydet ve stoğa al' }).click();
    await page.getByText('Üretim kaydedildi; yeni parti stokta.').waitFor();
    await page.waitForURL(/\/uretim$/);
    const card = entryCard('100 MM DISH');
    await card.getByText('Malzeme düşülmedi; maliyet elle girildi').waitFor();
    await card.getByText('birim maliyet 7,50 EUR').waitFor();
  });
  await page.screenshot({ path: `${out}/ops-2-uretim-listesi.png`, fullPage: true });

  // Ayrıntı girişin kendi sayfasındadır (`/uretim/{id}`).
  let entryUrl;
  await step('production-detail-and-history', async () => {
    await entryCard('100 MM DISH').getByRole('link', { name: '100 MM DISH · Marka A · DSH-100' }).click();
    await page.waitForURL(/\/uretim\/[0-9a-f-]{36}$/);
    entryUrl = page.url();
    await page.getByRole('heading', { name: /100 MM DISH · Marka A · DSH-100/, level: 1 }).waitFor();
    await noDialog();
    await main.getByText('Malzeme düşülmedi; maliyet elle girildi.').waitFor();
    await main.getByText(/elle girildi: 7,50 EUR/).waitFor();
    await main.getByText('Partide kalan: 4 adet').waitFor();
    await main.getByRole('button', { name: /Geçmiş/ }).click();
    await main.getByText(/Üretim kesinleşti: 100 MM DISH/).waitFor();
    await page.screenshot({ path: `${out}/ops-3-uretim-ayrinti.png`, fullPage: true });
    // Adres yenilenince de aynı giriş açılır; geçmişteki kayıt bu sayfaya bağlanır.
    await page.reload();
    await page.getByRole('heading', { name: /100 MM DISH · Marka A · DSH-100/, level: 1 }).waitFor();
    await page.goto(BASE + '/gecmis');
    const href = await page.getByRole('link', { name: /Üretim kesinleşti: 100 MM DISH/ }).first().getAttribute('href');
    if (BASE + href !== entryUrl) throw new Error('geçmiş bağlantısı: ' + href);
  });

  await step('production-cancel', async () => {
    await page.goto(entryUrl);
    await main.getByRole('button', { name: 'İptal et', exact: true }).click();
    // İptal bölümü başlığın altında açılır; neden ister.
    const panel = page.getByRole('region', { name: 'Üretim iptal edilsin mi?' });
    await panel.getByText(/üretilen parti stoktan çıkar/).waitFor();
    await noDialog();
    await panel.getByRole('button', { name: 'Üretimi iptal et' }).click();
    await panel.getByText('Nedeni yazın.').waitFor();
    await panel.getByLabel('Neden').fill('Yanlış ürün girildi');
    await panel.getByRole('button', { name: 'Üretimi iptal et' }).click();
    await page.getByText('Üretim iptal edildi; malzemeler stoğa döndü.').waitFor();
    await main.getByText('İptal nedeni: Yanlış ürün girildi').waitFor();
    await main.getByText('iptal', { exact: true }).waitFor();
    if (await main.getByRole('button', { name: 'İptal et', exact: true }).count()) throw new Error('iptal edilmiş girişte İptal et görünüyor');
  });

  await step('production-draft-delete', async () => {
    // Kesinleşmeden kalan taslak listede görünür; "Sil" onay ister.
    await api('PUT', '/api/v1/production/' + crypto.randomUUID(), {
      produced_on: iso(0), product_id: '01900000-0000-7000-8000-0000000000a2', quantity: 3, expiry_date: iso(200),
      materials: [], manual_cost: { currency: 'EUR', unit_cost: '1' }, notes: null,
    });
    await page.getByRole('link', { name: '← Üretim' }).click();
    await page.waitForURL(/\/uretim$/);
    const draft = entryCard('ICSI PIPET');
    await draft.getByText('taslak', { exact: true }).waitFor();
    await draft.getByText(/Kaydedildi ama kesinleşmedi/).waitFor();
    await draft.getByRole('button', { name: 'Kesinleştir', exact: true }).waitFor();
    await draft.getByRole('button', { name: 'Sil', exact: true }).click();
    const confirm = draft.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText('Bu üretim taslağı silinecek.').waitFor();
    await page.screenshot({ path: `${out}/ops-3b-uretim-taslak-sil.png`, fullPage: true });
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await draft.getByRole('button', { name: 'Sil', exact: true }).click();
    await draft.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Sil', exact: true }).click();
    await page.getByText('Taslak silindi.').waitFor();
    await draft.waitFor({ state: 'detached' });
    // İptal edilen giriş listede "iptal" olarak kalır.
    await entryCard('100 MM DISH').getByText('iptal', { exact: true }).waitFor();
  });

  // Üretim sayfaları veriyle de 390 px'e sığar (sayfa yatay kaymaz).
  await step('production-phone', async () => {
    const { overflow } = require('./lib.cjs');
    const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 })).newPage();
    phone.on('pageerror', e => problems.push('pageerror (telefon): ' + e.message));
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ali');
    await phone.fill('input[name=password]', 'deneme-parola-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Menü', exact: true }).waitFor();
    for (const [index, url] of [BASE + '/uretim', entryUrl, BASE + '/uretim/yeni'].entries()) {
      await phone.goto(url);
      await phone.getByRole('button', { name: 'Menü', exact: true }).waitFor();
      await phone.waitForLoadState('networkidle');
      await phone.waitForTimeout(150);
      await phone.screenshot({ path: `${out}/ops-3c-telefon-uretim-${index}.png`, fullPage: true });
      const found = await overflow(phone);
      if (found) throw new Error(`${url} ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
    }
    await phone.context().close();
  });

  // Alanın değeri sunucudan gelen veriyle dolana kadar bekler.
  const waitValue = async (locator, expected) => {
    for (let i = 0; i < 50; i++) {
      if (await locator.inputValue() === expected) return;
      await page.waitForTimeout(100);
    }
    throw new Error(`değer "${await locator.inputValue()}", beklenen "${expected}"`);
  };

  // 3. Demirbaş: elle kart (kendi sayfasında), belge eki ve geçmiş.
  await step('fixed-asset-card', async () => {
    await page.getByRole('link', { name: 'Demirbaşlar' }).click();
    await page.waitForURL('**/demirbaslar');
    await page.getByText('Henüz demirbaş yok.').waitFor();
    await page.getByRole('button', { name: 'Yeni demirbaş' }).click();
    await page.waitForURL('**/demirbaslar/yeni');
    if (await page.getByRole('dialog').count()) throw new Error('demirbaş kartı pencerede açıldı');
    await page.getByLabel('Ad', { exact: true }).fill('Laboratuvar buzdolabı');
    await page.getByRole('combobox', { name: /^Para birimi/ }).selectOption('EUR');
    await page.getByLabel('Bedel', { exact: true }).fill('1.200');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Demirbaş eklendi: Laboratuvar buzdolabı').waitFor();
    // Kaydedilen kart kendi adresinde açılır; ek ve geçmiş oradadır.
    await page.waitForURL(/\/demirbaslar\/[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: 'Laboratuvar buzdolabı' }).waitFor();
    await page.getByText('Alış günü kuruyla: 60.000,00 TRY · 1.200,00 EUR').waitFor();
    await page.getByLabel('Belge ekle', { exact: true }).setInputFiles({ name: 'buzdolabi-fatura.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4\n%%EOF\n') });
    await page.getByRole('link', { name: 'buzdolabi-fatura.pdf' }).waitFor();
    await page.getByLabel(/^Elden çıkarma tarihi/).fill(iso(0));
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Demirbaş kaydedildi: Laboratuvar buzdolabı').waitFor();
    await page.getByRole('button', { name: /Geçmiş/ }).click();
    await page.getByText('Demirbaş değiştirildi: Laboratuvar buzdolabı').waitFor();
    await page.screenshot({ path: `${out}/ops-4-demirbas-karti.png`, fullPage: true });
    await page.getByRole('link', { name: '← Demirbaşlar' }).click();
    await page.waitForURL(/\/demirbaslar$/);
    const card = page.getByRole('list', { name: 'Demirbaşlar' }).getByRole('listitem').filter({ hasText: 'Laboratuvar buzdolabı' });
    await card.getByText('elden çıktı', { exact: true }).waitFor();
  });

  // 4. Masraf fişiyle (Demirbaş alımı, 255) alınan demirbaş listeye eklenir.
  await step('fixed-asset-from-expense', async () => {
    const till = await api('PUT', '/api/v1/money-accounts/' + crypto.randomUUID(), { kind: 'cash', name: 'Kasa TL', currency: 'TRY', iban: null, is_active: true });
    // Kasa eksiye düşemez: önce işletme sahibi kasaya para koyar.
    await api('PUT', '/api/v1/owner-movements/' + crypto.randomUUID(), { moved_on: iso(-80), money_account_id: till.id, direction: 'deposit', amount: '100000', notes: null });
    const categories = await api('GET', '/api/v1/expense-categories');
    const category = categories.find(c => c.name === 'Demirbaş alımı');
    if (!category || category.account_code !== '255') throw new Error('kategori: ' + JSON.stringify(category));
    const expense = crypto.randomUUID();
    await api('PUT', '/api/v1/expenses/' + expense, {
      expense_date: iso(-2), category_id: category.id, description: 'Dizüstü bilgisayar', document_no: 'BLG-9',
      payee_id: null, money_account_id: till.id, currency: 'TRY', net_amount: '30000', vat_percent: '16',
      vat_amount: null, vat_deductible: true, notes: null,
    });
    await page.reload();
    await page.getByText('Demirbaş listesine eklenmemiş demirbaş alımları:').waitFor();
    // Açıklamada hesap kodu yok; kod müşavir satırındadır.
    if (await page.getByText('(255 Demirbaşlar)').count()) throw new Error('açıklamada hesap kodu var');
    await page.screenshot({ path: `${out}/ops-5-demirbas-uyari.png`, fullPage: true });
    // "Listeye ekle" yeni kart sayfasını fişteki bilgilerle dolu açar.
    await page.getByRole('link', { name: 'Listeye ekle' }).click();
    await page.waitForURL(`**/demirbaslar/yeni?fis=${expense}`);
    await waitValue(page.getByLabel('Ad', { exact: true }), 'Dizüstü bilgisayar');
    await waitValue(page.getByLabel('Bedel', { exact: true }), '30.000,00');
    await waitValue(page.getByLabel('Belge no', { exact: true }), 'BLG-9');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Demirbaş eklendi: Dizüstü bilgisayar').waitFor();
    await page.waitForURL(/\/demirbaslar\/[0-9a-f-]{36}$/);
    await page.getByRole('link', { name: '← Demirbaşlar' }).click();
    await page.waitForURL(/\/demirbaslar$/);
    const card = page.getByRole('list', { name: 'Demirbaşlar' }).getByRole('listitem').filter({ hasText: 'BLG-9' });
    await card.getByRole('link', { name: 'Dizüstü bilgisayar', exact: true }).waitFor();
    // Karttaki masraf fişi bağlantısı fişin kendi sayfasına gider.
    const slip = await card.getByRole('link', { name: /· Dizüstü bilgisayar$/ }).getAttribute('href');
    if (slip !== `/giderler/${expense}`) throw new Error('masraf fişi bağlantısı: ' + slip);
    if (await page.getByText('Demirbaş listesine eklenmemiş demirbaş alımları:').count()) throw new Error('uyarı kalktı değil');
    await page.getByText(/Elde 1 demirbaş/).waitFor();
  });
  await page.screenshot({ path: `${out}/ops-6-demirbas-listesi.png`, fullPage: true });

  // İki kez girilen kart silinir (onayla); belge eki olan kart silinmez.
  await step('fixed-asset-delete', async () => {
    const twice = crypto.randomUUID();
    await api('PUT', '/api/v1/fixed-assets/' + twice, {
      name: 'Galvaniz raf', acquired_on: iso(-3), supplier_id: null, document_no: '79052',
      expense_id: null, currency: 'TRY', cost: '26565.72', disposed_on: null, notes: null,
    });
    await page.goto(BASE + '/demirbaslar/' + twice);
    await page.getByRole('heading', { name: 'Galvaniz raf' }).waitFor();
    await page.getByRole('button', { name: 'Kartı sil' }).click();
    const dialog = page.getByRole('alertdialog', { name: 'Onay' });
    await dialog.getByText('Silme geri alınmaz.', { exact: false }).waitFor();
    await dialog.getByRole('button', { name: 'Sil', exact: true }).click();
    await page.waitForURL(/\/demirbaslar$/);
    await page.getByText('Demirbaş kartı silindi: Galvaniz raf', { exact: false }).waitFor();
    const list = page.getByRole('list', { name: 'Demirbaşlar' });
    await list.getByRole('link', { name: 'Dizüstü bilgisayar', exact: true }).waitFor();
    if (await list.getByText('Galvaniz raf').count()) throw new Error('silinen kart listede');
    await list.getByRole('link', { name: 'Laboratuvar buzdolabı', exact: true }).click();
    await page.getByRole('heading', { name: 'Laboratuvar buzdolabı' }).waitFor();
    await page.getByRole('button', { name: 'Kartı sil' }).click();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Sil', exact: true }).click();
    await page.getByText('Bu kartın belge eki var. Belge eki olan kart silinmez.').waitFor();
  });

  // 5. Haftalık özet: "Şimdi üret", özet ekranda; ana sayfada yöneticiye bant.
  await step('weekly-generate', async () => {
    await page.getByRole('link', { name: 'Haftalık özet' }).click();
    await page.waitForURL('**/haftalik-ozet');
    await page.getByText('Henüz özet yok.').waitFor();
    // Boş durum sıradaki adımı söyler; "Şimdi üret" yalnızca düğmeyi görene tarif edilir.
    await page.getByText('Beklemeden görmek için "Şimdi üret"e basın.', { exact: false }).waitFor();
    const employee = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
    await page.evaluate(async () => {
      const roles = await (await fetch('/api/v1/roles')).json();
      const r = await fetch('/api/v1/users/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ username: 'ayse', display_name: 'Ayşe Kaya', role_id: roles.find(r => r.name === 'Çalışan').id, is_active: true, new_password: 'calisan-parola-1' }) });
      if (!r.ok) throw new Error('kullanıcı açılamadı: ' + r.status);
    });
    await employee.goto(BASE + '/');
    await employee.fill('input[name=username]', 'ayse');
    await employee.fill('input[name=password]', 'calisan-parola-1');
    await employee.click('button[type=submit]');
    await employee.getByRole('button', { name: 'Çıkış' }).waitFor();
    await employee.goto(BASE + '/haftalik-ozet');
    await employee.getByText('hazır olunca burada görünür', { exact: false }).waitFor();
    if (await employee.getByText('Şimdi üret').count()) throw new Error('çalışana göremediği düğme tarif ediliyor');
    await employee.close();
    await page.getByRole('button', { name: 'Şimdi üret' }).click();
    await page.getByText('Bu haftanın özeti hazırlandı.').waitFor();
    await page.getByRole('heading', { name: /haftası$/ }).waitFor();
    await page.getByText('Ciro (KDV hariç)').waitFor();
    await page.getByText('Brüt kâr').waitFor();
    // SKT'si 40 gün sonra olan 6 adetlik parti ve üretilen besiyeri partisi uyarıda.
    await page.getByText(/6 adet · SKT/).waitFor();
    await page.getByText(/5 adet · SKT/).waitFor();
    await page.getByText('Bilinmiyor: yedek dizini bu sunucuda tanımlı değil.').waitFor();
    await page.getByRole('navigation', { name: 'Geçmiş haftalar' }).getByRole('button').first().waitFor();
  });
  await page.screenshot({ path: `${out}/ops-7-haftalik-ozet.png`, fullPage: true });

  await step('weekly-banner', async () => {
    await page.getByRole('link', { name: 'Ana sayfa' }).click();
    await page.getByText(/Haftalık özet hazır:/).waitFor();
    await page.screenshot({ path: `${out}/ops-8-ana-sayfa-bant.png`, fullPage: false });
    await page.getByRole('link', { name: 'Özeti aç' }).click();
    await page.waitForURL('**/haftalik-ozet?hafta=*');
    await page.getByText('Ciro (KDV hariç)').waitFor();
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
