// Arayüz standardı (docs/arayuz-standardi.md): axe-core'un bakmadığı kurallar denetlenir.
// Her sayfada:
//   - içerikte tek <h1> vardır; sekme başlığı onunla başlar ("Cariler – … Dirhem"),
//   - geri bağlantısı ("← …") başlığın üstündedir,
//   - tablo başlık hücreleri `scope` taşır.
// Bir kez:
//   - ilk Tab "Ana içeriğe geç"e gelir; Enter odağı içeriğe alır,
//   - klavye odağı 3 px çerçeveyle görünür; metin kutusunda halka çıkar,
//   - menüden sayfa değişince odak içeriğe geçer; sayfa ilk alanını odakladıysa odak orada kalır,
//   - alan hatası "Hata: " ile okunur, ipucu kaybolmaz, sekme başlığı "Hata: " ile başlar.
// Kurulum: (cd e2e && npm install). Veri: e2e/seed.sql.
const { chromium, exe, BASE, PAGES } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); }
  };
  const settle = async () => {
    await page.getByRole('button', { name: 'Yardım', exact: true }).waitFor();
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(150);
  };

  // Sayfanın kuralları; bozulan her kural bir satır.
  const pageRules = () => page.evaluate(() => {
    const text = node => node.textContent.replace(/\s+/g, ' ').trim();
    const main = document.querySelector('main#icerik');
    if (!main) return ['içerik (main#icerik) yok'];
    const errors = [];
    const headings = [...main.querySelectorAll('h1')];
    if (headings.length !== 1) errors.push(`içerikte ${headings.length} <h1> var`);
    const heading = headings[0];
    if (heading) {
      // Başlığın kendi metni: içindeki rozetler (taslak, iptal) sayılmaz.
      const own = [...heading.childNodes].filter(n => n.nodeType === Node.TEXT_NODE).map(n => n.textContent).join('')
        .replace(/\s+/g, ' ').trim() || text(heading);
      if (!document.title.startsWith(`${own} – `) || !document.title.endsWith('Dirhem')) {
        errors.push(`sekme başlığı "${document.title}", sayfa başlığı "${own}"`);
      }
      for (const link of main.querySelectorAll('a')) {
        const below = !(link.compareDocumentPosition(heading) & Node.DOCUMENT_POSITION_FOLLOWING);
        if (text(link).startsWith('←') && below) errors.push(`geri bağlantısı başlığın altında: ${text(link)}`);
      }
    }
    for (const cell of main.querySelectorAll('th:not([scope])')) errors.push(`tablo başlığı scope taşımıyor: ${text(cell)}`);
    return errors;
  });
  const focused = () => page.evaluate(() => {
    const el = document.activeElement;
    const style = getComputedStyle(el);
    const box = el.getBoundingClientRect();
    return {
      tag: el.tagName.toLowerCase(), id: el.id, text: el.textContent.replace(/\s+/g, ' ').trim().slice(0, 60),
      inMain: !!el.closest('main#icerik'), outline: `${style.outlineWidth} ${style.outlineStyle}`, shadow: style.boxShadow,
      visible: box.width > 1 && box.height > 1 && box.top >= 0 && box.left >= 0,
    };
  });

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await settle();

  const reports = await page.evaluate(async () => (await (await fetch('/api/v1/reports')).json()));
  const keys = (Array.isArray(reports) ? reports : reports.groups?.flatMap(g => g.reports) ?? [])
    .map(r => r.key).filter(Boolean);
  const pages = PAGES.concat(['/tahsilat/yeni', '/odemeler/yeni', '/olmayan-sayfa'], keys.map(k => `/raporlar/${k}`));

  for (const url of pages) {
    await step(url, async () => {
      await page.goto(BASE + url);
      await settle();
      const errors = await pageRules();
      if (errors.length) throw new Error(errors.join(' | '));
    });
  }

  await step('icerige-gec', async () => {
    await page.goto(BASE + '/cariler');
    await settle();
    await page.keyboard.press('Tab');
    const link = await focused();
    if (link.text !== 'Ana içeriğe geç') throw new Error(`ilk Tab: ${JSON.stringify(link)}`);
    if (!link.visible) throw new Error('"Ana içeriğe geç" odakta görünmüyor');
    if (link.outline !== '3px solid') throw new Error(`odak çerçevesi: ${link.outline}`);
    await page.keyboard.press('Enter');
    const main = await focused();
    if (main.id !== 'icerik') throw new Error(`Enter'dan sonra odak: ${JSON.stringify(main)}`);
    if (!page.url().endsWith('/cariler')) throw new Error(`adres değişti: ${page.url()}`);
    // Sıradaki Tab içeriğin ilk öğesine gider; menüye dönmez.
    await page.keyboard.press('Tab');
    const next = await focused();
    if (!next.inMain || next.id === 'icerik') throw new Error(`sıradaki Tab: ${JSON.stringify(next)}`);
    if (next.outline !== '3px solid') throw new Error(`içerikte odak çerçevesi: ${next.outline}`);
    // İçerik odağı bırakınca tabindex kalkar: boş yere basmak odağı içeriğe almaz.
    if (await page.locator('main#icerik').getAttribute('tabindex') !== null) throw new Error('main tabindex kalmış');
  });

  await step('metin-kutusu-odagi', async () => {
    await page.goto(BASE + '/cariler/yeni');
    await settle();
    await page.getByRole('textbox', { name: 'Unvan' }).focus();
    const field = await focused();
    if (field.shadow === 'none') throw new Error('metin kutusunda odak halkası yok');
  });

  await step('sayfa-degisince-odak', async () => {
    await page.goto(BASE + '/');
    await settle();
    const menu = page.getByRole('navigation', { name: 'Ana menü' });
    await menu.getByRole('link', { name: 'Cariler', exact: true }).click();
    await page.waitForURL('**/cariler');
    await page.waitForFunction(() => document.activeElement?.id === 'icerik');
    await page.waitForFunction(() => document.title.startsWith('Cariler – '));
    // Yeni cari formu unvanı kendi odaklar: odak orada kalır.
    await page.getByRole('button', { name: 'Yeni cari' }).click();
    await page.waitForURL('**/cariler/yeni');
    await page.getByRole('heading', { name: 'Yeni cari' }).waitFor();
    await page.waitForTimeout(200);
    const field = await focused();
    if (field.tag !== 'input') throw new Error(`yeni caride odak: ${JSON.stringify(field)}`);
    await page.waitForFunction(() => document.title.startsWith('Yeni cari – '));
  });

  await step('alan-hatasi', async () => {
    await page.goto(BASE + '/cariler/yeni');
    await settle();
    await page.getByRole('textbox', { name: 'Vade (gün)' }).fill('otuz');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByRole('alert').filter({ hasText: '2 yerde düzeltme gerekiyor.' }).waitFor();
    const fields = await page.evaluate(() => [...document.querySelectorAll('main#icerik label')]
      .filter(label => label.querySelector('[aria-invalid="true"]'))
      .map(label => label.innerText.replace(/\s+/g, ' ').trim()));
    const name = fields.find(t => t.startsWith('Unvan'));
    const term = fields.find(t => t.startsWith('Vade (gün)'));
    if (!name || !name.includes('Hata: Unvanı yazın.')) throw new Error(`unvan hatası: ${JSON.stringify(fields)}`);
    if (!term || !term.includes('Hata: ')) throw new Error(`vade hatası: ${JSON.stringify(fields)}`);
    if (!term.includes('Örnek: 30, 60, 90')) throw new Error(`hata çıkınca ipucu kayboldu: ${term}`);
    // "Hata: " yalnız ekran okuyucuya okunur; ekranda yer tutmaz.
    const prefix = await page.locator('main#icerik label span.sr-only').first().boundingBox();
    if (prefix && prefix.width > 1) throw new Error('"Hata: " ekranda görünüyor');
    if (!(await page.title()).startsWith('Hata: Yeni cari – ')) throw new Error(`sekme başlığı: ${await page.title()}`);
    // Hata düzelince başlık eski haline döner.
    await page.getByRole('textbox', { name: 'Unvan' }).fill('Standart Deneme Ltd.');
    await page.getByRole('textbox', { name: 'Vade (gün)' }).fill('30');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL(/\/cariler\/[0-9a-f-]{36}$/);
    await page.waitForFunction(() => document.title.startsWith('Standart Deneme Ltd. – '));
  });

  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
