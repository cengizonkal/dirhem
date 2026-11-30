// Verileri sil: sayfa silinecekleri sayar; düğme "sil" ve parola yazılınca açılır; yanlış
// parolada hiçbir şey silinmez; doğru parolayla kayıtlar silinir, kullanıcı oturumda kalır.
// Veri: e2e/seed.sql. Her senaryo kendi veritabanında koşar (run.sh).
const { chromium, exe, BASE, out, overflow } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  let failed = 0;
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-erase-${name}.png`, fullPage: true }); }
  };
  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  const products = () => page.evaluate(async () => (await (await fetch('/api/v1/products')).json()).length);
  const button = () => page.getByRole('button', { name: 'Bütün verileri sil' });

  await step('summary', async () => {
    await page.goto(BASE + '/verileri-sil');
    await page.getByRole('heading', { name: 'Silinecek kayıtlar' }).waitFor();
    await page.locator('#silinecek-baslik + ul').getByText('Ürünler', { exact: true }).waitFor();
    if (!(await button().isDisabled())) throw new Error('düğme baştan açık');
    await page.getByLabel('Onay için "sil" yazın').fill('SİL');
    if (!(await button().isDisabled())) throw new Error('parolasız açık');
    await page.getByLabel('Parolanız').fill('yanlış-parola');
    if (await button().isDisabled()) throw new Error('düğme açılmadı');
    await page.screenshot({ path: `${out}/verileri-sil-1.png`, fullPage: true });
  });

  await step('wrong password', async () => {
    const before = await products();
    await button().click();
    await page.getByText('Parola hatalı.').waitFor();
    const after = await products();
    if (!before || after !== before) throw new Error(`ürün sayısı ${before} → ${after}`);
  });

  await step('erase', async () => {
    await page.getByLabel('Parolanız').fill('deneme-parola-1');
    await button().click();
    await page.getByRole('heading', { name: 'Bütün veriler silindi' }).waitFor();
    await page.getByText(/dirhem-silmeden-once-\d{8}-\d{6}\.dump/).waitFor();
    if ((await products()) !== 0) throw new Error('ürünler silinmedi');
    await page.screenshot({ path: `${out}/verileri-sil-2.png`, fullPage: true });
    // Bağlantı sayfayı baştan yükler; oturum açık kalır.
    await page.getByRole('link', { name: 'Aktarıma git' }).click();
    await page.waitForURL(BASE + '/aktarim');
    await page.getByRole('button', { name: 'Çıkış' }).waitFor();
  });

  await step('history', async () => {
    await page.goto(BASE + '/gecmis');
    await page.getByText(/Bütün veriler silindi\. Silmeden önceki yedek: dirhem-silmeden-once-/).waitFor();
  });

  await step('phone', async () => {
    const phone = await browser.newPage({ viewport: { width: 390, height: 844 } });
    await phone.context().addCookies(await context.cookies());
    await phone.goto(BASE + '/verileri-sil');
    await phone.getByRole('button', { name: 'Bütün verileri sil' }).waitFor();
    const extra = await overflow(phone);
    if (extra) throw new Error('yatay taşma: ' + JSON.stringify(extra));
    await phone.screenshot({ path: `${out}/verileri-sil-3-telefon.png`, fullPage: true });
    await phone.close();
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems));
  if (failed || problems.length) process.exit(1);
})();
