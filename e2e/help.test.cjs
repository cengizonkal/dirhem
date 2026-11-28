// Sayfa içi yardım: her sayfada üst çubuktaki "Yardım" düğmesi o sayfanın kendi yardımını açar
// (ne işe yarar, nasıl kullanılır). Panel sağdan kayarak açılır ve pencere (modal) değildir:
// geniş ekranda sayfa daralır, panel yanında durur; telefonda ekranı kaplar. Başka sayfaya
// geçince ya da Esc ile kapanır. Telefonda kullanıcı adı ve "Çıkış" açılan menüdedir.
// Veri: e2e/seed.sql.
const { chromium, exe, BASE, out, PAGES, overflow } = require('./lib.cjs');

const GENERAL = 'Dirhem nasıl kullanılır';

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-help-${name.replace(/[^a-z0-9]+/gi, '-')}.png`, fullPage: true }); }
  };
  const login = async p => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', 'ali');
    await p.fill('input[name=password]', 'deneme-parola-1');
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Yardım', exact: true }).waitFor();
  };
  const helpButton = p => p.getByRole('button', { name: 'Yardım', exact: true });
  const panel = p => p.locator('#yardim');

  await login(page);
  const reports = await page.evaluate(async () => (await (await fetch('/api/v1/reports')).json()));
  const keys = (Array.isArray(reports) ? reports : reports.groups?.flatMap(g => g.reports) ?? [])
    .map(r => r.key).filter(Boolean);
  const pages = PAGES.concat(['/tahsilat/yeni', '/odemeler/yeni', '/baski-denemesi', `/raporlar/${keys[0]}`]);

  // Her sayfanın kendi konusu vardır: başlık genel konu değildir, en az iki adım yazar.
  const titles = new Map();
  for (const url of pages) {
    await step(url, async () => {
      await page.goto(BASE + url);
      await helpButton(page).click();
      await panel(page).waitFor();
      const title = (await panel(page).getByRole('heading', { level: 2 }).innerText()).replace(/^Yardım\s*/, '').trim();
      if (!title || title === GENERAL) throw new Error('sayfanın kendi yardımı yok');
      const steps = await panel(page).locator('ol > li').count();
      if (steps < 2) throw new Error(`adım sayısı ${steps}`);
      if (await helpButton(page).getAttribute('aria-expanded') !== 'true') throw new Error('düğme açık görünmüyor');
      titles.set(url, title);
    });
  }

  await step('ayri-konular', async () => {
    // Liste ile belge sayfası, tahsilat ile ödeme ayrı anlatılır.
    for (const [a, b] of [['/satis', '/satis/yeni'], ['/cariler', '/cariler/yeni'], ['/tahsilat', '/odemeler'], ['/urunler', '/stok']]) {
      if (titles.get(a) === titles.get(b)) throw new Error(`${a} ile ${b} aynı konu: ${titles.get(a)}`);
    }
  });

  await step('ac-kapat', async () => {
    await page.goto(BASE + '/satis');
    await helpButton(page).click();
    await panel(page).getByRole('heading', { name: 'Nasıl kullanılır' }).waitFor();
    if (await page.getByRole('dialog').count()) throw new Error('yardım pencere (dialog) olarak açıldı');
    // Panel sağ kenarda; geniş ekranda sayfa daralır, başlık ve "Yardım" düğmesi örtülmez.
    await page.waitForTimeout(300);
    const box = await panel(page).boundingBox();
    if (Math.round(box.x + box.width) !== 1280) throw new Error(`panel sağ kenarda değil: ${JSON.stringify(box)}`);
    const title = await page.getByRole('heading', { name: 'Satış faturaları', level: 1 }).boundingBox();
    const button = await helpButton(page).boundingBox();
    if (title.x + title.width > box.x || button.x + button.width > box.x) throw new Error('panel sayfanın üstünü örtüyor');
    // Açılınca odak panelde.
    if (await page.evaluate(() => !document.activeElement?.closest('#yardim'))) throw new Error('odak panele geçmedi');
    await page.screenshot({ path: `${out}/help-1-satis.png` });
    await panel(page).getByRole('button', { name: 'Yardımı kapat' }).first().click();
    await panel(page).waitFor({ state: 'detached' });
    if (await helpButton(page).getAttribute('aria-expanded') !== 'false') throw new Error('düğme kapalı görünmüyor');
    // Düğmenin kendisi de kapatır.
    await helpButton(page).click();
    await panel(page).waitFor();
    await helpButton(page).click();
    await panel(page).waitFor({ state: 'detached' });
    // Esc kapatır; odak "Yardım" düğmesine döner.
    await helpButton(page).click();
    await panel(page).waitFor();
    await page.keyboard.press('Escape');
    await panel(page).waitFor({ state: 'detached' });
    if (await page.evaluate(() => document.activeElement?.id) !== 'yardim-dugmesi') throw new Error('odak düğmeye dönmedi');
  });

  await step('sayfa-degisince-kapanir', async () => {
    await page.goto(BASE + '/satis');
    await helpButton(page).click();
    await panel(page).waitFor();
    // İlgili sayfa bağlantısı o sayfaya götürür; yardım kapanır.
    await panel(page).getByRole('link', { name: 'Teslimat', exact: true }).click();
    await page.waitForURL('**/teslimat');
    await panel(page).waitFor({ state: 'detached' });
    await helpButton(page).click();
    await panel(page).getByRole('heading', { level: 2, name: /Teslimat/ }).waitFor();
  });

  await step('ayni-belgede-acik-kalir', async () => {
    // Taslak kaydedilince adres /satis/yeni'den /satis/{id}'ye döner; konu aynıdır, yardım açık kalır.
    await page.goto(BASE + '/satis/yeni');
    await helpButton(page).click();
    await panel(page).waitFor();
    await page.getByRole('searchbox', { name: 'Müşteri' }).fill('ışık');
    await page.getByRole('option', { name: /Işık Tüp Bebek/ }).dispatchEvent('mousedown');
    await page.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]').placeholder.includes('Işık'));
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.waitForURL(/\/satis\/[0-9a-f-]{36}$/);
    await panel(page).waitFor();
    await page.screenshot({ path: `${out}/help-2-fatura.png`, fullPage: true });
  });

  await step('bilinmeyen-adres', async () => {
    await page.goto(BASE + '/boyle-bir-sayfa-yok');
    await helpButton(page).click();
    await panel(page).getByRole('heading', { level: 2, name: new RegExp(GENERAL) }).waitFor();
  });

  // Telefon: üst çubukta menü, arama ve "Yardım"; kullanıcı ve "Çıkış" açılan menüde.
  const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  phone.on('pageerror', e => problems.push('pageerror (telefon): ' + e.message));
  await step('telefon', async () => {
    await login(phone);
    await phone.goto(BASE + '/satis/yeni');
    const search = await phone.getByRole('combobox', { name: 'Genel arama' }).boundingBox();
    if (!search || search.width < 150) throw new Error(`arama kutusu dar: ${search && search.width}`);
    await helpButton(phone).click();
    await panel(phone).waitFor();
    await phone.waitForTimeout(300);
    const found = await overflow(phone);
    if (found) throw new Error(`yardım açıkken sayfa ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
    // Telefonda panel ekranı kaplar; uzun metin panelin içinde kayar, kapatma düğmesi yerinde kalır.
    const box = await panel(phone).boundingBox();
    if (Math.round(box.x) !== 0 || Math.round(box.width) !== 390 || Math.round(box.height) !== 800) throw new Error(`panel ekrana oturmuyor: ${JSON.stringify(box)}`);
    await phone.screenshot({ path: `${out}/help-3-telefon.png` });
    await panel(phone).locator('ol').evaluate(el => el.closest('.overflow-y-auto').scrollTo(0, 10000));
    await panel(phone).getByRole('button', { name: 'Yardımı kapat' }).click();
    await panel(phone).waitFor({ state: 'detached' });
    await phone.getByRole('button', { name: 'Menü', exact: true }).click();
    const menu = phone.getByRole('navigation', { name: 'Ana menü' });
    await menu.getByText('Ali Yılmaz').waitFor();
    await phone.screenshot({ path: `${out}/help-4-telefon-menu.png` });
    await menu.getByRole('button', { name: 'Çıkış' }).click();
    await phone.locator('input[name=username]').waitFor();
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
