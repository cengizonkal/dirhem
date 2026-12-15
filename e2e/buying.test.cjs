// Alış ve stok: yerel alış, ithalat dosyası, stoğu bekleyen satış eşleme, sayım, imha
// (Faz 2 3.5–3.10). Kendi ürün ve carilerini API ile kurar; e2e/seed.sql verisine dokunmaz.
const path = require('path');
const fs = require('fs');
const { chromium, exe, BASE, out, overflow, action, hasAction, actionHref, actionsMenuOutside } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900)); if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  page.setDefaultTimeout(10000);
  watch(page);
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-buying-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  await login(page, 'ali', 'deneme-parola-1');

  // Belge eki olarak yüklenecek küçük bir PDF.
  fs.mkdirSync(out, { recursive: true });
  const pdf = path.join(out, 'buying-ek.pdf');
  fs.writeFileSync(pdf, '%PDF-1.4\n%deneme fatura\n');

  // Kendi verisi: ürünler, tedarikçi, gümrükçü, müşteri ve stoksuz kesilmiş bir satış.
  const ids = await page.evaluate(async () => {
    const send = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
      if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text());
      return r.json();
    };
    const id = () => crypto.randomUUID();
    const lookups = await (await fetch('/api/v1/lookups')).json();
    const vat = p => lookups.tax_rates.find(t => Number(t.percent) === p).id;
    const product = (code, name, tracked, box) => ({ code, name, brand: null, kind: 'goods', category: null, tax_rate_id: vat(5), default_currency: 'EUR', list_price: null, expiry_tracked: tracked, units_per_box: box, reorder_level: null, is_active: true });
    const party = (name, customer, supplier) => ({ name, is_customer: customer, is_supplier: supplier, tax_office: null, tax_no: null, address: null, phone: null, email: null, default_currency: 'EUR', payment_term_days: 30, default_discount_percent: '0', credit_limits: [], supplier_origin: null, supplier_payment_terms: null, iban: null, swift: null, notes: null, is_active: true });
    const r = {};
    r.kap = (await send('PUT', '/api/v1/products/' + id(), product('ALS-KAP', 'Alış kabı', true, 100))).id;
    r.pip = (await send('PUT', '/api/v1/products/' + id(), product('ALS-PIP', 'Alış pipeti', false, null))).id;
    r.siv = (await send('PUT', '/api/v1/products/' + id(), product('ALS-SIV', 'Alış sıvısı', false, null))).id;
    r.supplier = (await send('PUT', '/api/v1/parties/' + id(), party('Deneme Tedarik', false, true))).id;
    r.broker = (await send('PUT', '/api/v1/parties/' + id(), party('Deneme Gümrükçü', false, true))).id;
    r.customer = (await send('PUT', '/api/v1/parties/' + id(), party('Deneme Klinik', true, false))).id;
    // Stoksuz satış: 3 adet Alış sıvısı, "alış girilmedi" nedeniyle.
    const d = new Date().toISOString().slice(0, 10);
    const inv = id(), line = id();
    await send('PUT', '/api/v1/sales-invoices/' + inv, { customer_id: r.customer, invoice_date: d, currency: 'EUR', lines: [{ id: line, product_id: r.siv, description: 'Alış sıvısı', quantity: 3, unit_price: '20', discount_percent: '0', vat_percent: '5', lots: [] }] });
    await send('POST', '/api/v1/sales-invoices/' + inv + '/post', { form_no: 1, pending: [{ line_id: line, reason: 'purchase_not_entered' }] });
    return r;
  });

  // Enter'a sonuçlar gelmeden basılır: seçici yazılan metnin sonucunu beklemeli.
  const pickParty = async (label, text) => {
    const input = page.getByRole('searchbox', { name: label, exact: true });
    await input.click();
    await input.fill(text);
    await input.press('Enter');
    await page.waitForFunction(([l, t]) => document.querySelector(`input[aria-label="${l}"]`).placeholder.includes(t), [label, text]);
  };
  const addProduct = async code => {
    const input = page.getByRole('searchbox', { name: 'Ürün ekle' });
    await input.fill(code);
    await page.locator('li[role=option]', { hasText: code }).first().waitFor();
    await input.press('Enter');
  };

  // Formlar sayfanın içinde açılır; pencere yalnızca evet/hayır onayıdır (alertdialog).
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı'); };
  // Onay penceresi: soru ile "Vazgeç" ve işin adını taşıyan düğme.
  const confirmBox = () => page.getByRole('alertdialog', { name: 'Onay' });
  const purchaseCard = text => page.getByRole('list', { name: 'Alış faturaları' }).getByRole('listitem').filter({ hasText: text });

  // 1. Yerel alış
  await step('alis-yeni', async () => {
    await page.getByRole('link', { name: 'Alış faturaları' }).click();
    await page.waitForURL('**/alis');
    // Boş liste sıradaki adımı söyler.
    await page.getByText('Henüz alış faturası yok.').waitFor();
    await page.getByText('"Yeni alış" ile tedarikçinin faturasını girin.').waitFor();
    await page.getByRole('button', { name: 'Yeni alış' }).click();
    await page.waitForURL('**/alis/yeni');
  });
  await step('alis-cari-bulunamadi', async () => {
    // Aranan tedarikçi yoksa cari formu yeni sekmede açılır: yarım belge kaybolmaz.
    const input = page.getByRole('searchbox', { name: 'Tedarikçi', exact: true });
    await input.click();
    await input.fill('Olmayan Tedarikçi');
    await page.getByText('"Olmayan Tedarikçi" bulunamadı.').waitFor();
    const link = page.getByRole('link', { name: 'Yeni tedarikçi aç' });
    const href = new URL(await link.getAttribute('href'), BASE);
    if (href.pathname !== '/cariler/yeni' || href.searchParams.get('unvan') !== 'Olmayan Tedarikçi' || href.searchParams.get('tur') !== 'tedarikci' || await link.getAttribute('target') !== '_blank') throw new Error('yeni cari bağlantısı: ' + href);
    await page.getByText(/Cariyi kaydedin, sonra burada yeniden arayın/).waitFor();
    await input.fill('');
    await page.getByLabel('Tedarikçinin fatura no').click();
  });
  await step('alis-butun-hatalar', async () => {
    // Bütün hatalar bir seferde, her biri kendi alanının altında; kutu kaç yer olduğunu söyler.
    await addProduct('ALS-KAP');
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.getByText('5 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    for (const text of ['Tedarikçi seçin.', 'Tedarikçinin fatura numarasını yazın.', /^Miktarı yazın\./, /^Birim fiyatı yazın\./, "Bu üründe SKT takip ediliyor; SKT'yi yazın."]) {
      await page.getByText(text).waitFor();
    }
    // Hatalı alanlar işaretlidir; ekran ilk hatalı alana gelir.
    if (await page.getByLabel('Tedarikçinin fatura no').getAttribute('aria-invalid') !== 'true') throw new Error('fatura no işaretli değil');
    if (await page.getByLabel('Miktar', { exact: true }).getAttribute('aria-invalid') !== 'true') throw new Error('miktar işaretli değil');
    const focused = await page.evaluate(() => document.activeElement?.getAttribute('aria-label'));
    if (focused !== 'Tedarikçi') throw new Error('odak ilk hatalı alanda değil: ' + focused);
    if (/\/alis\/yeni$/.test(page.url()) === false) throw new Error('kaydedildi');
  });
  await step('alis-kutu-ve-kdv', async () => {
    await pickParty('Tedarikçi', 'Deneme Tedarik');
    await page.getByLabel('Tedarikçinin fatura no').fill('DT-2026-17');
    // Kutu yardımcısı: kutu içi 100.
    await page.getByLabel('Miktar', { exact: true }).fill('5 kutu');
    await page.getByText('= 500 adet').waitFor();
    await page.getByLabel('Birim fiyat', { exact: true }).fill('1,25');
    await page.getByLabel('KDV', { exact: true }).selectOption({ label: '%16' });
    await page.getByText('Ürün kartında KDV %5').waitFor();
  });
  await step('alis-kdv-dahil', async () => {
    // Birim fiyatlar KDV dahil: genel toplam miktar × fiyattır (500 × 1,25 = 625,00), KDV içinden çıkar
    // (625 × 16 / 116 = 86,21). KDV hariçe dönünce toplam yine 725,00 olur.
    const mode = page.getByLabel('Birim fiyatlar', { exact: true });
    await page.getByText('725,00 EUR', { exact: true }).waitFor();
    await mode.selectOption({ label: 'KDV dahil' });
    await page.getByLabel('Birim fiyat (KDV dahil)', { exact: true }).waitFor();
    for (const text of ['538,79 EUR', '86,21 EUR', '625,00 EUR']) await page.getByText(text, { exact: true }).waitFor();
    await page.getByText('Genel toplam faturadaki toplamla aynı olmalıdır.').waitFor();
    await page.screenshot({ path: `${out}/buying-1b-alis-kdv-dahil.png`, fullPage: true });
    await mode.selectOption({ label: 'KDV hariç' });
    await page.getByLabel('Birim fiyat', { exact: true }).waitFor();
    await page.getByText('725,00 EUR', { exact: true }).waitFor();
  });
  await page.screenshot({ path: `${out}/buying-1-alis-editor.png`, fullPage: true });
  await step('alis-kaydedilmemis-degisiklik', async () => {
    // Kaydedilmemiş taslakla sayfadan çıkılmak istenirse program sorar.
    await page.getByRole('link', { name: '← Alışlar' }).click();
    const bar = page.getByRole('alertdialog', { name: 'Kaydedilmemiş değişiklikler' });
    await bar.getByRole('button', { name: 'Sayfada kal' }).click();
    if (!/\/alis\/yeni$/.test(page.url())) throw new Error('sayfadan çıkıldı: ' + page.url());
    await page.getByText('= 500 adet').waitFor();
  });
  await step('alis-karti-guncelle', async () => {
    await page.getByRole('button', { name: 'Kartı güncelle' }).click();
    await page.getByText("Ürün kartının KDV'si %16 oldu.").waitFor();
    if (await page.getByText('Ürün kartında KDV %5').count()) throw new Error('KDV uyarısı kalktı');
  });
  await step('alis-skt-zorunlu', async () => {
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.getByText('1 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    await page.getByText("Bu üründe SKT takip ediliyor; SKT'yi yazın.").waitFor();
    await page.getByLabel('SKT', { exact: true }).fill('2028-03-01');
    await page.getByLabel('Lot no').fill('L-77');
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.waitForURL(/\/alis\/[0-9a-f-]{36}$/);
    await page.getByText('Taslak kaydedildi.').waitFor();
  });
  await step('alis-belge-eki', async () => {
    await page.getByLabel('Belge ekle').setInputFiles(pdf);
    const link = page.getByRole('link', { name: 'buying-ek.pdf' });
    await link.waitFor();
    const status = await page.evaluate(async h => (await fetch(h)).status, await link.getAttribute('href'));
    if (status !== 200) throw new Error('ek açılmadı: ' + status);
  });
  let purchaseUrl;
  await step('alis-taslagi-sil-onay-ister', async () => {
    // "Taslağı sil" onay penceresiyle sorar; "Vazgeç" taslağı bırakır.
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await confirmBox().getByText('Bu taslak silinecek.').waitFor();
    await confirmBox().getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByRole('button', { name: 'Taslağı sil' }).waitFor();
    await page.getByLabel('Lot no').waitFor();
    await noDialog();
  });
  await step('alis-kesinlestir', async () => {
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    // Onay bölümü sayfanın içinde, düğmelerin üstünde açılır: ne kesinleşeceğini yazar.
    const panel = page.getByRole('region', { name: 'Alışı kesinleştir' });
    await panel.getByText('Deneme Tedarik · fatura no DT-2026-17 · 1 kalem · genel toplam 725,00 EUR').waitFor();
    await panel.getByText(/tedarikçiye borç yazılır/).waitFor();
    await noDialog();
    await page.screenshot({ path: `${out}/buying-2a-alis-onay.png`, fullPage: true });
    await panel.getByRole('button', { name: 'Kesinleştir', exact: true }).click();
    await page.getByText('Alış kesinleşti; partiler stoğa girdi.').waitFor();
    await page.getByText('kesinleşti', { exact: true }).waitFor();
    // Ödeme durumu: henüz ödenmedi; "Ödeme gir" ödeme sayfasını bu fatura seçili açar.
    await page.getByText('ödenmedi', { exact: true }).waitFor();
    const pay = await actionHref(page, 'Ödeme gir');
    if (!/^\/odemeler\/yeni\?cari=[0-9a-f-]{36}&fatura=[0-9a-f-]{36}$/.test(pay)) throw new Error('ödeme bağlantısı: ' + pay);
    // EUR alışta kur bir kez yazılır.
    await page.getByText('1 EUR = 50,0000 TL', { exact: true }).waitFor();
    await page.getByRole('cell', { name: '1,25 EUR' }).first().waitFor();
    // Lot numarası her yerde aynı yazılır: "lot L-77".
    await page.getByText('lot L-77', { exact: true }).waitFor();
    purchaseUrl = page.url();
  });
  await page.screenshot({ path: `${out}/buying-2-alis-kesinlesti.png`, fullPage: true });
  await step('alis-stokta', async () => {
    await page.goto(BASE + '/stok');
    await page.getByRole('cell', { name: /Alış kabı · ALS-KAP/ }).waitFor();
    await page.getByRole('cell', { name: 'lot L-77', exact: true }).waitFor();
    // Partiler üretimle de oluşur; maliyeti gören yöneticide maliyet sütunu vardır.
    await page.getByText(/Partiler alış, ithalat, üretim, sayım ve açılışla oluşur/).waitFor();
    await page.getByRole('columnheader', { name: 'Birim maliyet' }).waitFor();
    // Arama her şeyi gizlerse boş liste bunu söyler ve süzgeci temizletir.
    await page.getByRole('searchbox', { name: 'Stokta ara' }).fill('boyle-bir-urun-yok');
    await page.getByText('"boyle-bir-urun-yok" için parti bulunamadı.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByRole('cell', { name: /Alış kabı · ALS-KAP/ }).waitFor();
  });
  await step('alis-liste', async () => {
    await page.goto(BASE + '/alis');
    // Kart: tedarikçi, durum, fatura no, tarih, vade ve tutar; tamamı alışı açar.
    const card = purchaseCard('Deneme Tedarik');
    await card.getByText('kesinleşti', { exact: true }).waitFor();
    await card.getByText('Fatura no DT-2026-17').waitFor();
    await card.getByText(/\d{2}\.\d{2}\.\d{4} · vade \d{2}\.\d{2}\.\d{4}/).waitFor();
    await card.getByText('725,00 EUR').waitFor();
    // Süzgeç her şeyi gizlerse liste bunu söyler; "Süzgeci temizle" geri getirir.
    await page.getByLabel('Durum').selectOption({ label: 'Taslaklar' });
    await page.getByText('Bu aramaya ve süzgece uyan alış yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await card.waitFor();
    if (await page.getByLabel('Durum').inputValue() !== '') throw new Error('süzgeç temizlenmedi');
  });
  await page.screenshot({ path: `${out}/buying-2b-alis-liste.png`, fullPage: true });
  await step('alis-iptal', async () => {
    await purchaseCard('Deneme Tedarik').getByRole('link', { name: 'Deneme Tedarik' }).click();
    await (await action(page, 'İptal et')).click();
    // İptal bölümü başlığın altında açılır; hangi durumda iptal edilemeyeceğini söyler.
    const panel = page.getByRole('region', { name: 'Alış iptal edilsin mi?' });
    await panel.getByText(/satış, hediye, imha ya da sayım farkı/).waitFor();
    await noDialog();
    // Neden yazılmadan iptal edilmez.
    await panel.getByRole('button', { name: 'Alışı iptal et' }).click();
    await panel.getByText('Nedeni yazın.').waitFor();
    await panel.getByLabel('Neden').fill('yanlış tedarikçi');
    await panel.getByRole('button', { name: 'Alışı iptal et' }).click();
    await page.getByText('Alış iptal edildi; partiler stoktan çıktı.').waitFor();
    await page.getByText('İptal nedeni: yanlış tedarikçi').waitFor();
    if (await hasAction(page, 'İptal et')) throw new Error('iptal edilmiş alışta İptal et görünüyor');
  });
  await step('alis-taslak-sil', async () => {
    // Kaydedilmiş taslak onayla silinir ve listeye dönülür.
    await page.goto(BASE + '/alis/yeni');
    await pickParty('Tedarikçi', 'Deneme Tedarik');
    await page.getByLabel('Tedarikçinin fatura no').fill('SIL-1');
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.waitForURL(/\/alis\/[0-9a-f-]{36}$/);
    await page.getByText('Taslak kaydedildi.').waitFor();
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await confirmBox().getByRole('button', { name: 'Sil', exact: true }).click();
    await page.getByText('Taslak silindi.').waitFor();
    await page.waitForURL(/\/alis$/);
    await purchaseCard('Deneme Tedarik').first().waitFor();
    if (await page.getByText('Fatura no SIL-1').count()) throw new Error('silinen taslak listede');
  });

  // 2. İthalat: dosya, bağlı fatura, taslak masraf, mal girişi, gümrüklenmiş maliyet, kapanış.
  let fileUrl;
  await step('ithalat-dosya-ac', async () => {
    await page.getByRole('link', { name: 'İthalat dosyaları', exact: true }).click();
    await page.getByText('Henüz ithalat dosyası yok.').waitFor();
    await page.getByRole('button', { name: 'Yeni dosya' }).click();
    await pickParty('Tedarikçi', 'Deneme Tedarik');
    await page.getByRole('button', { name: 'Dosyayı aç' }).click();
    await page.waitForURL(/\/ithalat\/[0-9a-f-]{36}$/);
    fileUrl = page.url();
    await page.getByText(/İthalat IMP-\d{4}-\d+ · Deneme Tedarik/).waitFor();
  });
  await step('ithalat-fatura', async () => {
    await page.getByRole('link', { name: 'Fatura ekle' }).click();
    await page.waitForURL(/\/alis\/yeni\?dosya=/);
    await page.waitForFunction(() => document.querySelector('input[aria-label="Tedarikçi"]').placeholder === 'Deneme Tedarik');
    await page.getByLabel('Tedarikçinin fatura no').fill('INV-9');
    await addProduct('ALS-PIP');
    await page.getByLabel('Miktar', { exact: true }).fill('10');
    await page.getByLabel('Birim fiyat', { exact: true }).fill('100');
    // Dosyaya bağlı faturada KDV %0 gelir (ürün kartında %5): ithalatın KDV'si gümrükte ödenir.
    if (await page.getByLabel('KDV', { exact: true }).inputValue() !== '0') throw new Error('ithalat kaleminde KDV %0 değil');
    await page.getByText(/ithalatın KDV'si gümrükte ödenir/).waitFor();
    if (await page.getByText('Ürün kartında KDV %5').count()) throw new Error('ithalat kaleminde kart KDV uyarısı');
    await page.getByText('dosyanın "Mal geldi" adımıyla').waitFor();
    if (await page.getByRole('button', { name: 'Kesinleştir…' }).count()) throw new Error('dosyalı faturada Kesinleştir görünmemeli');
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.waitForURL(/\/alis\/[0-9a-f-]{36}$/);
  });
  const costs = () => page.getByRole('region', { name: 'Masraflar' });
  await step('ithalat-taslak-masraf', async () => {
    await page.goto(fileUrl);
    await page.getByRole('link', { name: 'INV-9' }).waitFor();
    await page.getByRole('button', { name: 'Masraf ekle' }).click();
    // Form "Masraflar" bölümünün içinde açılır (pencere değil).
    const panel = costs().getByRole('region', { name: 'Masraf ekle' });
    await noDialog();
    await pickParty('Masrafı kesen cari', 'Deneme Gümrükçü');
    await panel.getByLabel('Tutar', { exact: true }).fill('100');
    await page.screenshot({ path: `${out}/buying-3a-ithalat-masraf.png`, fullPage: true });
    await panel.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Masraf kaydedildi.').waitFor();
    const row = costs().getByRole('listitem').filter({ hasText: 'Navlun' });
    await row.getByText('taslak', { exact: true }).waitFor();
    await panel.waitFor({ state: 'detached' });
    // Taslak masrafın "Sil"i onay penceresiyle sorar; "Vazgeç" masrafı bırakır.
    await row.getByRole('button', { name: 'Sil' }).click();
    await confirmBox().getByText('Bu taslak masraf silinecek.').waitFor();
    await confirmBox().getByRole('button', { name: 'Vazgeç' }).click();
    await row.getByRole('button', { name: 'Sil' }).waitFor();
  });
  await step('ithalat-mal-geldi', async () => {
    await page.getByRole('button', { name: 'Mal geldi…' }).click();
    // Mal girişi bölümü düğmenin altında açılır.
    const panel = page.getByRole('region', { name: 'Mal geldi', exact: true });
    await panel.getByText(/taslak faturaları kesinleşir/).waitFor();
    await noDialog();
    await panel.getByRole('button', { name: 'Stoğa al' }).click();
    await page.getByText(/Mal geldi: 1 parti stoğa girdi/).waitFor();
    // 10 × 100 EUR + 100 EUR navlun → birim 110 EUR; kur 50 → 5.500 TL.
    await page.getByRole('cell', { name: '110,00 EUR' }).waitFor();
    await page.getByRole('cell', { name: '5.500,00' }).waitFor();
    await page.getByText('dağıtıldı').waitFor();
    // Dağıtılmış masraf silinemez: düğmesi yok.
    if (await costs().getByRole('button', { name: 'Sil' }).count()) throw new Error('dağıtılmış masrafta Sil görünüyor');
  });
  await page.screenshot({ path: `${out}/buying-3-ithalat.png`, fullPage: true });
  await step('ithalat-kapat', async () => {
    // Kapatma geri alınamaz: onay ister ve ne olacağını söyler.
    await page.getByRole('button', { name: 'Dosyayı kapat' }).click();
    await confirmBox().getByText('Kapanan dosya yeniden açılamaz ve dosyaya artık masraf eklenemez.').waitFor();
    await confirmBox().getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByText('mal geldi', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Dosyayı kapat' }).click();
    await confirmBox().getByRole('button', { name: 'Dosyayı kapat' }).click();
    await page.getByText('Dosya kapandı.').waitFor();
    await page.getByText('kapandı', { exact: true }).waitFor();
    if (await page.getByRole('button', { name: 'Masraf ekle' }).count()) throw new Error('kapalı dosyada Masraf ekle görünüyor');
  });
  await step('ithalat-liste', async () => {
    await page.goto(BASE + '/ithalat');
    const card = page.getByRole('list', { name: 'İthalat dosyaları' }).getByRole('listitem').filter({ hasText: 'Deneme Tedarik' });
    await card.getByText('kapandı', { exact: true }).waitFor();
    await card.getByText(/açılış \d{2}\.\d{2}\.\d{4} · mal geldi \d{2}\.\d{2}\.\d{4}/).waitFor();
    await card.getByText('1 fatura').waitFor();
    await page.getByLabel('Durum').selectOption({ label: 'Açık' });
    await page.getByText('Bu aramaya ve süzgece uyan dosya yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await card.getByRole('link', { name: /^IMP-\d{4}-\d+$/ }).click();
    await page.waitForURL(fileUrl);
    // Alış listesinde dosyaya bağlı fatura "ithalat" bağlantısıyla dosyayı açar.
    await page.goto(BASE + '/alis');
    await purchaseCard('Fatura no INV-9').getByRole('link', { name: 'ithalat', exact: true }).click();
    await page.waitForURL(fileUrl);
  });

  // 3. Stoğu bekleyen satış: mal alışla gelir, partiye eşlenir.
  await step('bekleyen-partisi-yok', async () => {
    // Ürünün partisi yokken eşlenemez: adet ve "eşle" yerine alış faturasına götürür.
    await page.getByRole('link', { name: 'Stoğu bekleyen satışlar', exact: true }).click();
    const card = page.getByRole('list', { name: 'Stoğu bekleyen satışlar' }).getByRole('listitem').filter({ hasText: 'Alış sıvısı' });
    await card.getByRole('button', { name: 'Eşle', exact: true }).click();
    const panel = card.getByRole('region', { name: /^Eşle: Alış sıvısı/ });
    await panel.getByText(/Bu ürünün stokta partisi yok/).waitFor();
    if (await panel.getByRole('link', { name: 'Alış faturası gir' }).getAttribute('href') !== '/alis/yeni?urun=' + ids.siv) throw new Error('alış bağlantısı');
    if (await panel.getByRole('button', { name: 'Bugünün tarihiyle eşle' }).count()) throw new Error('partisi yokken eşle düğmesi var');
    if (await panel.getByLabel('Adet').count()) throw new Error('partisi yokken adet kutusu var');
    await panel.getByRole('button', { name: 'Vazgeç' }).click();
  });
  await step('bekleyen-esle', async () => {
    await page.evaluate(async ids => {
      const id = crypto.randomUUID();
      const d = new Date().toISOString().slice(0, 10);
      const r = await fetch('/api/v1/purchase-invoices/' + id, { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ supplier_id: ids.supplier, supplier_invoice_no: 'B-1', invoice_date: d, currency: 'EUR', lines: [{ id: crypto.randomUUID(), product_id: ids.siv, quantity: 10, unit_price: '5', vat_percent: '5' }] }) });
      if (!r.ok) throw new Error(await r.text());
      const p = await fetch('/api/v1/purchase-invoices/' + id + '/post', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' });
      if (!p.ok) throw new Error(await p.text());
    }, ids);
    await page.goto(BASE + '/alis');
    await page.getByRole('link', { name: 'Stoğu bekleyen satışlar', exact: true }).click();
    // Kart: ürün, fatura, neden ve bekleyen adet; telefonda da hepsi görünür.
    const card = page.getByRole('list', { name: 'Stoğu bekleyen satışlar' }).getByRole('listitem').filter({ hasText: 'Alış sıvısı' });
    await card.getByText('3 adet bekliyor').waitFor();
    await card.getByText('faturadaki miktar 3').waitFor();
    await card.getByText(/Neden: alış girilmedi · onaylayan: \S+/).waitFor();
    await card.getByRole('button', { name: 'Eşle', exact: true }).click();
    // Eşleme bölümü kartın altında açılır; geri alınamayacağını söyler.
    const panel = card.getByRole('region', { name: /^Eşle: Alış sıvısı/ });
    await panel.getByText(/bugünün tarihiyle işlenir ve buradan geri alınamaz/).waitFor();
    await noDialog();
    await page.screenshot({ path: `${out}/buying-3b-bekleyen-esle.png`, fullPage: true });
    // Parti seçilmeden eşlenmez.
    await panel.getByRole('button', { name: 'Bugünün tarihiyle eşle' }).click();
    await panel.getByText('Bir parti seçin.').waitFor();
    await panel.getByRole('radio').first().check();
    await panel.getByRole('button', { name: 'Bugünün tarihiyle eşle' }).click();
    await page.getByText('3 adet eşlendi.').waitFor();
    // Bekleyen kalmayınca liste bunu bilgi olarak söyler (hata gibi değil).
    await page.getByText('Stoğu bekleyen satış yok.').waitFor();
    if (await page.getByRole('main').getByRole('alert').count()) throw new Error('boş liste hata gibi görünüyor');
  });

  await step('alis-odeme-durumu', async () => {
    // B-1'in 20 EUR'su ödenir: kartta ve sayfasında kalan görünür.
    await page.evaluate(async ids => {
      const send = async (method, url, body) => {
        const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
        if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text());
        return r.json();
      };
      const invoice = (await (await fetch('/api/v1/purchase-invoices?q=B-1')).json())[0].id;
      const bank = crypto.randomUUID();
      await send('PUT', '/api/v1/money-accounts/' + bank, { kind: 'bank', name: 'Deneme EUR', currency: 'EUR', iban: null, is_active: true });
      const id = crypto.randomUUID();
      const d = new Date().toISOString().slice(0, 10);
      await send('PUT', '/api/v1/payments/' + id, { direction: 'out', party_id: ids.supplier, payment_date: d, method: 'transfer', money_account_id: bank, currency: 'EUR', amount: '20', allocations: [{ document_id: invoice, settled_amount: '20' }] });
      await send('POST', '/api/v1/payments/' + id + '/post', {});
    }, ids);
    await page.goto(BASE + '/alis');
    const card = purchaseCard('Fatura no B-1');
    await card.getByText('kalan 32,50 EUR').waitFor();
    await card.getByRole('link', { name: 'Deneme Tedarik' }).click();
    await page.getByText('Ödenen', { exact: true }).waitFor();
    await page.getByText('20,00 EUR', { exact: true }).waitFor();
    await page.getByText('32,50 EUR', { exact: true }).waitFor();
    if (!(await actionHref(page, 'Ödeme gir'))) throw new Error('"Ödeme gir" yok');
  });
  await step('alis-son-fiyat', async () => {
    // Yeni alışta ürünün son alış fiyatı birim fiyatın altında yazar ve boş kutuya gelir.
    await page.goto(BASE + '/alis/yeni');
    await pickParty('Tedarikçi', 'Deneme Tedarik');
    await addProduct('ALS-SIV');
    await page.getByText(/^son alış 5,00 EUR · \d{2}\.\d{2}\.\d{4} · Deneme Tedarik$/).waitFor();
    await page.waitForFunction(() => document.querySelector('input[aria-label="Birim fiyat"]').value === '5,00');
    // "KDV dahil" seçilince dokunulmamış öneri KDV dahile çevrilir (5,00 + %5 = 5,25); elle yazılan
    // fiyat biçim değişince olduğu gibi kalır.
    const mode = page.getByLabel('Birim fiyatlar', { exact: true });
    await mode.selectOption({ label: 'KDV dahil' });
    await page.getByText(/^son alış 5,25 EUR KDV dahil · \d{2}\.\d{2}\.\d{4} · Deneme Tedarik$/).waitFor();
    await page.waitForFunction(() => document.querySelector('input[aria-label="Birim fiyat (KDV dahil)"]')?.value === '5,25');
    await page.getByLabel('Birim fiyat (KDV dahil)', { exact: true }).fill('6');
    await mode.selectOption({ label: 'KDV hariç' });
    await page.waitForFunction(() => document.querySelector('input[aria-label="Birim fiyat"]')?.value === '6');
    // Kaydedilmemiş taslak bırakılmaz: silinir, listeye dönülür.
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await confirmBox().getByRole('button', { name: 'Sil', exact: true }).click();
    await page.waitForURL(/\/alis$/);
  });

  // 4. Sayım: yalnızca kendi ürünleri; bir eksik, bir fazla, bir yeni parti.
  await step('sayim-baslat', async () => {
    await page.goto(BASE + '/sayim');
    await page.getByText('Henüz sayım yok.').waitFor();
    await page.getByRole('button', { name: 'Yeni sayım' }).click();
    // "Yeni sayım" bölümü başlığın altında açılır.
    const panel = page.getByRole('region', { name: 'Yeni sayım' });
    await panel.getByLabel('Sayım tarihi').waitFor();
    await noDialog();
    await addProduct('ALS-PIP');
    await addProduct('ALS-SIV');
    await page.screenshot({ path: `${out}/buying-4a-yeni-sayim.png`, fullPage: true });
    await panel.getByRole('button', { name: 'Sayımı başlat' }).click();
    await page.waitForURL(/\/sayim\/[0-9a-f-]{36}$/);
    await page.getByText('2 satır · 0 eksik · 0 fazla').waitFor();
  });
  await step('sayim-farklar', async () => {
    // Pipet kayıtta 10, sayılan 9; sıvı kayıtta 7 (10 − 3 eşlenen), sayılan 8.
    await page.getByLabel(/Sayılan: Alış pipeti/).fill('9');
    await page.getByLabel(/Sayılan: Alış sıvısı/).fill('8');
    await page.getByText('2 satır · 1 eksik · 1 fazla').waitFor();
  });
  await step('sayim-ara-ve-suz', async () => {
    // Arama ve süzgeç satırları gizler, yazılanı silmez.
    await page.getByRole('searchbox', { name: 'Sayımda ara' }).fill('pipeti');
    await page.getByLabel(/Sayılan: Alış sıvısı/).waitFor({ state: 'hidden' });
    await page.getByLabel(/Sayılan: Alış pipeti/).waitFor();
    await page.getByRole('searchbox', { name: 'Sayımda ara' }).fill('');
    await page.getByLabel(/Sayılan: Alış sıvısı/).fill('7');
    await page.getByRole('button', { name: 'Farklı', exact: true }).click();
    await page.getByLabel(/Sayılan: Alış sıvısı/).waitFor({ state: 'hidden' });
    await page.getByRole('button', { name: 'Yeni parti', exact: true }).click();
    await page.getByText('Bu aramaya ve süzgece uyan satır yok.').waitFor();
    await page.getByRole('button', { name: 'Tümü', exact: true }).click();
    await page.getByLabel(/Sayılan: Alış sıvısı/).fill('8');
  });
  await step('sayim-yeni-parti', async () => {
    await addProduct('ALS-KAP');
    const card = page.locator('div.rounded-lg', { hasText: 'Sayımda bulunan yeni parti' });
    await card.getByLabel(/Sayılan/).fill('20');
    await card.getByLabel('SKT').fill('2027-06-01');
    // Yeni partinin maliyetleri eksikse ikisi birden söylenir.
    await page.getByRole('button', { name: 'Taslağı kaydet', exact: true }).click();
    await page.getByText('2 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    if (await card.getByText('Birim maliyeti yazın. Örnek: 12,50').count() !== 2) throw new Error('iki maliyet hatası yok');
    await card.getByLabel('Birim maliyet (TL)').fill('60');
    await card.getByLabel('Birim maliyet (EUR)').fill('1,2');
    await page.getByRole('button', { name: 'Taslağı kaydet', exact: true }).click();
    await page.getByText('Sayım kaydedildi.').waitFor();
  });
  await page.screenshot({ path: `${out}/buying-4-sayim.png`, fullPage: true });
  let countUrl;
  await step('sayim-taslagi-sil-onay-ister', async () => {
    countUrl = page.url();
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await confirmBox().getByText(/yazdığınız sayılan miktarlar kaybolur/).waitFor();
    await confirmBox().getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByLabel(/Sayılan: Alış pipeti/).waitFor();
    if (page.url() !== countUrl) throw new Error('taslak silindi');
  });
  await step('sayim-kesinlestir', async () => {
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    // Onay bölümü düğmelerin üstünde açılır; farkları ve geri alınamayacağını söyler.
    const panel = page.getByRole('region', { name: 'Sayımı kesinleştir' });
    await panel.getByText(/1 satırda eksik, 2 satırda fazla/).waitFor();
    await panel.getByText(/değiştirilemez ve iptal edilemez/).waitFor();
    await noDialog();
    await page.screenshot({ path: `${out}/buying-4b-sayim-onay.png`, fullPage: true });
    await panel.getByRole('button', { name: 'Kesinleştir', exact: true }).click();
    await page.getByText('Sayım kesinleşti; farklar stoğa işlendi.').waitFor();
    await page.getByText('kesinleşti', { exact: true }).waitFor();
    await page.goto(BASE + '/stok');
    await page.getByRole('cell', { name: /Alış kabı · ALS-KAP/ }).waitFor();
  });

  // 5. İmha ve iptali. Çıkış formu kendi sayfasındadır; kaydedince listeye dönülür.
  const issueCard = text => page.getByRole('list', { name: 'Hediye ve imha çıkışları' }).getByRole('listitem').filter({ hasText: text });
  await step('imha', async () => {
    await page.getByRole('link', { name: 'Hediye ve imha', exact: true }).click();
    await page.getByText('Henüz hediye ya da imha çıkışı yok.').waitFor();
    await page.getByRole('button', { name: 'Yeni çıkış' }).click();
    await page.waitForURL('**/stok-cikis/yeni');
    await page.getByRole('heading', { name: 'Yeni çıkış', level: 1 }).waitFor();
    await noDialog();
    await addProduct('ALS-PIP');
    // Hediye: kime verildiği seçilmedi ve partide olandan çok adet. İkisi birden, kendi yerinde
    // söylenir; kayıt açılmaz.
    await page.getByLabel(/Adet:/).first().fill('999');
    await page.getByRole('button', { name: 'Kaydet ve stoktan düş' }).click();
    await page.getByText('2 yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.').waitFor();
    await page.getByText('Hediyenin kime verildiğini seçin.').waitFor();
    await page.getByText(/^En çok \d+: partide \d+ adet var\.$/).waitFor();
    if (await page.getByRole('searchbox', { name: 'Kime verildi' }).getAttribute('aria-invalid') !== 'true') throw new Error('kime verildi işaretli değil');
    await page.screenshot({ path: `${out}/buying-5a-imha-formu.png`, fullPage: true });
    if ((await page.evaluate(async () => (await (await fetch('/api/v1/stock-issues')).json()).length)) !== 0) throw new Error('hatalı çıkış kaydedildi');
    // Düzeltilip yeniden basılır: kayıt kesinleşir, listeye dönülür.
    await page.getByRole('radio', { name: 'İmha' }).check();
    await page.getByLabel(/Adet:/).first().fill('2');
    await page.getByRole('button', { name: 'Kaydet ve stoktan düş' }).click();
    await page.getByText('Stoktan çıkış kaydedildi.').waitFor();
    await page.waitForURL(/\/stok-cikis$/);
    const card = issueCard('2 × Alış pipeti');
    await card.getByText('İmha', { exact: true }).waitFor();
    await card.getByText('kesinleşti', { exact: true }).waitFor();
    if (await page.getByText('taslak', { exact: true }).count()) throw new Error('düzeltilen çıkış taslak kaldı');
  });
  await page.screenshot({ path: `${out}/buying-5-imha.png`, fullPage: true });
  await step('imha-taslak-yeniden-denenir', async () => {
    // Kesinleşmeden kalan taslak listede işlemsiz durmaz: ne olduğunu söyler, yeniden denenir.
    await page.evaluate(async () => {
      const lot = (await (await fetch('/api/v1/stock?q=ALS-PIP')).json())[0].lot_id;
      const d = new Date().toISOString().slice(0, 10);
      const r = await fetch('/api/v1/stock-issues/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ kind: 'disposal', issued_on: d, recipient_id: null, notes: null, lines: [{ lot_id: lot, quantity: 500 }] }) });
      if (!r.ok) throw new Error(await r.text());
    });
    await page.reload();
    const draft = issueCard('500 × Alış pipeti');
    await draft.getByText('taslak', { exact: true }).waitFor();
    await draft.getByText(/Kaydedildi ama stoktan düşülemedi/).waitFor();
    await draft.getByRole('button', { name: 'Stoktan düş' }).click();
    await draft.getByRole('alert').filter({ hasText: /500 çıkarılamaz/ }).waitFor();
    if (await draft.getByRole('button', { name: 'İptal et' }).count()) throw new Error('taslakta İptal et görünüyor');
  });
  await step('imha-iptal', async () => {
    const card = issueCard('2 × Alış pipeti');
    await card.getByRole('button', { name: 'İptal et', exact: true }).click();
    // İptal bölümü kartın altında açılır.
    const panel = card.getByRole('region', { name: /çıkış iptal edilsin mi/ });
    await panel.getByText(/mal aynı partilere geri döner/).waitFor();
    await noDialog();
    await panel.getByLabel('Neden').fill('yanlış parti');
    await panel.getByRole('button', { name: 'Çıkışı iptal et' }).click();
    await page.getByText('Çıkış iptal edildi; stok geri döndü.').waitFor();
    await issueCard('2 × Alış pipeti').getByText('İptal nedeni: yanlış parti').waitFor();
    await issueCard('2 × Alış pipeti').getByText('iptal', { exact: true }).waitFor();
  });

  // 6. Değişiklik geçmişinde yeni kayıt türleri.
  await step('gecmis', async () => {
    await page.goto(BASE + '/gecmis');
    await page.getByText(/Alış girildi: Deneme Tedarik/).first().waitFor();
    await page.getByText(/İthalat malı geldi/).first().waitFor();
  });

  // Çalışan (maliyeti görmez, iptal edemez): sunucunun vermeyeceği sütun ve düğme gösterilmez.
  await step('calisan-izinleri', async () => {
    await page.evaluate(async () => {
      const roles = await (await fetch('/api/v1/roles')).json();
      const r = await fetch('/api/v1/users/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ username: 'ayse', display_name: 'Ayşe Kaya', role_id: roles.find(r => r.name === 'Çalışan').id, is_active: true, new_password: 'calisan-parola-1' }) });
      if (!r.ok) throw new Error(await r.text());
    });
    const emp = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
    emp.setDefaultTimeout(10000);
    watch(emp);
    await login(emp, 'ayse', 'calisan-parola-1');
    // /stok'ta maliyet sütunu yok ("—" dolu bir sütun gösterilmez).
    await emp.goto(BASE + '/stok');
    await emp.getByRole('columnheader', { name: 'Miktar' }).waitFor();
    await emp.getByRole('cell', { name: /Alış pipeti/ }).waitFor();
    if (await emp.getByRole('columnheader', { name: 'Birim maliyet' }).count()) throw new Error('maliyet sütunu görünüyor');
    if (await emp.getByRole('columnheader').count() !== 4) throw new Error('sütun sayısı: ' + await emp.getByRole('columnheader').count());
    const cells = await emp.getByRole('row').filter({ hasText: /^lot |^Parti/ }).first().getByRole('cell').count();
    if (cells !== 4) throw new Error('parti satırında hücre sayısı: ' + cells);
    await emp.screenshot({ path: `${out}/buying-5b-calisan-stok.png`, fullPage: true });
    // Kesinleşmiş alışta "İptal et" yok.
    await emp.goto(BASE + '/alis');
    await emp.getByRole('list', { name: 'Alış faturaları' }).getByRole('listitem').filter({ hasText: 'Fatura no INV-9' }).getByRole('link', { name: 'Deneme Tedarik' }).click();
    await emp.getByText('kesinleşti', { exact: true }).waitFor();
    if (await hasAction(emp, 'İptal et')) throw new Error('çalışan İptal et görüyor');
    await emp.close();
  });

  // 7. Telefon: sayım ve alış ekranı.
  const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  phone.setDefaultTimeout(10000);
  watch(phone);
  await step('telefon', async () => {
    await login(phone, 'ali', 'deneme-parola-1');
    await phone.goto(countUrl);
    await phone.getByText(/Sayım ·/).waitFor();
    await phone.getByLabel(/Sayılan: Alış pipeti/).waitFor();
    await phone.screenshot({ path: `${out}/buying-6-telefon-sayim.png`, fullPage: true });
    await phone.goto(BASE + '/alis/yeni');
    await phone.getByRole('searchbox', { name: 'Ürün ekle' }).waitFor();
    await phone.screenshot({ path: `${out}/buying-7-telefon-alis.png`, fullPage: true });
  });
  // Kart listeleri ve belge sayfaları veriyle de 390 px'e sığar (sayfa yatay kaymaz).
  await step('telefon-sigar', async () => {
    const pages = ['/alis', purchaseUrl, '/ithalat', fileUrl, '/stok', '/sayim', countUrl, '/stok-cikis', '/stok-cikis/yeni', '/bekleyen'];
    for (const [index, url] of pages.entries()) {
      await phone.goto(url.startsWith('http') ? url : BASE + url);
      await phone.getByRole('button', { name: 'Menü', exact: true }).waitFor();
      await phone.waitForLoadState('networkidle');
      await phone.waitForTimeout(150);
      await phone.screenshot({ path: `${out}/buying-8-telefon-${index}.png`, fullPage: true });
      const found = await overflow(phone);
      if (found) throw new Error(`${url} ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
      // "İşlemler" menüsü (alış faturasında başlık alt satıra kayar, düğme solda kalır) ekranın
      // içinde açılır.
      const outside = await actionsMenuOutside(phone);
      if (outside) throw new Error(`${url} "İşlemler" menüsü ekrandan taşıyor: ${JSON.stringify(outside)}`);
    }
    // Açılan bölümler de sığar: iptal bölümü (çıkış kartı) ve yeni sayım.
    await phone.goto(BASE + '/sayim');
    await phone.getByRole('button', { name: 'Yeni sayım' }).tap();
    await phone.getByRole('region', { name: 'Yeni sayım' }).waitFor();
    await phone.screenshot({ path: `${out}/buying-9-telefon-yeni-sayim.png`, fullPage: true });
    const found = await overflow(phone);
    if (found) throw new Error(`yeni sayım bölümü ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  // Konsoldaki beklenmedik hatalar da başarısızlıktır.
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
