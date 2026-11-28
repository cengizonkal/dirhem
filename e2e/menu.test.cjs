// Sol menü: gruplar kapalı başlar (Satış açık), gidilen sayfanın grubu açılır, açık gruplar
// hatırlanır, izin olmayan satır görünmez; telefonda menü düğmeyle açılır ve gidince kapanır.
process.env.E2E_MENU_DEFAULT = '1';
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-menu-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  const menu = p => p.getByRole('navigation', { name: 'Ana menü' });
  const group = (p, name) => menu(p).getByRole('button', { name });

  await login(page, 'ali', 'deneme-parola-1');

  await step('defaults', async () => {
    if (await group(page, 'Satış').getAttribute('aria-expanded') !== 'true') throw new Error('Satış kapalı');
    if (await group(page, 'Alış').getAttribute('aria-expanded') !== 'false') throw new Error('Alış açık');
    await menu(page).getByRole('link', { name: 'Satış faturaları', exact: true }).waitFor();
    if (await menu(page).getByRole('link', { name: 'Alış faturaları' }).isVisible()) throw new Error('kapalı grubun satırı görünüyor');
  });
  await page.screenshot({ path: `${out}/menu-1-ilk.png` });

  await step('toggle-and-remember', async () => {
    await group(page, 'Raporlar ve ay sonu').click();
    await menu(page).getByRole('link', { name: 'Haftalık özet' }).click();
    await page.waitForURL('**/haftalik-ozet');
    await group(page, 'Satış').click();
    if (await menu(page).getByRole('link', { name: 'Satış faturaları', exact: true }).isVisible()) throw new Error('Satış kapanmadı');
    await page.reload();
    await page.getByRole('button', { name: 'Çıkış' }).waitFor();
    if (await group(page, 'Satış').getAttribute('aria-expanded') !== 'false') throw new Error('kapalı grup hatırlanmadı');
    if (await group(page, 'Raporlar ve ay sonu').getAttribute('aria-expanded') !== 'true') throw new Error('açık grup hatırlanmadı');
  });

  await step('current-page-opens-its-group', async () => {
    await page.goto(BASE + '/ithalat');
    await menu(page).getByRole('link', { name: 'İthalat dosyaları' }).waitFor();
    const current = await menu(page).getByRole('link', { name: 'İthalat dosyaları' }).getAttribute('aria-current');
    if (current !== 'page') throw new Error('etkin satır işaretli değil: ' + current);
  });
  await page.screenshot({ path: `${out}/menu-2-ithalat.png` });

  const atHome = u => new URL(u).pathname === '/';
  await step('logo-goes-home', async () => {
    await menu(page).getByRole('link', { name: 'Dirhem', exact: true }).click();
    await page.waitForURL(atHome);
  });

  // Çalışan: izin isteyen satırlar (personel, kullanıcılar…) görünmez; Ayarlar'da yalnızca
  // baskı denemesi kalır.
  const employee = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  await step('permissions', async () => {
    await page.evaluate(async () => {
      const roles = await (await fetch('/api/v1/roles')).json();
      await fetch('/api/v1/users/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ username: 'ayse', display_name: 'Ayşe Kaya', role_id: roles.find(r => r.name === 'Çalışan').id, is_active: true, new_password: 'calisan-parola-1' }) });
    });
    await login(employee, 'ayse', 'calisan-parola-1');
    await group(employee, 'Cariler ve para').click();
    await group(employee, 'Ayarlar').click();
    if (await menu(employee).getByRole('link', { name: 'Personel' }).count()) throw new Error('personel görünüyor');
    if (await menu(employee).getByRole('link', { name: 'Kullanıcılar' }).count()) throw new Error('kullanıcılar görünüyor');
    await menu(employee).getByRole('link', { name: 'Baskı denemesi' }).waitFor();
  });
  await employee.screenshot({ path: `${out}/menu-3-calisan.png` });

  const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  await step('phone', async () => {
    await login(phone, 'ali', 'deneme-parola-1');
    await phone.getByRole('button', { name: 'Menü', exact: true }).click();
    await menu(phone).getByRole('link', { name: 'Satış faturaları', exact: true }).click();
    await phone.waitForURL('**/satis');
    // Menü kayarak kapanır: hemen bakılırsa hâlâ ekranda olabilir, kapanması beklenir.
    await phone.waitForFunction(() => document.querySelector('nav[aria-label="Ana menü"]').getBoundingClientRect().right <= 0, null, { timeout: 3000 })
      .catch(() => { throw new Error('menü kapanmadı'); });
  });
  await phone.screenshot({ path: `${out}/menu-4-telefon.png` });

  // Telefonda üst çubuktaki logo da, açılan menünün başındaki logo da ana sayfaya götürür.
  await step('phone-logo', async () => {
    await phone.getByRole('banner').getByRole('link', { name: 'Ana sayfa' }).click();
    await phone.waitForURL(atHome);
    await phone.goto(BASE + '/satis');
    await phone.getByRole('button', { name: 'Menü', exact: true }).click();
    await menu(phone).getByRole('link', { name: 'Dirhem', exact: true }).click();
    await phone.waitForURL(atHome);
    await phone.waitForFunction(() => document.querySelector('nav[aria-label="Ana menü"]').getBoundingClientRect().right <= 0, null, { timeout: 3000 })
      .catch(() => { throw new Error('menü kapanmadı'); });
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
