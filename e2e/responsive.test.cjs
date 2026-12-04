// Mobil uyum: bütün sayfalar telefon genişliğinde (390 px, dokunmatik) açılır ve sayfa yatay
// kaymaz. Geniş tablolar kendi kutusunda kayabilir; sayfanın kendisi ekrana sığmalıdır.
// Telefona özel ekran gerekmez (25.11.2026 kararı); normal web arayüzü duyarlıdır.
// Veri: e2e/seed.sql.
const { chromium, exe, BASE, out, PAGES, overflow: overflowOf, actionsMenuOutside } = require('./lib.cjs');

const PHONE = { viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 };

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext(PHONE)).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); }
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Menü', exact: true }).waitFor();

  const reports = await page.evaluate(async () => (await (await fetch('/api/v1/reports')).json()));
  const keys = (Array.isArray(reports) ? reports : reports.groups?.flatMap(g => g.reports) ?? [])
    .map(r => r.key).filter(Boolean);
  const pages = PAGES.concat(keys.map(k => `/raporlar/${k}`));

  const overflow = () => overflowOf(page);

  for (const url of pages) {
    await step(url, async () => {
      await page.goto(BASE + url);
      await page.getByRole('button', { name: 'Menü', exact: true }).waitFor();
      await page.waitForLoadState('networkidle');
      await page.waitForTimeout(150);
      const found = await overflow();
      const name = url === '/' ? 'ana' : url.slice(1).replace(/[/?=&]/g, '-');
      await page.screenshot({ path: `${out}/mobil-${name}.png`, fullPage: true });
      if (found) throw new Error(`sayfa ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
      // Sağ üstteki "İşlemler" menüsü (varsa) açılınca ekranın içinde kalır.
      const outside = await actionsMenuOutside(page);
      if (outside) throw new Error(`"İşlemler" menüsü ekrandan taşıyor: ${JSON.stringify(outside)}`);
      // Yardım paneli açıkken de sayfa ekrana sığar.
      await page.getByRole('button', { name: 'Yardım', exact: true }).click();
      await page.locator('#yardim').waitFor();
      const withHelp = await overflow();
      if (withHelp) throw new Error(`yardım açıkken sayfa ${withHelp.extra} px taşıyor: ${JSON.stringify(withHelp.widest)}`);
    });
  }

  // Menü telefonda düğmeyle açılır ve bir sayfaya gidince kapanır.
  await step('menu', async () => {
    await page.goto(BASE + '/');
    await page.getByRole('button', { name: 'Menü', exact: true }).click();
    await page.getByRole('navigation', { name: 'Ana menü' }).getByRole('link', { name: 'Cariler', exact: true }).click();
    await page.waitForURL(/\/cariler/);
    if (await overflow()) throw new Error('menü açıkken sayfa taşıyor');
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
