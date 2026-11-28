// Eski programdan aktarım sihirbazı: yedeği seçme (ön izleme kendiliğinden), aktarım ve açılış
// adımlarının yedekten dolması. Yedek: crates/server/tests/fixtures/eski-program.dump (sahte veri,
// 28.11.2026 tarihli). Veri: e2e/seed.sql.
const path = require('path');
const { chromium, exe, BASE, out } = require('./lib.cjs');

const DUMP = path.join(__dirname, '..', 'crates/server/tests/fixtures/eski-program.dump');
const BACKUP_DAY = '2026-11-28';

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, locale: 'tr-TR' });
  const problems = [];
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-old-program-${name}.png`, fullPage: true }); }
  };
  const proposal = () => page.evaluate(async () => (await fetch('/api/v1/opening/proposal')).json());
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const heading = text => page.getByRole('heading', { name: text }).waitFor();
  const stepper = () => page.getByRole('navigation', { name: 'Aktarım adımları' });

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();
  // Önceki bir yedekten kalan yarım stok formu: yeni yedek aktarılınca yerine öneri gelir.
  await page.evaluate(() => localStorage.setItem('dirhem.acilis.stok', JSON.stringify({
    counted_on: '2026-01-01', total: '', source: '01.01.2026 09:00',
    rows: [{ product: '', expiry: '', quantity: '99', typical: '', cost: '', estimated: false, note: null }],
  })));

  await step('preview', async () => {
    await page.getByRole('link', { name: 'Eski programdan aktarım' }).click();
    // Aktarım yoksa sihirbaz birinci adımda açılır.
    await page.waitForURL('**/eski-program?adim=1');
    await heading('Adım 1/6: Yedek dosyasını seçin');
    if (!(await page.getByRole('button', { name: 'İleri →' }).isDisabled())) throw new Error('dosyasız ileri gidiliyor');
    // Dosya seçilince ön izleme kendiliğinden çalışır ve ikinci adım açılır.
    await page.getByLabel('Eski programın yedeği').setInputFiles(DUMP);
    await page.waitForURL('**/eski-program?adim=2');
    await heading('Adım 2/6: Kontrol edin ve aktarın');
    await heading('Yazılacaklar');
    const row = page.getByRole('row', { name: /Eski faturalar/ });
    await row.getByRole('cell', { name: '6', exact: true }).waitFor();
    await page.getByText('4 fatura · 755,00 EUR · 6.600,00 TRY').waitFor();
    await page.getByText('KM-2026-00007').waitFor();
    // Kontrol edilecekler düzeltileceği sayfaya götürür.
    const check = page.getByRole('region', { name: 'Kontrol edin' });
    await check.getByText('1.000,00 EUR', { exact: false }).waitFor();
    await check.getByRole('link', { name: 'Personel sayfasını açın' }).first().waitFor();
    // Geçiş öncesi maaş, prim ve giderler de yazılacaklar arasında.
    await page.getByRole('cell', { name: 'Sigorta ve ihtiyat sandığı' }).waitFor();
    await check.getByRole('link', { name: 'Açılış sayfasında düzeltin' }).first().waitFor();
    // Ön izleme bir şey yazmaz.
    if ((await proposal()) !== null) throw new Error('ön izleme öneri yazdı');
    await page.screenshot({ path: `${out}/old-program-0-onizleme.png`, fullPage: true });
  });

  await step('import', async () => {
    await page.getByRole('button', { name: 'Aktar…' }).click();
    const dialog = page.getByRole('alertdialog', { name: 'Onay' });
    await dialog.getByText('Var olan kartların yalnızca boş alanları dolar.', { exact: false }).waitFor();
    await dialog.getByText('satış, alış, tahsilat ve ödemeler değişmez', { exact: false }).waitFor();
    await dialog.getByRole('button', { name: 'Aktar', exact: true }).click();
    await heading('Yazılanlar');
    await page.getByText('Aktarıldı.', { exact: false }).waitFor();
    // Aktarılan dosya ikinci kez aktarılmaz: düğmenin yerinde "İleri" var.
    if (await page.getByRole('button', { name: 'Aktar…' }).count()) throw new Error('ikinci kez aktarılabiliyor');
    const found = await proposal();
    if (!found || found.items.length !== 6) throw new Error('öneri: ' + JSON.stringify(found));
  });

  await step('money', async () => {
    await page.getByRole('button', { name: 'İleri →' }).click();
    await page.waitForURL('**/eski-program?adim=3');
    await heading('Adım 3/6: Kasa ve banka bakiyelerini yazın');
    await page.getByRole('region', { name: 'Kasa ve banka bakiyeleri' }).getByRole('button', { name: 'Bakiyeleri aç…' }).waitFor();
    // Yapılan adımlar listede ✓ taşır; geçiş günü yedeğin günüdür.
    await stepper().getByRole('button', { name: '1. Yedek (yapıldı)' }).waitFor();
    await stepper().getByRole('button', { name: '2. Kontrol (yapıldı)' }).waitFor();
    if (await page.getByLabel('Geçiş günü').inputValue() !== BACKUP_DAY) throw new Error('geçiş günü: ' + await page.getByLabel('Geçiş günü').inputValue());
    await page.getByRole('link', { name: 'yeni kasa hesabı açın' }).waitFor();
    await page.screenshot({ path: `${out}/old-program-1-bakiyeler.png`, fullPage: true });
  });

  await step('items', async () => {
    await page.getByRole('button', { name: 'Bu adımı atla →' }).click();
    await page.waitForURL('**/eski-program?adim=4');
    // Kutu yedekten kendiliğinden dolar.
    const items = page.getByRole('region', { name: 'Açık kalemler' });
    await items.getByText('Satırlar eski programın', { exact: false }).waitFor();
    if (await items.getByRole('textbox', { name: 'Tutar' }).count() !== 6) throw new Error('açık kalemler dolmadı');
    if (await items.getByRole('textbox', { name: 'Tutar' }).first().inputValue() !== '330,00') throw new Error('tutar');
    await items.getByText('Belge 630,00 EUR, kalan 330,00.').waitFor();
    if (await page.getByRole('region', { name: 'Açılış stoğu' }).count()) throw new Error('başka adımın kutusu görünüyor');
  });

  await step('stock', async () => {
    await page.getByRole('button', { name: 'Bu adımı atla →' }).click();
    await page.waitForURL('**/eski-program?adim=5');
    const stock = page.getByRole('region', { name: 'Açılış stoğu' });
    const costs = stock.getByRole('textbox', { name: 'Birim maliyet (EUR)' });
    // Eski yedekten kalan form yerine yeni yedeğin önerisi gelir; sayım günü yedeğin günüdür.
    await stock.getByText('Satırlar eski programın', { exact: false }).waitFor();
    if (await costs.count() !== 6) throw new Error('stok satırları dolmadı: ' + await costs.count());
    if (await costs.nth(1).inputValue() !== '0,55') throw new Error('maliyet: ' + await costs.nth(1).inputValue());
    if (await stock.getByLabel('Sayım günü').inputValue() !== BACKUP_DAY) throw new Error('sayım günü');
    await stock.getByText('tahmini', { exact: true }).first().waitFor();
    // Bütün sorunlar bir seferde görünür: SKT'siz satırların hatası kendi altında, toplam bedel
    // kutunun altında.
    await stock.getByRole('button', { name: 'Dağıtımı göster' }).click();
    const summary = stock.getByRole('alert');
    await summary.getByText('toplu alımın bedelini', { exact: false }).waitFor();
    await summary.getByText(/\d+ satırda düzeltme gerekiyor\./).waitFor();
    await stock.getByText("SKT takip ediliyor; SKT'yi girin.", { exact: false }).first().waitFor();
    await stock.screenshot({ path: `${out}/old-program-2-stok-hatalari.png` });
    // Form tarayıcıda saklanır: sayfa yenilense de yazılanlar kaybolmaz, aynı adım açılır.
    await stock.getByLabel('Toplam bedel (EUR)').fill('100');
    await page.reload();
    await stock.getByText('Ürün', { exact: true }).first().waitFor();
    if (await costs.count() !== 6) throw new Error('taslak geri gelmedi: ' + await costs.count());
    if (await costs.nth(1).inputValue() !== '0,55') throw new Error('taslak maliyeti: ' + await costs.nth(1).inputValue());
    if (await stock.getByLabel('Toplam bedel (EUR)').inputValue() !== '100') throw new Error('taslak toplamı');
    // SKT'si olmayan satırlara sayımdaki SKT yazılır; maliyeti boş satır toplam bedelden pay alır.
    const expiry = stock.getByRole('textbox', { name: 'SKT' });
    for (let i = 0; i < 6; i++) {
      if (await expiry.nth(i).inputValue() === '') await expiry.nth(i).fill('2027-06-30');
    }
    // Testin kurları bugünün çevresindedir.
    await stock.getByLabel('Sayım günü').fill(today);
    await stock.getByRole('button', { name: 'Dağıtımı göster' }).click();
    await stock.getByRole('cell', { name: '100,00' }).waitFor();
    await stock.getByRole('button', { name: 'Açılış stoğunu gir…' }).click();
    const dialog = stock.getByRole('alertdialog', { name: 'Onay' });
    await dialog.getByText('bedel 198,20 EUR', { exact: false }).waitFor();
    await dialog.getByText('3 satırın partisi "tahmini maliyet" olarak açılır.', { exact: false }).waitFor();
    await dialog.getByRole('button', { name: 'Açılış stoğunu gir', exact: true }).click();
    // Yazılan adımın formu kapanır: tek bir yeşil bilgi ve "Bir açılış daha gir" kalır.
    const done = stock.getByRole('status');
    await done.getByText(/6 kalem, bedel 198,20 EUR \(tahmini 140,50 EUR\)/).waitFor();
    await done.getByText(/✓ Bu adım \d\d\.\d\d\.\d{4} tarihinde yapıldı/).waitFor();
    await done.getByRole('button', { name: 'Bir açılış daha gir' }).waitFor();
    if (await costs.count() !== 0) throw new Error('yazılan adımın formu açık: ' + await costs.count());
    await page.getByRole('button', { name: 'İleri →' }).waitFor();
  });

  await step('done', async () => {
    await page.getByRole('button', { name: 'İleri →' }).click();
    await page.waitForURL('**/eski-program?adim=6');
    await heading('Adım 6/6: Aktarım bitti');
    const summary = page.getByRole('region', { name: 'Özet' });
    await summary.getByText('✓ Açılış stoğu: yapıldı.').waitFor();
    await summary.getByText('Kasa ve banka bakiyeleri: yapılmadı.').waitFor();
    await page.screenshot({ path: `${out}/old-program-3-bitti.png`, fullPage: true });
    // Adım söylemeyen adres yapılmamış ilk adımı açar.
    await page.goto(BASE + '/eski-program');
    await page.waitForURL('**/eski-program?adim=3');
    await heading('Adım 3/6: Kasa ve banka bakiyelerini yazın');
  });

  await step('opening-page', async () => {
    await page.goto(BASE + '/acilis');
    await page.getByRole('region', { name: 'Eski programdan öneri' }).getByText('6 açık kalem, 6 stok satırı', { exact: false }).waitFor();
    // Açık kalemler sihirbazdaki formla aynıdır.
    const items = page.getByRole('region', { name: 'Açık kalemler' });
    await items.getByText('Satırlar eski programın', { exact: false }).waitFor();
    if (await items.getByRole('textbox', { name: 'Tutar' }).count() !== 6) throw new Error('açık kalemler');
    // Nereden geldiği bilinmeyen form (önceki sürüm) silinmez; kutu "Eski programdan doldur"u önerir.
    await page.evaluate(() => localStorage.setItem('dirhem.acilis.kalemler', JSON.stringify({
      rows: [{ party: '', direction: 'receivable', doc_no: 'ELLE-1', doc_date: '', due_date: '', currency: 'EUR', amount: '', note: null }],
    })));
    await page.reload();
    await items.getByText('Bu form bir yedekle eşleşmiyor', { exact: false }).waitFor();
    if (await items.getByRole('textbox', { name: 'Belge no' }).count() !== 1) throw new Error('bilinmeyen form silindi');
    await items.getByRole('button', { name: 'Eski programdan doldur' }).click();
    await items.getByText('Satırlar eski programın', { exact: false }).waitFor();
    if (await items.getByRole('textbox', { name: 'Tutar' }).count() !== 6) throw new Error('doldur düğmesi');
    // Yazılan stok adımı kapalıdır; açılınca boş form gelir, öneriyle kendiliğinden dolmaz.
    const stock = page.getByRole('region', { name: 'Açılış stoğu' });
    await stock.getByRole('button', { name: 'Bir açılış daha gir' }).click();
    await stock.getByText('Yeniden gönderirseniz öncekinin üstüne ikinci bir açılış yazılır', { exact: false }).waitFor();
    const costs = stock.getByRole('textbox', { name: 'Birim maliyet (EUR)' });
    if (await costs.count() !== 1 || await costs.inputValue() !== '') throw new Error('ikinci açılış formu dolu geldi');
    await page.screenshot({ path: `${out}/old-program-4-acilis.png`, fullPage: true });
  });

  if (problems.length) { console.log('Sorunlar:\n' + problems.join('\n')); failed++; }
  await browser.close();
  process.exit(failed ? 1 : 0);
})();
