// Eski faturalar: liste, süzgeçler, ayrıntı, cari kartından bağlantı, genel arama.
// Veri: e2e/seed.sql ve e2e/legacy.seed.sql.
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
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-legacy-${name}.png`, fullPage: true }); }
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('list-and-totals', async () => {
    await page.getByRole('link', { name: 'Eski faturalar' }).click();
    await page.waitForURL('**/eski-faturalar');
    await page.getByRole('link', { name: 'KM-2026-00143' }).waitFor();
    await page.getByRole('link', { name: 'GEC-0007' }).waitFor();
    // İptal edilen toplama girmez.
    await page.getByText('3 fatura (1 iptal) · geçerlilerin toplamı: 1.050,00 EUR + 5.250,00 TRY').waitFor();
    // Liste kartlarla: numara, durum, müşteri, tarih · matbu no, tutar ve kalem sayısı kartta.
    const cancelled = page.getByRole('listitem').filter({ hasText: 'KM-2026-00150' });
    for (const text of ['iptal', 'Işık Tüp Bebek Merkezi', '09.04.2026 · matbu no 205', '210,00 EUR', '0 kalem']) await cancelled.getByText(text, { exact: true }).waitFor();
    const card = page.getByRole('listitem').filter({ hasText: 'KM-2026-00143' });
    for (const text of ['05.03.2026 · matbu no 201', '1.050,00 EUR', '2 kalem']) await card.getByText(text, { exact: true }).waitFor();
    // Matbu no'su olmayan faturada yalnızca tarih yazar.
    await page.getByRole('listitem').filter({ hasText: 'GEC-0007' }).getByText('20.01.2026', { exact: true }).waitFor();
  });
  await page.screenshot({ path: `${out}/legacy-1-liste.png`, fullPage: true });

  await step('filters', async () => {
    await page.getByRole('searchbox', { name: 'Eski faturalarda ara' }).fill('kartı olmayan');
    await page.getByText('1 fatura · geçerlilerin toplamı: 5.250,00 TRY').waitFor();
    await page.getByRole('searchbox', { name: 'Eski faturalarda ara' }).fill('');
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('cancelled');
    await page.getByText('1 fatura (1 iptal)').waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('');
    await page.getByText('3 fatura (1 iptal)').waitFor();
    // Süzgeç her şeyi gizlerse liste bunu söyler; "Süzgeci temizle" aramayı ve süzgeçleri boşaltır.
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('cancelled');
    await page.getByRole('searchbox', { name: 'Eski faturalarda ara' }).fill('kartı olmayan');
    await page.getByText('Bu aramaya ve süzgece uyan eski fatura yok.').waitFor();
    await page.getByRole('button', { name: 'Süzgeci temizle' }).click();
    await page.getByText('3 fatura (1 iptal)').waitFor();
    if (await page.getByRole('combobox', { name: 'Durum' }).inputValue() !== '') throw new Error('status filter not cleared');
    if (await page.getByRole('searchbox', { name: 'Eski faturalarda ara' }).inputValue() !== '') throw new Error('search not cleared');
  });

  await step('detail', async () => {
    // Kartın tamamı faturayı açar.
    await page.getByRole('listitem').filter({ hasText: 'KM-2026-00143' }).click({ position: { x: 5, y: 5 } });
    await page.getByRole('heading', { name: 'Eski fatura KM-2026-00143' }).waitFor();
    await page.getByRole('link', { name: '100 MM DISH · DSH-100' }).waitFor();
    await page.getByText('ürün kartı eşlenemedi').waitFor();
    // Fiyatı eski kayıtta olan kalemde fiyat, olmayanda "—" yazar.
    await page.getByRole('row').filter({ hasText: '100 MM DISH' }).getByText('38,50', { exact: true }).waitFor();
    await page.getByRole('row').filter({ hasText: 'toplu stok' }).getByText('—', { exact: true }).first().waitFor();
    await page.getByText('1.050,00 EUR').waitFor();
    await page.getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
    // Sözlük: alanın adı "Matbu no".
    await page.getByText('Matbu no', { exact: true }).waitFor();
    if (await page.getByText('Matbu numara').count()) throw new Error('old label "Matbu numara"');
  });
  await page.screenshot({ path: `${out}/legacy-2-ayrinti.png`, fullPage: true });

  await step('customer-filter', async () => {
    await page.getByRole('link', { name: 'Bu müşterinin eski faturaları' }).click();
    await page.waitForURL('**/eski-faturalar?cari=*');
    await page.getByText('2 fatura (1 iptal) · geçerlilerin toplamı: 1.050,00 EUR').waitFor();
    if (await page.getByRole('link', { name: 'GEC-0007' }).count()) throw new Error('other customer listed');
    // Hangi carinin faturaları olduğu başlığın altında yazar.
    await page.getByText(/Yalnızca bu carinin faturaları:/).getByRole('link', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
    await page.getByRole('link', { name: 'Tüm müşteriler' }).waitFor();
    // Eski faturası olmayan caride liste bunu söyler.
    await page.goto(BASE + '/eski-faturalar?cari=01900000-0000-7000-8000-00000000ffff');
    await page.getByText('Bu carinin eski faturası yok.').waitFor();
    await page.getByRole('main').getByRole('link', { name: 'Tüm müşteriler' }).last().click();
    await page.getByText('3 fatura (1 iptal)').waitFor();
  });

  await step('party-card-link', async () => {
    await page.goto(BASE + '/cariler/01900000-0000-7000-8000-0000000000c1');
    // Carinin sayfasındaki bağlantı; menüdeki aynı adlı bağlantıyla karışmasın.
    await page.getByRole('main').getByRole('link', { name: 'Eski faturalar' }).click();
    await page.waitForURL('**/eski-faturalar?cari=01900000-0000-7000-8000-0000000000c1');
    await page.getByRole('link', { name: 'KM-2026-00150' }).waitFor();
  });

  await step('global-search', async () => {
    const box = page.getByPlaceholder('Ara ( / )');
    await box.fill('205');
    await page.getByRole('option', { name: /KM-2026-00150 · matbu no 205/ }).waitFor();
    await box.press('Enter');
    await page.getByRole('heading', { name: 'Eski fatura KM-2026-00150' }).waitFor();
    await page.getByText('İptal nedeni: Yanlış müşteri').waitFor();
  });
  await page.screenshot({ path: `${out}/legacy-3-arama-iptal.png`, fullPage: true });

  // Yeni faturada fiyat geçmişi, öneriyle aynı kaynaktan: eski faturanın fiyatı da listededir.
  await step('price-history', async () => {
    await page.goto(BASE + '/satis/yeni?cari=01900000-0000-7000-8000-0000000000c1');
    await page.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]')?.placeholder.includes('Işık'));
    await page.getByRole('searchbox', { name: 'Ürün ekle' }).fill('DSH');
    await page.getByRole('option', { name: /100 MM DISH/ }).click();
    await page.getByText('öneri 38,50 · son fatura 05.03.2026').waitFor();
    await page.getByRole('button', { name: 'Fiyat geçmişi' }).click();
    const row = page.getByRole('row').filter({ hasText: 'KM-2026-00143' });
    await row.getByText('eski fatura', { exact: true }).waitFor();
    await row.getByRole('cell', { name: '05.03.2026', exact: true }).waitFor();
    if (await row.getByRole('link', { name: 'KM-2026-00143' }).getAttribute('href') !== '/eski-faturalar/01900000-0000-7000-8000-0000000000e1') throw new Error('eski fatura bağlantısı');
  });
  await page.screenshot({ path: `${out}/legacy-4-fiyat-gecmisi.png`, fullPage: true });

  await step('in-sales-list', async () => {
    // Satış faturaları listesi eski faturaları da gösterir: "eski program" rozetiyle, en altta.
    await page.goto(BASE + '/satis');
    const card = page.getByRole('listitem').filter({ hasText: 'KM-2026-00143' });
    await card.getByText('eski program', { exact: true }).waitFor();
    await page.getByText(/eski programdan 3 fatura/).waitFor();
    // İptal süzgeci eski faturanın iptalini de gösterir; taslak süzgecinde eski fatura yoktur.
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('cancelled');
    await page.getByRole('link', { name: 'KM-2026-00150' }).waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('draft');
    await page.getByRole('link', { name: 'KM-2026-00150' }).waitFor({ state: 'detached' });
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('');
    // Kart eski faturayı açar.
    await card.click({ position: { x: 5, y: 5 } });
    await page.waitForURL('**/eski-faturalar/*');
  });
  await page.goto(BASE + '/satis');
  await page.getByText(/eski programdan 3 fatura/).waitFor();
  await page.screenshot({ path: `${out}/legacy-satis-listesi.png`, fullPage: true });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
