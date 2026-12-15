// Teklif ve proforma (Faz 3 3.1): taslak → gönder → kabul → faturaya dönüştür; teklif stok
// düşürmez. Kopyala, ret, liste süzgeçleri ve telefon boyutunda görünüm. Onaylar ve küçük
// formlar pencere değil, sayfanın içinde açılan bölümlerdir. Veri: e2e/seed.sql.
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => {
      if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900));
      if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200));
    });
  };
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  watch(page);
  let failed = 0;
  const step = async (name, fn, on = page) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await on.screenshot({ path: `${out}/fail-quotes-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  // Eldeki stok: ürün kodu → toplam adet.
  const stock = p => p.evaluate(async () => {
    const lots = await (await fetch('/api/v1/stock')).json();
    const total = {};
    for (const lot of lots) total[lot.product_code] = (total[lot.product_code] || 0) + lot.quantity;
    return total;
  });
  const pdfOf = (p, url) => p.evaluate(async url => {
    const r = await fetch(url);
    const bytes = new Uint8Array(await r.arrayBuffer());
    return { status: r.status, type: r.headers.get('content-type'), magic: String.fromCharCode(...bytes.slice(0, 4)) };
  }, url);
  const expectPdf = async (p, url) => {
    const result = await pdfOf(p, url);
    if (result.status !== 200 || !result.type.startsWith('application/pdf') || result.magic !== '%PDF') throw new Error(JSON.stringify(result));
  };

  await login(page, 'ali', 'deneme-parola-1');
  // Çalışan kullanıcı.
  await page.evaluate(async () => {
    const roles = await (await fetch('/api/v1/roles')).json();
    const role = roles.find(r => r.name === 'Çalışan').id;
    await fetch('/api/v1/users/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ username: 'ayse', display_name: 'Ayşe Kaya', role_id: role, is_active: true, new_password: 'calisan-parola-1' }) });
  });
  const stockBefore = await stock(page);

  const productSearch = () => page.getByRole('searchbox', { name: 'Ürün ekle' });
  let quoteUrl;
  await step('new-quote', async () => {
    await page.getByRole('link', { name: 'Teklifler', exact: true }).click();
    await page.waitForURL('**/teklifler');
    // Boş liste sıradaki adımı söyler.
    await page.getByText('Henüz teklif yok.').waitFor();
    await page.getByText('"Yeni teklif" ile ilkini hazırlayın.').waitFor();
    await page.getByRole('button', { name: 'Yeni teklif' }).click();
    await page.waitForURL('**/teklifler/yeni');
    await page.getByRole('heading', { name: /Yeni teklif/ }).waitFor();
    const box = page.getByRole('searchbox', { name: 'Müşteri' });
    // Aranan müşteri yoksa cari formu yeni sekmede, unvan ve tür dolu açılır. Kaydedip dönünce
    // kutu yeni müşteriyi bulur; teklif sayfası olduğu gibi kalır.
    await box.fill('Kısa Yol & Kliniği');
    await page.getByText('"Kısa Yol & Kliniği" bulunamadı.').waitFor();
    // Klavyeyle de ulaşılır: Tab bağlantıya geçer, liste açık kalır.
    await box.press('Tab');
    await page.waitForTimeout(300);
    const shortcut = page.getByRole('link', { name: 'Yeni müşteri aç' });
    if (!(await shortcut.evaluate(link => link === document.activeElement))) throw new Error('Tab "Yeni müşteri aç"a geçmedi');
    const [form] = await Promise.all([page.context().waitForEvent('page'), shortcut.press('Enter')]);
    await form.getByRole('heading', { name: 'Yeni cari' }).waitFor();
    if (await form.getByLabel('Unvan').inputValue() !== 'Kısa Yol & Kliniği') throw new Error('unvan dolu gelmedi');
    if (!(await form.getByLabel('Müşteri', { exact: true }).isChecked())) throw new Error('"Müşteri" işaretli değil');
    if (await form.getByLabel('Tedarikçi', { exact: true }).isChecked()) throw new Error('"Tedarikçi" işaretli');
    await form.getByRole('button', { name: 'Kaydet' }).click();
    await form.getByText('Cari eklendi: Kısa Yol & Kliniği').waitFor();
    await form.close();
    await box.focus();
    await page.getByRole('option', { name: /Kısa Yol & Kliniği/ }).waitFor();
    await box.fill('ışık');
    await page.getByRole('option', { name: /Işık Tüp Bebek/ }).dispatchEvent('mousedown');
    await page.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]').placeholder.includes('Işık'));
    // Çoklu seçim (kutular) ve fiyat önerisi satış ekranındakiyle aynı.
    await productSearch().fill('DSH');
    await page.getByRole('option', { name: /100 MM DISH · Marka A · DSH-100/ }).getByRole('checkbox').check();
    await productSearch().fill('PIP');
    await page.getByRole('option', { name: /ICSI PIPET · PIP-1/ }).getByRole('checkbox').check();
    await page.getByRole('button', { name: 'Seçilenleri ekle (2)' }).click();
    await page.getByText('öneri 42,50 · liste fiyatı').waitFor();
    await page.getByText('öneri 12,75 · liste fiyatı').waitFor();
    await page.getByText('2 kalem').waitFor();
    // Teklifte parti seçimi yok.
    if (await page.getByRole('button', { name: 'Parti' }).count()) throw new Error('lot button visible');
    const qty = page.getByRole('textbox', { name: 'Miktar (adet)' });
    await qty.nth(0).fill('3');
    await qty.nth(1).fill('2');
    await page.getByRole('textbox', { name: 'İskonto %' }).nth(1).fill('10');
    await page.getByRole('textbox', { name: 'Not (teklife basılır)' }).fill('Teslim süresi siparişten sonra iki haftadır.');
    // 3 × 42,50 = 127,50; 2 × 12,75 − %10 = 22,95; KDV kalem bazında 6,38 + 1,15; toplam 157,98.
    await page.getByText('157,98 EUR').waitFor();
  });
  await step('unsaved-changes-guard', async () => {
    // Kaydedilmemiş taslaktan çıkılmak istenince program sorar; "Sayfada kal" taslağı korur.
    await page.getByRole('link', { name: '← Teklifler' }).click();
    const bar = page.getByRole('alertdialog', { name: 'Kaydedilmemiş değişiklikler' });
    await bar.getByRole('button', { name: 'Sayfada kal' }).click();
    await bar.waitFor({ state: 'detached' });
    await page.getByRole('heading', { name: /Yeni teklif/ }).waitFor();
    await page.getByText('2 kalem').waitFor();
  });
  await step('save-draft', async () => {
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.getByText('Taslak kaydedildi.').waitFor();
    await page.waitForFunction(() => /\/teklifler\/[0-9a-f-]{36}$/.test(location.pathname));
    quoteUrl = page.url();
    const href = await page.getByRole('link', { name: 'PDF ön izleme' }).getAttribute('href');
    await expectPdf(page, href);
    // Kaydedilen taslaktan çıkarken soru çıkmaz.
    await page.getByRole('link', { name: '← Teklifler' }).click();
    await page.waitForURL('**/teklifler');
    // Liste kartlarla: numara yerine "Taslak teklif" (durum rozeti tekrar edilmez), müşteri,
    // tür, tutar ve kalem sayısı kartta.
    const card = page.getByRole('listitem').filter({ hasText: 'Işık Tüp Bebek Merkezi' });
    await card.getByRole('link', { name: 'Taslak teklif' }).waitFor();
    if (await card.getByText('taslak', { exact: true }).count()) throw new Error('taslak iki kez yazıyor');
    for (const text of [/geçerlilik \d\d\.\d\d\.\d{4} · Teklif/, '157,98 EUR', '2 kalem']) await card.getByText(text, { exact: true }).waitFor();
    // Kartın tamamı teklifi açar.
    await card.click({ position: { x: 5, y: 5 } });
    await page.waitForURL(quoteUrl);
    await page.getByRole('heading', { name: /Taslak teklif/ }).waitFor();
  });
  await page.screenshot({ path: `${out}/quotes-1-taslak.png`, fullPage: true });

  await step('send', async () => {
    const mark = page.getByRole('button', { name: 'Gönderildi olarak işaretle…' });
    await mark.click();
    // Onay sayfanın içinde, işlem düğmelerinin üstünde açılır (pencere değil).
    const dlg = page.getByRole('region', { name: 'Teklif gönderildi olarak işaretlensin mi?' });
    // Önce işaretlenir, sonra numaralı PDF gönderilir: metin bu sırayı söyler.
    await dlg.getByText('Numaralı PDF için önce işaretleyin, sonra PDF\'i müşteriye gönderin.').waitFor();
    await dlg.getByText(/numara alacak ve bundan sonra değiştirilemeyecek/).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('modal window opened');
    // Bölüm açıkken çubuktaki düğme gizlidir; "Vazgeç" geri getirir.
    if (await mark.count()) throw new Error('bar button still visible');
    await page.screenshot({ path: `${out}/quotes-1b-gonderme-onayi.png`, fullPage: true });
    await dlg.getByRole('button', { name: 'Vazgeç' }).click();
    await dlg.waitFor({ state: 'detached' });
    await page.getByRole('heading', { name: /Taslak teklif/ }).waitFor();
    await mark.click();
    await dlg.getByRole('button', { name: 'Gönderildi olarak işaretle' }).click();
    await page.getByText('Gönderildi olarak işaretlendi: TK-2026-0001').waitFor();
    await page.getByRole('heading', { name: /Teklif TK-2026-0001/ }).waitFor();
    await page.getByText('gönderildi', { exact: true }).waitFor();
    await page.getByText(/Gönderildi: \d\d\.\d\d\.\d{4} \d\d:\d\d · Ali Yılmaz/).waitFor();
    await expectPdf(page, await page.getByRole('link', { name: 'PDF', exact: true }).getAttribute('href'));
    // Gönderilmiş teklifin düzenleme alanı yok.
    if (await page.getByRole('button', { name: 'Taslağı kaydet' }).count()) throw new Error('editor still open');
  });
  await page.screenshot({ path: `${out}/quotes-2-gonderildi.png`, fullPage: true });

  await step('accept', async () => {
    await page.getByRole('button', { name: 'Kabul edildi' }).click();
    await page.getByText('Kabul edildi olarak işaretlendi.').waitFor();
    await page.getByText('kabul edildi', { exact: true }).waitFor();
    await page.getByText(/Karar: Kabul edildi/).waitFor();
  });

  let invoiceUrl;
  await step('convert-to-invoice', async () => {
    await page.getByRole('button', { name: 'Faturaya dönüştür' }).click();
    // Tarih bölümü düğmelerin altında, sayfanın içinde açılır.
    const dlg = page.getByRole('region', { name: 'Faturaya dönüştür' });
    await dlg.getByText(/taslak satış faturası açılır/).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('modal window opened');
    const today = await page.evaluate(() => { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`; });
    const date = await dlg.getByLabel('Fatura tarihi').inputValue();
    if (date !== today) throw new Error('invoice date ' + date);
    await page.screenshot({ path: `${out}/quotes-2b-donusturme.png`, fullPage: true });
    await dlg.getByRole('button', { name: 'Taslak faturayı aç' }).click();
    await page.getByText('Taslak fatura açıldı; kontrol edip kesin.').waitFor();
    await page.waitForFunction(() => /\/satis\/[0-9a-f-]{36}$/.test(location.pathname));
    invoiceUrl = page.url();
    await page.getByRole('heading', { name: /Taslak fatura/ }).waitFor();
    await page.getByRole('link', { name: 'TK-2026-0001' }).waitFor();
    // Kalemler, miktarlar, fiyatlar, iskonto ve para birimi aynı.
    await page.getByText('100 MM DISH · DSH-100').waitFor();
    await page.getByText('ICSI PIPET · PIP-1').waitFor();
    const qty = page.getByRole('textbox', { name: 'Miktar (adet)' });
    const price = page.getByRole('textbox', { name: 'Birim fiyat' });
    const discount = page.getByRole('textbox', { name: 'İskonto %' });
    const values = [await qty.nth(0).inputValue(), await qty.nth(1).inputValue(), await price.nth(0).inputValue(),
      await price.nth(1).inputValue(), await discount.nth(0).inputValue(), await discount.nth(1).inputValue()];
    if (JSON.stringify(values) !== JSON.stringify(['3', '2', '42,50', '12,75', '', '10'])) throw new Error(JSON.stringify(values));
    await page.getByText('157,98 EUR').waitFor();
    await page.getByText('2 / 15 kalem').waitFor();
    // Partiler kesinleşirken seçilir.
    await page.getByText("SKT'si en yakın partiden").first().waitFor();
  });
  await page.screenshot({ path: `${out}/quotes-3-taslak-fatura.png`, fullPage: true });

  await step('no-stock-moved', async () => {
    const after = await stock(page);
    if (JSON.stringify(after) !== JSON.stringify(stockBefore)) throw new Error(JSON.stringify({ stockBefore, after }));
    const entries = await page.evaluate(async () => (await fetch('/api/v1/audit?entity_type=quote')).json());
    if (!entries.entries.some(e => e.action === 'invoice')) throw new Error('no audit');
  });

  await step('quote-invoiced', async () => {
    await page.getByRole('link', { name: 'TK-2026-0001' }).click();
    await page.getByRole('heading', { name: /Teklif TK-2026-0001/ }).waitFor();
    await page.getByText('faturalandı', { exact: true }).waitFor();
    await page.getByRole('link', { name: 'Taslak fatura' }).waitFor();
    if (await page.getByRole('button', { name: 'Faturaya dönüştür' }).count()) throw new Error('convert still offered');
    // İkinci dönüştürme reddedilir.
    const id = quoteUrl.split('/').pop();
    const status = await page.evaluate(async id => (await fetch(`/api/v1/quotes/${id}/invoice`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ id: crypto.randomUUID() }),
    })).status, id);
    if (status !== 409) throw new Error('second conversion ' + status);
  });

  let copyUrl;
  await step('copy-and-reject', async () => {
    await page.getByRole('button', { name: 'Kopyala' }).click();
    await page.getByText('Kopya taslak olarak açıldı.').waitFor();
    await page.getByRole('heading', { name: /Taslak teklif/ }).waitFor();
    await page.getByText('2 kalem').waitFor();
    copyUrl = page.url();
    await page.getByRole('combobox', { name: 'Tür' }).selectOption('proforma');
    await page.getByRole('button', { name: 'Gönderildi olarak işaretle…' }).click();
    await page.getByRole('region', { name: 'Proforma gönderildi olarak işaretlensin mi?' }).getByRole('button', { name: 'Gönderildi olarak işaretle' }).click();
    await page.getByText('Gönderildi olarak işaretlendi: PF-2026-0001').waitFor();
    // "Düzenle": gönderilen teklifin yeni sürümü taslak olarak açılır; silinen taslak teklifi
    // değiştirmez.
    await page.getByRole('button', { name: 'Düzenle' }).click();
    await page.getByText('Yeni sürüm taslak olarak açıldı.').waitFor();
    await page.getByText('Bu taslak PF-2026-0001 teklifinin yeni sürümüdür', { exact: false }).waitFor();
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Sil', exact: true }).click();
    await page.waitForURL('**/teklifler');
    await page.goto(copyUrl);
    await page.getByText('gönderildi', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Reddedildi' }).click();
    // Neden bölümü düğmelerin altında açılır; "Vazgeç" hiçbir şeyi değiştirmez.
    const dlg = page.getByRole('region', { name: 'Reddedildi olarak işaretle' });
    await dlg.getByRole('button', { name: 'Vazgeç' }).click();
    await dlg.waitFor({ state: 'detached' });
    await page.getByText('gönderildi', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Reddedildi' }).click();
    await dlg.getByRole('textbox').fill('Fiyat yüksek bulundu');
    await dlg.getByRole('button', { name: 'Reddedildi olarak işaretle' }).click();
    await page.getByText('Reddedildi olarak işaretlendi.').waitFor();
    await page.getByText('Ret nedeni: Fiyat yüksek bulundu').waitFor();
    if (await page.getByRole('button', { name: 'Faturaya dönüştür' }).count()) throw new Error('rejected convertible');
    await page.getByRole('button', { name: 'Kabul edildi' }).waitFor();
  });

  await step('delete-draft-asks', async () => {
    // Taslak silinmeden önce onay penceresiyle sorulur; "Vazgeç" taslağı korur, "Sil" siler.
    await page.getByRole('button', { name: 'Kopyala' }).click();
    await page.getByRole('heading', { name: /Taslak proforma/ }).waitFor();
    const draftUrl = page.url();
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    const ask = page.getByRole('alertdialog', { name: 'Onay' });
    await ask.getByText(/Bu taslak silinecek; geri getirilemez/).waitFor();
    await ask.getByRole('button', { name: 'Vazgeç' }).click();
    await ask.waitFor({ state: 'detached' });
    if (page.url() !== draftUrl) throw new Error('left the draft: ' + page.url());
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await ask.getByRole('button', { name: 'Sil', exact: true }).click();
    await page.getByText('Taslak silindi.').waitFor();
    await page.waitForURL('**/teklifler');
    const status = await page.evaluate(async url => (await fetch('/api/v1/quotes/' + url.split('/').pop())).status, draftUrl);
    if (status !== 404) throw new Error('draft still there: ' + status);
  });

  await step('list-filters', async () => {
    await page.goto(BASE + '/teklifler');
    await page.getByRole('link', { name: 'TK-2026-0001' }).waitFor();
    await page.getByRole('link', { name: 'PF-2026-0001' }).waitFor();
    await page.getByText('2 teklif').waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('invoiced');
    await page.getByText('1 teklif').waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('');
    await page.getByRole('combobox', { name: 'Tür' }).selectOption('proforma');
    await page.getByText('1 teklif').waitFor();
    await page.getByRole('link', { name: 'PF-2026-0001' }).waitFor();
    await page.getByRole('combobox', { name: 'Tür' }).selectOption('');
    await page.getByRole('searchbox', { name: 'Tekliflerde ara' }).fill('tk-2026');
    await page.getByText('1 teklif').waitFor();
    // Kartta bütün bilgiler: numara, durum, müşteri, tarih · geçerlilik · tür, tutar, kalem.
    const card = page.getByRole('listitem').filter({ hasText: 'TK-2026-0001' });
    for (const text of ['faturalandı', 'Işık Tüp Bebek Merkezi', /^\d\d\.\d\d\.\d{4} · geçerlilik \d\d\.\d\d\.\d{4} · Teklif$/, '157,98 EUR', '2 kalem']) await card.getByText(text, { exact: true }).waitFor();
    // Süzgeç her şeyi gizlerse liste bunu söyler; "Süzgeci temizle" aramayı ve süzgeçleri boşaltır.
    await page.getByRole('combobox', { name: 'Tür' }).selectOption('proforma');
    await page.getByText('Bu aramaya ve süzgece uyan teklif yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('2 teklif').waitFor();
    if (await page.getByRole('combobox', { name: 'Tür' }).inputValue() !== '') throw new Error('kind filter not cleared');
    if (await page.getByRole('searchbox', { name: 'Tekliflerde ara' }).inputValue() !== '') throw new Error('search not cleared');
    await page.getByRole('searchbox', { name: 'Tekliflerde ara' }).fill('ışık');
    await page.getByText('2 teklif').waitFor();
  });
  await page.screenshot({ path: `${out}/quotes-4-liste.png`, fullPage: true });

  await step('global-search', async () => {
    await page.goto(BASE + '/');
    await page.getByRole('button', { name: 'Çıkış' }).waitFor();
    await page.keyboard.press('/');
    await page.keyboard.type('PF-2026');
    await page.getByRole('option', { name: /PF-2026-0001 · Işık Tüp Bebek Merkezi/ }).waitFor();
    await page.keyboard.press('Enter');
    await page.getByRole('heading', { name: /Proforma PF-2026-0001/ }).waitFor();
  });

  await step('invoice-shows-quote-after-posting', async () => {
    await page.goto(invoiceUrl);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const dlg = page.getByRole('region', { name: 'Faturayı kes' });
    await dlg.getByRole('checkbox').check();
    await dlg.getByRole('button', { name: 'Faturayı kes' }).click();
    await page.getByText('Fatura kesildi: KM-2026-00001').waitFor();
    await page.getByText('Tekliften:').waitFor();
    await page.getByRole('link', { name: 'TK-2026-0001' }).waitFor();
    // Stok fatura kesilince düşer.
    const after = await stock(page);
    if (after['DSH-100'] !== stockBefore['DSH-100'] - 3 || after['PIP-1'] !== stockBefore['PIP-1'] - 2) throw new Error(JSON.stringify({ stockBefore, after }));
  });

  // Telefon: çalışan teklifi açar, okur, kabul edebilir.
  const phone = await (await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })).newPage();
  watch(phone);
  await step('phone-view', async () => {
    await login(phone, 'ayse', 'calisan-parola-1');
    await phone.goto(quoteUrl);
    await phone.getByRole('heading', { name: /Teklif TK-2026-0001/ }).waitFor();
    await phone.getByText('100 MM DISH').first().waitFor();
    await phone.getByText('3 × 42,50 · KDV %5').waitFor();
    await phone.getByText('Genel toplam').waitFor();
    await phone.getByRole('link', { name: 'KM-2026-00001' }).waitFor();
    const overflow = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (overflow > 0) throw new Error('horizontal overflow ' + overflow);
  }, phone);
  await phone.screenshot({ path: `${out}/quotes-5-telefon.png`, fullPage: true });
  await step('phone-employee-decides', async () => {
    await phone.goto(copyUrl);
    await phone.getByRole('heading', { name: /Proforma PF-2026-0001/ }).waitFor();
    await phone.getByRole('button', { name: 'Kabul edildi' }).click();
    await phone.getByText('Kabul edildi olarak işaretlendi.').waitFor();
    await phone.getByRole('button', { name: 'Faturaya dönüştür' }).waitFor();
    const overflow = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (overflow > 0) throw new Error('horizontal overflow ' + overflow);
  }, phone);
  await phone.screenshot({ path: `${out}/quotes-6-telefon-proforma.png`, fullPage: true });
  await step('phone-list', async () => {
    await phone.goto(BASE + '/teklifler');
    await phone.getByRole('link', { name: 'PF-2026-0001' }).waitFor();
    await phone.getByText('2 teklif').waitFor();
    const overflow = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (overflow > 0) throw new Error('horizontal overflow ' + overflow);
  }, phone);
  await phone.screenshot({ path: `${out}/quotes-7-telefon-liste.png`, fullPage: true });
  await step('phone-editor-bar', async () => {
    // Telefonda işlem çubuğu ekranın altında, tek satırdır: iki düğme yan yana durur.
    // Cari sayfasından açılan teklif (`?cari=`) müşteriyi seçili getirir.
    await phone.goto(BASE + '/teklifler/yeni?cari=01900000-0000-7000-8000-0000000000c1');
    await phone.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]')?.placeholder.includes('Işık'));
    const save = phone.getByRole('button', { name: 'Taslağı kaydet' });
    const mark = phone.getByRole('button', { name: 'Gönderildi olarak işaretle…' });
    await mark.waitFor();
    const [a, b] = [await save.boundingBox(), await mark.boundingBox()];
    if (Math.abs(a.y - b.y) > 2) throw new Error(`action bar wraps: ${a.y} vs ${b.y}`);
    if (b.y + b.height > 844) throw new Error(`action bar below the screen: ${b.y}`);
    await phone.getByRole('button', { name: 'Taslağı sil' }).waitFor();
    const overflow = await phone.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (overflow > 0) throw new Error('horizontal overflow ' + overflow);
  }, phone);
  await phone.screenshot({ path: `${out}/quotes-8-telefon-editor.png` });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
