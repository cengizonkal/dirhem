// Dönem sonu (Faz 5 3.3, 3.5): kur değerlemesi ve yıl sonu kapanışı, önizleme ve onayla.
// Veri: e2e/period_end.seed.sql (2025 Aralık: 1.000 EUR alacak kur 40'tan, 5.000 TL gider;
// 31.12.2025 kuru 45).
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, locale: 'tr-TR' })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-period-end-${name}.png`, fullPage: true }); }
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  await step('nothing-to-do-is-not-an-error', async () => {
    await page.goto(BASE + '/donem-sonu');
    await page.getByRole('heading', { name: 'Dönem sonu' }).waitFor();
    // Değerlenecek bakiye olmayan ay: bilgi bir kez, gri kutuda yazar (kırmızı uyarı değil);
    // düğme yine kapalıdır.
    const revaluation = page.getByRole('region', { name: 'Kur değerlemesi', exact: true });
    await page.getByLabel('Değerleme ayı').fill('2024-01');
    const info = revaluation.getByText('Değerlenecek dövizli bakiye yok.');
    await info.waitFor();
    if (await info.count() !== 1) throw new Error('bilgi ' + await info.count() + ' kez yazıyor');
    if (await revaluation.getByRole('alert').count()) throw new Error('bilgi hata gibi gösteriliyor');
    if (!(await revaluation.getByRole('button', { name: 'Kesinleştir…' }).isDisabled())) throw new Error('değerlenecek bir şey yokken kesinleştirilebiliyor');
    // Kaydı olmayan yıl: aynı biçimde bilgi.
    const yearEnd = page.getByRole('region', { name: 'Yıl sonu kapanışı' });
    await page.getByLabel('Kapanış yılı').fill('2023');
    await yearEnd.getByText('2023 yılında kayıt yok; kapatılacak bir şey yok.').waitFor();
    if (await yearEnd.getByRole('alert').count()) throw new Error('"kayıt yok" hata gibi gösteriliyor');
    if (!(await yearEnd.getByRole('button', { name: 'Yılı kapat…' }).isDisabled())) throw new Error('kayıtsız yıl kapatılabiliyor');
    await page.screenshot({ path: `${out}/period-end-0-bilgi.png`, fullPage: true });
  });

  await step('revaluation-preview', async () => {
    await page.getByLabel('Değerleme ayı').fill('2025-12');
    await page.getByText('Değerleme günü 31.12.2025 · ters kaydı 01.01.2026').waitFor();
    const section = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Kur değerlemesi', exact: true }) });
    const row = section.locator('tr', { hasText: 'Işık Tüp Bebek Merkezi' });
    // 1.000 EUR × 45 = 45.000; defterde 40.000; fark 5.000.
    await row.getByText('45.000,00', { exact: true }).waitFor();
    await row.getByText('40.000,00', { exact: true }).waitFor();
    await row.getByText('5.000,00', { exact: true }).waitFor();
    await page.getByText('Kur farkı kârı: 5.000,00 TL · Kur farkı zararı: 0,00 TL').waitFor();
    // Hesap kodları açıklamada değil, müşavirin açtığı satırdadır.
    const lead = section.locator('p').first();
    if (/\b(646|656|780)\b/.test(await lead.innerText())) throw new Error('açıklamada hesap kodu var');
    const note = section.locator('details').filter({ hasText: '646 Kambiyo Kârları' });
    await note.getByText('Muhasebe ayrıntısı (müşavir için)').click();
    await note.getByText(/646 Kambiyo Kârları.*656 Kambiyo Zararları.*780 Finansman Giderleri/).waitFor();
  });
  await page.screenshot({ path: `${out}/period-end-1-degerleme-onizleme.png`, fullPage: true });

  await step('revaluation-commit', async () => {
    // Onay pencere değil: düğmenin altında, sayfanın içinde açılan bölüm.
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    if (await page.getByRole('dialog').count()) throw new Error('onay pencerede açıldı');
    const panel = page.getByRole('region', { name: 'Kur değerlemesini kesinleştir' });
    await panel.getByText('31.12.2025 tarihine kur değerlemesi yazılacak: kur farkı kârı 5.000,00 TL, zararı 0,00 TL. 01.01.2026 tarihine ters kaydı yazılır').waitFor();
    await page.screenshot({ path: `${out}/period-end-2-degerleme-onay.png`, fullPage: true });
    // "Vazgeç" bölümü kapatır, hiçbir şey yazılmaz.
    await panel.getByRole('button', { name: 'Vazgeç' }).click();
    await panel.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Kesinleştir…' }).click();
    await panel.getByRole('button', { name: 'Değerlemeyi yaz' }).click();
    await page.getByText(/31\.12\.2025 değerlemesi kesinleşti/).waitFor();
    // İptal onay penceresiyle sorulur; vazgeçilince değerleme durur.
    const cancel = page.getByRole('button', { name: 'Değerlemeyi iptal et' });
    await cancel.click();
    const confirm = page.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText('31.12.2025 değerlemesi ve 01.01.2026 tarihli ters kaydı ters kayıtla geri alınır', { exact: false }).waitFor();
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await cancel.waitFor();
    // Yapılan değerlemeler listesinde.
    await page.getByText(/31\.12\.2025 · kâr 5\.000,00 TL · zarar 0,00 TL · Ali Yılmaz/).waitFor();
  });
  await page.screenshot({ path: `${out}/period-end-3-degerleme-kesin.png`, fullPage: true });

  await step('year-end-preview', async () => {
    const year = page.getByLabel('Kapanış yılı');
    await year.fill('2025');
    const section = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Yıl sonu kapanışı', exact: true }) });
    // Gelir 40.000 + kur farkı 5.000; gider 5.000; kâr 40.000 → 590.
    await section.locator('tr', { hasText: '600 Yurt İçi Satışlar' }).getByText('40.000,00', { exact: true }).waitFor();
    await section.locator('tr', { hasText: '646 Kambiyo Kârları' }).getByText('5.000,00', { exact: true }).waitFor();
    await section.locator('tr', { hasText: '632 Genel Yönetim Giderleri' }).getByText('5.000,00', { exact: true }).waitFor();
    await section.getByText('Dönem kârı: 40.000,00 TL', { exact: true }).waitFor();
    // Sonucun aktarıldığı hesap müşavir satırında.
    await section.getByText('Dönemin sonucu 590 Dönem Net Kârı hesabına aktarılır.').waitFor({ state: 'attached' });
    const lead = section.locator('p').first();
    if (/\b(590|591|690|692|760|631)\b|yansıtma/.test(await lead.innerText())) throw new Error('açıklamada hesap kodu var');
    await section.getByText('Yeni yıla devreden bakiyeler (01.01.2026)').waitFor();
    const carried = section.locator('tr', { hasText: 'Işık Tüp Bebek Merkezi' });
    await carried.getByText('1.000,00', { exact: true }).first().waitFor();
    await carried.getByText('45.000,00', { exact: true }).waitFor();
    await section.locator('tr', { hasText: '590 Dönem Net Kârı' }).getByText('-40.000,00', { exact: true }).first().waitFor();
  });
  await page.screenshot({ path: `${out}/period-end-4-kapanis-onizleme.png`, fullPage: true });

  await step('year-end-close', async () => {
    await page.getByRole('button', { name: 'Yılı kapat…' }).click();
    if (await page.getByRole('dialog').count()) throw new Error('onay pencerede açıldı');
    const dialog = page.getByRole('region', { name: 'Yılı kapat' });
    await dialog.getByText('2025 yılı kapatılacak: gelir 45.000,00 TL, gider 5.000,00 TL; dönem kârı 40.000,00 TL.').waitFor();
    await dialog.getByText('Bu işlem geri alınamaz.', { exact: false }).waitFor();
    const confirm = dialog.getByRole('button', { name: 'Yılı kapat', exact: true });
    if (!(await confirm.isDisabled())) throw new Error('onay kutusu işaretlenmeden kapatılabiliyor');
    await dialog.getByLabel('Kapanışın geri alınamayacağını anladım.').check();
    await page.screenshot({ path: `${out}/period-end-5-kapanis-onay.png`, fullPage: true });
    await confirm.click();
    await page.getByText(/2025 yılı kapatıldı \(Ali Yılmaz/).waitFor();
    if (await page.getByRole('button', { name: 'Yılı kapat' }).count() !== 0) throw new Error('kapanmış yıl yeniden kapatılabiliyor');
    const settings = await page.evaluate(async () => (await fetch('/api/v1/settings')).json());
    if (settings.period_lock_date !== '2025-12-31') throw new Error('kilit: ' + settings.period_lock_date);
  });
  await page.screenshot({ path: `${out}/period-end-6-kapanis-kesin.png`, fullPage: true });

  await step('closed-year-is-locked', async () => {
    // Kapanan yılın değerlemesi iptal edilemez (ters fişi kapanan yıla düşer).
    await page.getByText('Gün kilitli ya da yıl kapanmış: değerleme iptal edilemez.').waitFor();
    if (await page.getByRole('button', { name: 'Değerlemeyi iptal et' }).count() !== 0) throw new Error('kilitli değerleme iptal edilebiliyor');
    const status = await page.evaluate(async () => {
      const list = await (await fetch('/api/v1/period-end/revaluations')).json();
      const r = await fetch(`/api/v1/period-end/revaluations/${list[0].id}/cancel`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' });
      return r.status;
    });
    if (status !== 409) throw new Error('iptal: ' + status);
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
