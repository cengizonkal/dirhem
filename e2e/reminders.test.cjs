// Vade hatırlatmaları ve tekrarlayan giderler (Faz 5 3.1, 3.2): ana sayfa kartı, hatırlatma
// sayfası (müşteri kartı, WhatsApp/ara/kopyala, hatırlatıldı, ertele, bugüne al), tekrarlayan
// giderden tek adımda masraf fişi (bölüm kartın altında açılır), onaylı "Bu dönemi atla",
// giderlerdeki "Tekrarlayan" sekmesi (formlar satırın altında), firma ayarlarındaki kural ve
// telefon boyutunda (390 × 800) hatırlatma sayfası.
// Veri: e2e/seed.sql, e2e/reminders.seed.sql (müşteri telefonu) ve betiğin API ile açtığı
// kayıtlar (iki fatura, çek, kasa, kira şablonu).
const { chromium, exe, BASE, out } = require('./lib.cjs');

const DAY = 86400000;
const iso = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const daysFromToday = n => iso(new Date(Date.now() + n * DAY));
const PHONE = { viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 };
const MONTHS = ['Ocak', 'Şubat', 'Mart', 'Nisan', 'Mayıs', 'Haziran', 'Temmuz', 'Ağustos', 'Eylül', 'Ekim', 'Kasım', 'Aralık'];

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900)); if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  watch(page);
  let failed = 0;
  let current = page;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await current.screenshot({ path: `${out}/fail-reminders-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  const shot = (name, p = page) => p.screenshot({ path: `${out}/reminders-${name}.png`, fullPage: true });
  const toast = (re, p = page) => p.getByRole('status').filter({ hasText: re }).first().waitFor({ timeout: 8000 });
  const api = (p, method, url, body) => p.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
    return t ? JSON.parse(t) : null;
  }, [method, url, body]);
  const fits = async p => {
    const extra = await p.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (extra > 1) throw new Error(`sayfa ${extra} px taşıyor`);
  };

  await login(page, 'ali', 'deneme-parola-1');

  // Deneme verisi: vadesi 5 gün sonra ve 10 gün önce dolan iki fatura, 2 gün sonra vadesi
  // gelen çek, TL kasa ve bugün ödenecek kira şablonu.
  const now = new Date();
  const thisMonth = `${MONTHS[now.getMonth()]} ${now.getFullYear()}`;
  const data = await page.evaluate(async ([soon, late, lateIssued, chequeDue, start, day]) => {
    const call = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const t = await r.text();
      if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
      return t ? JSON.parse(t) : null;
    };
    const uuid = () => crypto.randomUUID();
    const customer = '01900000-0000-7000-8000-0000000000c1';
    const sale = async (date, due, quantity) => {
      const id = uuid();
      await call('PUT', '/api/v1/sales-invoices/' + id, { customer_id: customer, invoice_date: date, due_date: due, currency: 'EUR', lines: [{ id: uuid(), product_id: '01900000-0000-7000-8000-0000000000a3', description: 'KÜLTÜR BESİYERİ', quantity, unit_price: '100', discount_percent: '0', vat_percent: '16' }] });
      const preview = await call('GET', `/api/v1/sales-invoices/${id}/preview`);
      return (await call('POST', `/api/v1/sales-invoices/${id}/post`, { form_no: preview.suggested_form_no })).invoice_no;
    };
    const today = new Date();
    const todayIso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
    const lateNo = await sale(lateIssued, late, 1);
    const soonNo = await sale(todayIso, soon, 2);
    const payment = uuid();
    await call('PUT', '/api/v1/payments/' + payment, {
      direction: 'in', party_id: customer, payment_date: todayIso, method: 'cheque', money_account_id: null,
      cheque: { cheque_no: '445566', bank_name: 'İş Bankası', drawer: null, due_date: chequeDue },
      currency: 'EUR', amount: '300', allocations: [],
    });
    await call('POST', `/api/v1/payments/${payment}/post`, {});
    const till = uuid();
    await call('PUT', '/api/v1/money-accounts/' + till, { kind: 'cash', name: 'Merkez kasa', currency: 'TRY', iban: null, is_active: true });
    // Kasa eksiye düşemez: önce işletme sahibi kasaya para koyar (80 gün önce).
    const funded = new Date(Date.now() - 80 * 86400000);
    await call('PUT', '/api/v1/owner-movements/' + uuid(), {
      moved_on: `${funded.getFullYear()}-${String(funded.getMonth() + 1).padStart(2, '0')}-${String(funded.getDate()).padStart(2, '0')}`,
      money_account_id: till, direction: 'deposit', amount: '100000', notes: null,
    });
    const categories = await call('GET', '/api/v1/expense-categories');
    const rent = uuid();
    await call('PUT', '/api/v1/recurring-expenses/' + rent, {
      category_id: categories.find(c => c.name === 'Kira').id, description: 'Dükkân kirası', payee_id: null,
      money_account_id: till, currency: 'TRY', net_amount: '15000', vat_percent: '0', vat_amount: null,
      vat_deductible: true, frequency: 'monthly', day_of_month: day, starts_on: start, ends_on: null,
      is_active: true, notes: null,
    });
    return { lateNo, soonNo, rent };
  }, [daysFromToday(5), daysFromToday(-10), daysFromToday(-40), daysFromToday(2), iso(new Date(now.getFullYear(), now.getMonth(), 1)), now.getDate()]);

  await step('home-card', async () => {
    await page.goto(BASE + '/');
    const card = page.locator('section', { has: page.getByRole('heading', { name: 'Bugünkü hatırlatmalar' }) });
    // Vadesi geçen alacak "Vadesi geçen alacaklar" kartında: bu kart onu ikinci kez göstermez.
    await card.getByText('1 alacak · 1 çek · 1 gider').waitFor();
    await card.getByText('Vadesi geçen 1 alacak "Vadesi geçen alacaklar" kartında.').waitFor();
    if (await card.getByText(`Fatura ${data.lateNo}`, { exact: false }).count()) throw new Error('vadesi geçen alacak iki kartta');
    const overdue = page.locator('section', { has: page.getByRole('heading', { name: 'Vadesi geçen alacaklar' }) });
    if (!/^\/satis\/[0-9a-f-]{36}$/.test(await overdue.getByRole('link', { name: data.lateNo }).getAttribute('href'))) throw new Error('vadesi geçen satır faturaya bağlanmıyor');
    // Satır kendi kaydını açar.
    await card.getByText(`Dükkân kirası · ${thisMonth}`).waitFor();
    if (await card.getByRole('link', { name: `Dükkân kirası · ${thisMonth}` }).getAttribute('href') !== '/giderler?sekme=tekrarlayan') throw new Error('gider satırı şablona bağlanmıyor');
    await shot('1-ana-sayfa');
  });

  await step('page', async () => {
    await page.getByRole('link', { name: 'Hatırlatmalar', exact: true }).first().click();
    await page.waitForURL('**/hatirlatmalar');
    await page.getByRole('heading', { name: 'Hatırlatmalar' }).waitFor();
    // Müşterinin iki faturası tek kartta; vadesi geçen kırmızı.
    const card = page.locator('article', { has: page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }) });
    await card.getByText(`Fatura ${data.lateNo}`).waitFor();
    await card.getByText(`Fatura ${data.soonNo}`).waitFor();
    await card.getByText('10 gün geçti').waitFor();
    await card.getByText('5 gün kaldı').waitFor();
    const href = await card.getByRole('link', { name: 'WhatsApp' }).getAttribute('href');
    if (!href.startsWith('https://wa.me/905331234567?text=')) throw new Error(href);
    const text = decodeURIComponent(href.split('text=')[1]);
    for (const part of ['Sayın Işık Tüp Bebek Merkezi', data.lateNo, data.soonNo, '116,00 EUR', '232,00 EUR', 'Toplam: 348,00 EUR', 'dikkate almayınız']) {
      if (!text.includes(part)) throw new Error(`mesajda "${part}" yok: ${text}`);
    }
    const tel = await card.getByRole('link', { name: /^Ara/ }).getAttribute('href');
    if (tel !== 'tel:+905331234567') throw new Error(tel);
    const pdf = await card.getByRole('link', { name: 'Ekstre PDF' }).getAttribute('href');
    const type = await page.evaluate(async u => (await fetch(u)).headers.get('content-type'), pdf);
    if (!/pdf/.test(type || '')) throw new Error('ekstre PDF gelmedi: ' + type);
    await card.getByRole('button', { name: 'Metni gör' }).click();
    const shown = await card.getByRole('textbox', { name: 'Mesaj metni' }).inputValue();
    if (shown !== text) throw new Error('metin ile WhatsApp mesajı farklı');
    await page.getByRole('article').filter({ hasText: 'Çek 445566 · İş Bankası' }).getByText('2 gün kaldı').waitFor();
    await page.getByRole('article').filter({ hasText: `Dükkân kirası · ${thisMonth}` }).getByText('bugün').waitFor();
    await shot('2-hatirlatmalar');
  });

  await step('reminded', async () => {
    const card = page.locator('article', { has: page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }) });
    await card.getByRole('button', { name: 'Hatırlatıldı' }).click();
    await toast(/Hatırlatıldı olarak işaretlendi/);
    await card.waitFor({ state: 'detached' });
    await page.getByText('Ertelenen ve hatırlatılanlar (2)').waitFor();
  });

  await step('snooze-cheque', async () => {
    const card = page.getByRole('article').filter({ hasText: 'Çek 445566' });
    await card.getByRole('button', { name: 'Ertele…' }).click();
    await card.getByRole('button', { name: '1 hafta sonra' }).click();
    await card.getByLabel('Not').fill('Bankaya cuma verilecek');
    await shot('3-ertele');
    await card.getByRole('button', { name: 'Ertele', exact: true }).click();
    await toast(/Hatırlatma ertelendi/);
    await card.waitFor({ state: 'detached' });
    await page.getByText('Ertelenen ve hatırlatılanlar (3)').click();
    await page.getByText(/ertelendi \(\d\d\.\d\d\.\d{4}\) · Bankaya cuma verilecek/).waitFor();
    await shot('4-ertelenenler');
  });

  await step('recurring-expense', async () => {
    const card = page.getByRole('article').filter({ hasText: `Dükkân kirası · ${thisMonth}` });
    await card.getByRole('button', { name: 'Fişi kes…' }).click();
    // Fiş bölümü pencere değildir: hatırlatma kartının hemen altında açılır.
    const panel = page.getByRole('region', { name: 'Masraf fişini kes' });
    await panel.getByText(`Dükkân kirası · ${thisMonth}`).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('fiş penceresi açıldı');
    const below = await card.evaluate(el => el.nextElementSibling?.getAttribute('aria-label'));
    if (below !== 'Masraf fişini kes') throw new Error('fiş bölümü kartın altında değil: ' + below);
    const amount = panel.getByLabel('Tutar (KDV hariç, TL)');
    if (await amount.inputValue() !== '15.000,00') throw new Error('şablon tutarı gelmedi: ' + await amount.inputValue());
    await amount.fill('15.500,00');
    await panel.getByText('Toplam: 15.500,00 TRY').waitFor();
    await shot('5-fisi-kes');
    await panel.getByRole('button', { name: 'Fişi kes', exact: true }).click();
    await toast(/Masraf fişi kesildi/);
    await card.waitFor({ state: 'detached' });
    const expenses = await api(page, 'GET', '/api/v1/expenses');
    const rent = expenses.find(e => e.description === `Dükkân kirası · ${thisMonth}`);
    if (!rent || rent.gross_amount !== '15500.00' || rent.category_name !== 'Kira') throw new Error(JSON.stringify(rent));
    await page.getByText('Bugün hatırlatılacak bir şey yok.').waitFor();
  });

  // "Bu dönemi atla" arayüzden geri alınamaz: onay ister.
  await step('skip-needs-confirmation', async () => {
    const template = await api(page, 'GET', '/api/v1/recurring-expenses/' + data.rent);
    await api(page, 'PUT', '/api/v1/recurring-expenses/' + crypto.randomUUID(), {
      category_id: template.category_id, description: 'İnternet aboneliği', payee_id: null,
      money_account_id: template.money_account_id, currency: 'TRY', net_amount: '900', vat_percent: '0', vat_amount: null,
      vat_deductible: true, frequency: 'monthly', day_of_month: template.day_of_month, starts_on: template.starts_on,
      ends_on: null, is_active: true, notes: null,
    });
    await page.reload();
    const card = page.getByRole('article').filter({ hasText: 'İnternet aboneliği' });
    await card.getByRole('button', { name: 'Ertele…' }).click();
    await card.getByRole('button', { name: 'Bu dönemi atla' }).click();
    const confirm = card.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText(/bir daha hatırlatılmayacak\. Geri alınamaz\./).waitFor();
    await shot('5b-donemi-atla-onay');
    // Vazgeçince dönem atlanmaz; kart yerinde durur.
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await confirm.waitFor({ state: 'detached' });
    await card.getByRole('button', { name: 'Bu dönemi atla' }).click();
    await card.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Dönemi atla' }).click();
    await toast(/Bu dönem atlandı/);
    await card.waitFor({ state: 'detached' });
    await page.getByText('Bugün hatırlatılacak bir şey yok.').waitFor();
    const expenses = await api(page, 'GET', '/api/v1/expenses');
    if (expenses.some(e => e.description.startsWith('İnternet aboneliği'))) throw new Error('atlanan dönem için fiş kesildi');
  });

  await step('templates-tab', async () => {
    await page.goto(BASE + '/giderler?sekme=tekrarlayan');
    const templates = page.getByRole('list', { name: 'Tekrarlayan gider şablonları' });
    const row = templates.getByRole('listitem').filter({ hasText: 'Dükkân kirası' });
    await row.getByText(/son fiş .* 15\.500,00 TRY/).waitFor();
    // Yeni şablon formu düğmenin altında açılır.
    await page.getByRole('button', { name: 'Yeni şablon' }).click();
    const form = page.getByRole('region', { name: 'Yeni şablon' });
    if (await page.getByRole('dialog').count()) throw new Error('şablon penceresi açıldı');
    await form.getByLabel('Kategori').locator('option', { hasText: 'Elektrik' }).waitFor({ state: 'attached' });
    await form.getByLabel('Açıklama').fill('Elektrik faturası');
    const category = await form.getByLabel('Kategori').evaluate(s => [...s.options].find(o => o.textContent === 'Elektrik').value);
    await form.getByLabel('Kategori').selectOption(category);
    const till = form.getByLabel('Ödenecek hesap');
    await till.locator('option', { hasText: 'Merkez kasa' }).waitFor({ state: 'attached' });
    await till.selectOption({ label: 'Merkez kasa (TRY)' });
    await form.getByLabel('Tutar (KDV hariç)').fill('1.000,00');
    await form.getByLabel('KDV %').fill('20');
    // Ödeme günü iki hafta sonradır: sabit gün, o gün koşan testte bugünün işi olurdu.
    await form.getByLabel('Ayın kaçında').fill(String(new Date(Date.now() + 14 * DAY).getDate()));
    await form.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Şablon kaydedildi/);
    const electricity = templates.getByRole('listitem').filter({ hasText: 'Elektrik faturası' });
    await electricity.getByText('1.200,00 TRY').waitFor();
    // "Düzenle" formu şablonun satırının altında açar; kullanım işareti "Aktif".
    await electricity.getByRole('button', { name: 'Düzenle' }).click();
    const edit = electricity.getByRole('region', { name: 'Şablonu düzenle' });
    await edit.getByLabel('Aktif').waitFor();
    await shot('6-tekrarlayan-giderler');
    await edit.getByRole('button', { name: 'Vazgeç' }).click();
    await edit.waitFor({ state: 'detached' });
    // "Fişi kes…" de satırın altında açılır (aynı anda bir bölüm).
    await electricity.getByRole('button', { name: 'Fişi kes…' }).click();
    await electricity.getByRole('region', { name: 'Masraf fişini kes' }).getByText(/Elektrik faturası ·/).waitFor();
    await row.getByRole('button', { name: 'Düzenle' }).click();
    await row.getByRole('region', { name: 'Şablonu düzenle' }).waitFor();
    if (await page.getByRole('region', { name: 'Masraf fişini kes' }).count()) throw new Error('iki bölüm birden açık');
  });

  await step('settings', async () => {
    await page.goto(BASE + '/ayarlar');
    await page.getByRole('heading', { name: 'Vade hatırlatmaları' }).waitFor();
    const field = page.getByLabel('Alacak: vadesine kaç gün kala');
    if (await field.inputValue() !== '7') throw new Error('varsayılan 7 değil');
    // Alanın adı ipucunu da içerir; "unvanın" geçen başka alanla karışmasın.
    await page.getByRole('textbox', { name: /^Unvan/ }).fill('Deneme Laboratuvar Ltd.');
    await field.fill('10');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await toast(/Firma ayarları kaydedildi/);
    const saved = await api(page, 'GET', '/api/v1/settings');
    if (saved.receivable_days_before !== 10 || saved.cheque_days_before !== 3) throw new Error(JSON.stringify(saved));
    await page.getByRole('heading', { name: 'Vade hatırlatmaları' }).scrollIntoViewIfNeeded();
    await shot('7-ayarlar');
  });

  // Telefon boyutunda: menüden hatırlatmalar; ertelenen müşteri "Bugüne al" ile geri gelir.
  const phone = await (await browser.newContext(PHONE)).newPage();
  watch(phone);
  current = phone;
  await step('phone', async () => {
    await login(phone, 'ali', 'deneme-parola-1');
    await phone.getByRole('button', { name: 'Menü', exact: true }).click();
    await phone.getByRole('navigation', { name: 'Ana menü' }).getByRole('link', { name: 'Hatırlatmalar' }).click();
    await phone.waitForURL('**/hatirlatmalar');
    await phone.getByText('Bugün hatırlatılacak bir şey yok.').waitFor();
    await phone.getByText('Ertelenen ve hatırlatılanlar (3)').click();
    const row = phone.locator('li', { hasText: `Fatura ${data.lateNo}` });
    await row.getByRole('button', { name: 'Bugüne al' }).click();
    const card = phone.locator('article', { has: phone.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }) });
    await card.getByText(`Fatura ${data.lateNo}`).waitFor();
    await card.getByRole('link', { name: 'WhatsApp' }).waitFor();
    await fits(phone);
    await shot('8-telefon', phone);
    await card.getByRole('button', { name: 'Ertele…' }).click();
    await card.getByRole('button', { name: 'Yarın' }).click();
    await fits(phone);
    await shot('9-telefon-ertele', phone);
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
