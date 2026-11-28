// Yedek sayfası: "Yedeği indir" veritabanının yedeğini dosya olarak kaydeder (pg_dump biçimi);
// sayfa telefonda da sığar.
const fs = require('fs');
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  let failed = 0;
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, acceptDownloads: true });
  const page = await context.newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-backup-${name}.png`, fullPage: true }); }
  };
  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('download', async () => {
    await page.goto(BASE + '/yedek');
    await page.getByRole('heading', { name: 'Gece yedeği' }).waitFor();
    await page.getByText('Bu kurulumda gece yedeği yok.').waitFor();
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('link', { name: 'Yedeği indir' }).click(),
    ]);
    const name = download.suggestedFilename();
    if (!/^dirhem-\d{8}-\d{6}\.dump$/.test(name)) throw new Error('dosya adı: ' + name);
    const file = await download.path();
    const head = fs.readFileSync(file).subarray(0, 5).toString('latin1');
    if (head !== 'PGDMP') throw new Error('yedek dosyası değil: ' + head);
    await page.getByText('Yedek hazırlanıyor.').waitFor();
    await page.screenshot({ path: `${out}/yedek-1.png`, fullPage: true });
  });

  await step('phone', async () => {
    const phone = await browser.newPage({ viewport: { width: 390, height: 844 } });
    await phone.context().addCookies(await context.cookies());
    await phone.goto(BASE + '/yedek');
    await phone.getByRole('link', { name: 'Yedeği indir' }).waitFor();
    await phone.screenshot({ path: `${out}/yedek-2-telefon.png`, fullPage: true });
    await phone.close();
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems));
  if (failed || problems.length) process.exit(1);
})();
