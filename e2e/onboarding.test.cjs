// İlk kurulum: kullanıcısı olmayan boş kurulumda ilk yönetici tarayıcıdan açılır. Sonra kurulum
// sihirbazı firma bilgilerini, logoyu, kuralları, fatura önekini ve kasa-banka hesaplarını
// kaydeder. Giriş ekranı ve menü firmanın adını ve logosunu gösterir.
// Veri: yok. `run.sh` bu senaryoda yönetici açmaz ve `seed.sql` yüklemez.
const path = require('path');
const { chromium, exe, BASE, out, overflow } = require('./lib.cjs');

const LOGO = path.join(__dirname, '..', 'crates', 'print', 'tests', 'data', 'logo-genis.png');
const YEAR = new Date().getFullYear();

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-onboarding-${name}.png`, fullPage: true }); }
  };
  const next = name => page.getByRole('button', { name });
  // Parola kutuları: etiketleri ipucunu da içerdiği için sırayla seçilir.
  const passwords = page.locator('input[type=password]');
  const menu = page.getByRole('navigation', { name: 'Ana menü' });

  await step('first-admin', async () => {
    await page.goto(BASE + '/');
    await page.getByRole('heading', { name: 'Hoş geldiniz' }).waitFor();
    if (await page.getByRole('button', { name: 'Giriş yap' }).count()) throw new Error('giriş formu da görünüyor');
    await page.getByLabel('Adınız').fill('Ayşe Kaya');
    // Kullanıcı adı görünen addan önerilir.
    const username = await page.getByLabel('Kullanıcı adı').inputValue();
    if (username !== 'ayse') throw new Error(`önerilen kullanıcı adı: ${username}`);
    await passwords.nth(0).fill('kisa');
    await passwords.nth(1).fill('kisa');
    await next('Yöneticiyi aç ve devam et').click();
    await page.getByText('Parola en az 10 karakter olmalı.').waitFor();
    await page.screenshot({ path: `${out}/onboarding-1-ilk-yonetici.png`, fullPage: true });
    await passwords.nth(0).fill('ilk-yonetici-1');
    await passwords.nth(1).fill('ilk-yonetici-1');
    await next('Yöneticiyi aç ve devam et').click();
    await page.waitForURL('**/kurulum');
    await page.getByRole('heading', { name: 'Kurulum', level: 1 }).waitFor();
    await page.getByRole('button', { name: 'Çıkış' }).last().waitFor();
  });

  await step('company', async () => {
    await page.getByRole('heading', { name: 'Adım 1/6: Firma bilgileri' }).waitFor();
    // Unvansız kayıt istemcide durur.
    await next('Kaydet ve devam →').click();
    await page.getByText('Unvanı yazın.').waitFor();
    await page.getByLabel(/^Unvan/).fill('Örnek Medikal Ticaret Ltd.');
    await page.getByLabel('Kısa ad').fill('Örnek Medikal');
    await page.getByLabel('Vergi dairesi').fill('Lefkoşa');
    await page.getByLabel('Vergi numarası').fill('MŞ 12345');
    await page.getByLabel('E-posta').fill('ofis');
    await next('Kaydet ve devam →').click();
    await page.getByText('E-posta adresini ad@firma.com biçiminde yazın.').waitFor();
    await page.getByLabel('E-posta').fill('ofis@ornek.com');
    await next('Kaydet ve devam →').click();
    await page.waitForURL('**/kurulum?adim=2');
    // Menü firmanın kısa adını gösterir; sekmenin başlığı da.
    await menu.getByText('Örnek Medikal', { exact: true }).waitFor();
    await page.waitForFunction(() => document.title === 'Kurulum – Örnek Medikal · Dirhem')
      .catch(async () => { throw new Error(`sekme başlığı: ${await page.title()}`); });
  });

  await step('logo', async () => {
    await page.getByRole('heading', { name: 'Adım 2/6: Logo' }).waitFor();
    await page.getByText('Logo yok').waitFor();
    await page.setInputFiles('input[type=file]', LOGO);
    await page.getByRole('img', { name: 'Firma logosu' }).waitFor();
    await page.getByText('Logo kaydedildi.').waitFor();
    const src = await menu.locator('img').first().getAttribute('src');
    if (!src || !src.startsWith('/api/v1/branding/logo')) throw new Error(`menüdeki logo: ${src}`);
    await page.screenshot({ path: `${out}/onboarding-2-logo.png`, fullPage: true });
    await next('Devam →').click();
    await page.waitForURL('**/kurulum?adim=3');
  });

  await step('rules', async () => {
    await page.getByRole('heading', { name: 'Adım 3/6: Kur, KDV ve uyarılar' }).waitFor();
    await page.getByLabel('Kur türü').selectOption('selling');
    await page.getByLabel('Faturada en çok kalem').fill('12');
    await next('Kaydet ve devam →').click();
    await page.waitForURL('**/kurulum?adim=4');
  });

  await step('numbers', async () => {
    await page.getByRole('heading', { name: 'Adım 4/6: Fatura numarası' }).waitFor();
    // Önek unvanın baş harflerinden önerilir.
    const prefix = await page.getByLabel('Fatura öneki').inputValue();
    if (prefix !== 'OM') throw new Error(`önerilen önek: ${prefix}`);
    await page.getByText(`OM-${YEAR}-00001`).waitFor();
    await page.getByLabel('İlk boş matbu formun numarası').fill('101');
    await page.screenshot({ path: `${out}/onboarding-3-fatura-no.png`, fullPage: true });
    await next('Kaydet ve devam →').click();
    await page.waitForURL('**/kurulum?adim=5');
  });

  await step('money', async () => {
    await page.getByRole('heading', { name: 'Adım 5/6: Kasa ve banka hesapları' }).waitFor();
    const tl = page.getByLabel('TL kasa');
    if (!(await tl.isChecked())) throw new Error('TL kasa işaretli başlamadı');
    await page.getByLabel('EUR kasa').check();
    await page.getByLabel('Hesabın adı').fill('İş Bankası TL');
    await page.getByLabel('IBAN').fill('TR33 0006 1005 1978 6457 8413 26');
    await page.screenshot({ path: `${out}/onboarding-4-kasa-banka.png`, fullPage: true });
    await next('Hesapları aç ve devam →').click();
    await page.waitForURL('**/kurulum?adim=6');
    await page.getByText('3 hesap açıldı.').waitFor();
  });

  await step('done', async () => {
    await page.getByRole('heading', { name: 'Adım 6/6: Kurulum tamam' }).waitFor();
    await page.getByText(`OM-${YEAR}-00001 biçimindedir`, { exact: false }).waitFor();
    // Adım çubuğunda bitmiş adımlar işaretli.
    const finished = await page.getByRole('navigation', { name: 'Kurulum adımları' }).getByText('(yapıldı)').count();
    if (finished !== 5) throw new Error(`işaretli adım: ${finished}`);
    await page.screenshot({ path: `${out}/onboarding-5-bitti.png`, fullPage: true });
    // Kasa adımı açılan hesapları listeler.
    await page.goto(BASE + '/kurulum?adim=5');
    await page.getByText('Kasa EUR').waitFor();
    await page.getByText('İş Bankası TL').waitFor();
  });

  await step('settings', async () => {
    await page.goto(BASE + '/ayarlar');
    if (await page.getByLabel(/^Unvan/).inputValue() !== 'Örnek Medikal Ticaret Ltd.') throw new Error('unvan');
    if (await page.getByLabel('Fatura öneki').inputValue() !== 'OM') throw new Error('önek');
    if (await page.getByLabel('Kur türü').inputValue() !== 'selling') throw new Error('kur türü');
    if (await page.getByLabel('Faturada en çok kalem').inputValue() !== '12') throw new Error('kalem');
    await page.getByRole('img', { name: 'Firma logosu' }).waitFor();
    await page.getByRole('link', { name: 'Kurulum sihirbazı' }).waitFor();
    // Matbu no sayfası ilk numarayı bilir.
    await page.goto(BASE + '/matbu');
    await page.getByText('101').first().waitFor();
  });

  await step('home-card', async () => {
    await page.goto(BASE + '/');
    const card = page.getByRole('region', { name: 'Kuruluş adımları' });
    await card.getByText('Örnek Medikal Ticaret Ltd.').waitFor();
  });

  await step('login-screen', async () => {
    await page.getByRole('button', { name: 'Çıkış' }).first().click();
    await page.getByRole('button', { name: 'Giriş yap' }).waitFor();
    // İlk yönetici açıldı: form yeniden çıkmaz; giriş ekranı firmanın adını ve logosunu gösterir.
    if (await page.getByRole('heading', { name: 'Hoş geldiniz' }).count()) throw new Error('ilk yönetici formu yine çıktı');
    await page.getByRole('heading', { name: 'Örnek Medikal' }).waitFor();
    const logo = await page.locator('form img').first().getAttribute('src');
    if (!logo || !logo.startsWith('/api/v1/branding/logo')) throw new Error(`giriş ekranında logo: ${logo}`);
    await page.screenshot({ path: `${out}/onboarding-6-giris.png`, fullPage: true });
    await page.fill('input[name=username]', 'ayse');
    await page.fill('input[name=password]', 'ilk-yonetici-1');
    await page.click('button[type=submit]');
    await page.getByRole('button', { name: 'Çıkış' }).first().waitFor();
  });

  await step('phone', async () => {
    const phone = await (await browser.newContext({ viewport: { width: 390, height: 844 } })).newPage();
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ayse');
    await phone.fill('input[name=password]', 'ilk-yonetici-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Yardım', exact: true }).waitFor();
    for (const n of [1, 2, 3, 4, 5, 6]) {
      await phone.goto(`${BASE}/kurulum?adim=${n}`);
      await phone.getByRole('heading', { name: new RegExp(`^Adım ${n}/6`) }).waitFor();
      const wide = await overflow(phone);
      if (wide) throw new Error(`adım ${n} taşıyor: ${JSON.stringify(wide)}`);
    }
    await phone.goto(`${BASE}/kurulum?adim=1`);
    await phone.getByRole('heading', { name: /^Adım 1\/6/ }).waitFor();
    await phone.screenshot({ path: `${out}/onboarding-7-telefon.png`, fullPage: true });
  });

  if (problems.length) { failed++; console.log('FAIL console', problems.join(' | ')); }
  await browser.close();
  process.exit(failed ? 1 : 0);
})();
