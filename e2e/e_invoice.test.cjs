// e-Fatura: ayar sayfası, deneme faturası, e-Fatura kesme, kaybolan cevap, Maliye'de iptal.
// Maliye taklittir (e2e/maliye.cjs). Veri: e2e/seed.sql.
const { chromium, exe, BASE, out, action, closeActions, hasAction, overflow } = require('./lib.cjs');
const maliye = require('./maliye.cjs');

const iso = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const CUSTOMER = '01900000-0000-7000-8000-0000000000c1';

(async () => {
  const ministry = await maliye.start(Number(process.env.E2E_MINISTRY_PORT || 18199));
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 300)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n').slice(0, 4).join(' | ')); await page.screenshot({ path: `${out}/fail-e-invoice-${name}.png`, fullPage: true }); }
  };
  const shot = name => page.screenshot({ path: `${out}/e-invoice-${name}.png`, fullPage: true });
  const api = (method, url, body) => page.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
    const t = await r.text();
    if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
    return t ? JSON.parse(t) : null;
  }, [method, url, body]);
  const draft = async quantity => {
    const id = await page.evaluate(() => crypto.randomUUID());
    await api('PUT', `/api/v1/sales-invoices/${id}`, {
      customer_id: CUSTOMER, invoice_date: iso(new Date()), due_date: null, currency: 'EUR', note: null,
      lines: [{ id: await page.evaluate(() => crypto.randomUUID()), product_id: '01900000-0000-7000-8000-0000000000a3',
        description: 'KÜLTÜR BESİYERİ', quantity, unit_price: '74.2', discount_percent: '0', vat_percent: '16', lots: [] }],
    });
    return id;
  };
  const fits = async () => {
    const extra = await overflow(page);
    if (extra) throw new Error('taşma ' + JSON.stringify(extra));
  };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  const production = page.getByRole('region', { name: 'Gerçek ortam' });
  const test = page.getByRole('region', { name: 'Test ortamı' });
  let first;

  await step('off-means-no-choice', async () => {
    first = await draft(2);
    await page.goto(`${BASE}/satis/${first}`);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    await page.getByRole('region', { name: 'Faturayı kes' }).getByText('Matbu no').waitFor();
    if (await page.getByText('Fatura nereye kesilecek?').count()) throw new Error('seçenek görünüyor');
  });
  await step('account-and-connection', async () => {
    await page.getByRole('link', { name: 'e-Fatura', exact: true }).click();
    await page.waitForURL('**/e-fatura');
    await production.getByLabel('Kullanıcı adı').fill('dirhem');
    await production.getByLabel('Parola').fill('yanlış');
    await production.getByRole('button', { name: 'Hesabı kaydet' }).click();
    await production.getByRole('button', { name: 'Bağlantıyı dene' }).click();
    await production.getByRole('alert').waitFor();
    await shot('1-yanlis-parola');
    await production.getByLabel('Parola').fill(maliye.PASSWORD);
    await production.getByRole('button', { name: 'Hesabı kaydet' }).click();
    await page.getByText('Hesap kaydedildi. Şimdi bağlantıyı deneyin.').first().waitFor();
    await production.getByRole('button', { name: 'Bağlantıyı dene' }).click();
    await production.getByText('ÖRNEK MEDİKAL LTD. · VKN 123456789 · belge no 12345').waitFor();
    await production.getByText('30,00 TL kaldı · fatura başına 2,50 TL · 12 faturaya yeter').waitFor();
  });
  await step('new-branch-and-enable', async () => {
    await production.getByRole('button', { name: 'Yeni şube aç' }).click();
    await production.getByLabel('Şube kodu').fill('DIRHEM');
    await production.getByLabel('Şehir').fill('Lefkoşa');
    await production.getByLabel('Adres', { exact: true }).fill('Deneme Caddesi 5');
    await shot('2-yeni-sube');
    await production.getByRole('button', { name: 'Şubeyi aç' }).click();
    await page.getByText('Şube Maliye\'de açıldı ve seçildi.').waitFor();
    await production.getByRole('button', { name: 'e-Fatura kesmeyi aç' }).click();
    await production.getByText('kesme açık', { exact: true }).waitFor();
    await shot('3-kesme-acik');
  });
  await step('trial', async () => {
    await test.getByLabel('Kullanıcı adı').fill('dirhem');
    await test.getByLabel('Parola').fill(maliye.PASSWORD);
    await test.getByRole('button', { name: 'Hesabı kaydet' }).click();
    await test.getByRole('button', { name: 'Bağlantıyı dene' }).click();
    await test.getByText('ÖRNEK MEDİKAL LTD.').first().waitFor();
    // Tek şube varsa kendiliğinden seçilir ya da seçilmesi istenir.
    if (await test.getByText('Hesap henüz hazır değil').count()) await test.getByLabel('Şube').selectOption('MERKEZ');
    const trials = page.getByRole('region', { name: 'Deneme faturası' });
    await trials.getByRole('combobox').selectOption(first);
    await trials.getByRole('button', { name: 'Deneme faturası gönder' }).click();
    await trials.getByText('kabul edildi', { exact: true }).waitFor();
    if (ministry.worlds.test.invoices.size !== 1 || ministry.worlds.production.invoices.size !== 0) throw new Error('yanlış ortam');
    const href = await trials.getByRole('link', { name: 'PDF' }).getAttribute('href');
    const pdf = await page.request.get(BASE + href);
    if (!(await pdf.body()).subarray(0, 5).equals(Buffer.from('%PDF-'))) throw new Error('PDF gelmedi ' + pdf.status());
    await shot('4-deneme');
    await page.setViewportSize({ width: 390, height: 800 });
    await fits();
    await shot('4-deneme-telefon');
    await page.setViewportSize({ width: 1280, height: 900 });
  });
  await step('customer-flag', async () => {
    await page.goto(`${BASE}/cariler/${CUSTOMER}/duzenle`);
    await page.getByLabel('e-Fatura kullanıyor').check();
    await page.getByRole('button', { name: 'Kaydet' }).click();
    // VKN yazılmadan kaydedilmez.
    await page.getByText(/9 haneli/).nth(1).waitFor();
    await page.getByRole('textbox', { name: 'Vergi no' }).fill('987654321');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL(`**/cariler/${CUSTOMER}`);
  });
  await step('post-e-invoice', async () => {
    await page.goto(`${BASE}/satis/${first}`);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const panel = page.getByRole('region', { name: 'Faturayı kes' });
    // Müşteri e-Fatura kullanıyor: e-Fatura önerilir; matbu no sorulmaz.
    if (!(await panel.getByLabel('e-Fatura', { exact: true }).isChecked())) throw new Error('e-Fatura önerilmedi');
    await panel.getByText(/123456789-\d{4}-DIRHEM-00000000001/).waitFor();
    await panel.getByText(/12 faturaya yeter/).waitFor();
    if (await panel.getByLabel('Matbu no').count()) throw new Error('matbu no soruluyor');
    await panel.getByLabel('Matbu form').check();
    await panel.getByText(/Bu müşteri e-Fatura kullanıyor/).waitFor();
    await panel.getByLabel('e-Fatura', { exact: true }).check();
    await shot('5-kes');
    await panel.getByRole('button', { name: 'e-Fatura kes' }).click();
    await page.getByText(/e-Fatura kesildi: KM-/).waitFor();
    await page.getByText(/123456789-\d{4}-DIRHEM-00000000001/).first().waitFor();
    await page.getByText('Son iptal günü: ').waitFor();
    await page.getByRole('link', { name: 'Doğrulama sayfası' }).waitFor();
    if (!(await hasAction(page, 'Yazdır (PDF)'))) throw new Error('PDF yok');
    const pdf = await page.request.get(`${BASE}/api/v1/sales-invoices/${first}/pdf`);
    if (!(await pdf.body()).subarray(0, 5).equals(Buffer.from('%PDF-'))) throw new Error('PDF gelmedi ' + pdf.status());
    await shot('6-kesildi');
    await page.setViewportSize({ width: 390, height: 800 });
    await fits();
    await page.setViewportSize({ width: 1280, height: 900 });
  });
  await step('list-shows-the-number', async () => {
    await page.goto(BASE + '/satis');
    await page.getByText(/e-Fatura 123456789-/).waitFor();
  });
  await step('lost-reply-waits-and-settles', async () => {
    const id = await draft(1);
    ministry.state.loseReply = 1;
    await page.goto(`${BASE}/satis/${id}`);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    await page.getByRole('button', { name: 'e-Fatura kes' }).click();
    await page.getByText(/Maliye'nin onayı bekleni?yor/).or(page.getByText(/e-Fatura kesildi/)).first().waitFor();
    await shot('7-cevap-kayboldu');
    await page.goto(BASE + '/');
    await page.getByRole('heading').first().waitFor();
    // Dirhem dakikada bir sorar; fatura Maliye'de var, iki kez kesilmez.
    await page.waitForFunction(async id => {
      const invoice = await (await fetch('/api/v1/sales-invoices/' + id)).json();
      return invoice.e_invoice && invoice.e_invoice.status === 'accepted';
    }, id, { timeout: 90000, polling: 2000 });
    if (ministry.worlds.production.invoices.size !== 2) throw new Error('fatura sayısı ' + ministry.worlds.production.invoices.size);
    // Resmî dosya, fatura kabul edildikten sonra arka planda alınır.
    await page.waitForFunction(async id => {
      const invoice = await (await fetch('/api/v1/sales-invoices/' + id)).json();
      return invoice.e_invoice.has_ubl;
    }, first, { timeout: 90000, polling: 2000 });
    await page.goto(`${BASE}/satis/${first}`);
    await action(page, 'Resmî dosya (XML)');
    await closeActions(page);
  });
  await step('refused-stays-draft', async () => {
    const id = await draft(1);
    ministry.state.refuse = ['GECERSIZ_VKN', 'Müşterinin VKN bilgisi bulunamadı.'];
    await page.goto(`${BASE}/satis/${id}`);
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const panel = page.getByRole('region', { name: 'Faturayı kes' });
    await panel.getByRole('button', { name: 'e-Fatura kes' }).click();
    await panel.getByRole('alert').first().waitFor();
    await shot('8-reddedildi');
    await page.reload();
    await page.getByRole('heading', { name: 'Taslak fatura' }).waitFor();
  });
  await step('cancel-at-the-ministry', async () => {
    await page.goto(`${BASE}/satis/${first}`);
    await (await action(page, 'İptal et')).click();
    await page.getByText(/Maliye'de de iptal eder\. Son iptal günü/).waitFor();
    await page.getByLabel(/neden/i).first().fill('Yanlış ürün');
    await shot('9-iptal');
    await page.getByRole('button', { name: /^Faturayı iptal et$|^İptal et$/ }).last().click();
    await page.getByText('iptal', { exact: true }).first().waitFor();
    if (ministry.worlds.production.cancelled.size !== 1) throw new Error('Maliye\'de iptal edilmedi');
  });

  // Gelen faturalar (Aşama 5).
  const arrive = (number, items, kdv, gross) => {
    const code = crypto.randomUUID();
    const now = new Date().toISOString();
    ministry.incoming.push({
      faturaNo: number, dogrulamaKodu: code, paraBirimi: 'TRY', kur: null, faturaTarihi: now, olusturmaTarihi: now,
      tedarikciUnvan: 'DENİZ TEDARİK LTD.', iptalEdildigiTarih: null, aciklama: null,
      tedarikci: { unvan: 'DENİZ TEDARİK LTD.', vkn: '555666777', sehir: 'Gazimağusa', adresSatir1: 'Liman Yolu 3', telefon: '0392 111 11 11' },
      malHizmetler: items.map(([adi, kod, miktar, fiyat, oran, vergi]) => ({
        adi, saticiUrunKodu: kod, birimMiktari: miktar, birimTur: 'Kutu', birimTurKod: 'BX', birimFiyat: fiyat,
        iskontoVeEkUcretler: [], vergiler: [{ vergiKodu: '0002', vergiOrani: oran, vergiTutari: vergi }],
      })),
      faturaToplami: gross, iskontoToplami: '0', kdvToplami: kdv, vergiDahilToplam: gross,
    });
    return code;
  };
  const denetle = async () => {
    await page.goto(BASE + '/gelen-faturalar');
    await page.getByRole('button', { name: 'Şimdi denetle' }).click();
    await page.getByText('Gelen faturalar denetlendi.').waitFor();
  };
  let purchase;
  await step('incoming-goods-and-freight', async () => {
    await page.goto(BASE + '/alis');
    await page.getByRole('main').getByRole('link', { name: 'Gelen e-Faturalar' }).click();
    arrive('DT-2026-1', [['Besiyeri 100 ml', 'B-7', '3', '33.335', '16', '16'], ['Nakliye', null, '1', '20', '5', '1']], '17', '137.01');
    await page.getByRole('button', { name: 'Şimdi denetle' }).click();
    await page.getByRole('link', { name: 'DENİZ TEDARİK LTD.' }).click();
    await page.getByText('137,01 TRY').waitFor();
    // Boş form neyin eksik olduğunu söyler.
    await page.getByRole('button', { name: 'Alışı kaydet' }).click();
    await page.getByText('3 yerde düzeltme gerekiyor.').waitFor();
    await page.getByText('Tedarikçiyi seçin ya da satıcıya kart açın.').waitFor();
    await shot('10-gelen-eksik');
    await page.getByRole('button', { name: 'Bu satıcıya tedarikçi kartı aç' }).click();
    await page.getByText('Tedarikçi açıldı.').waitFor();
    const lines = page.getByRole('listitem').filter({ hasText: 'Mal değil, masraf' });
    const goods = lines.filter({ hasText: 'Besiyeri' });
    await goods.getByRole('searchbox').fill('MED');
    await page.getByRole('option', { name: /KÜLTÜR BESİYERİ/ }).click();
    await goods.getByText('KÜLTÜR BESİYERİ · MED-1').waitFor();
    const next = iso(new Date(Date.now() + 300 * 86400000));
    await goods.getByLabel('Stoğa girecek adet').fill('100');
    await goods.getByLabel('SKT', { exact: true }).fill(next);
    await goods.getByRole('button', { name: 'Başka SKT ekle' }).click();
    await goods.getByLabel('Stoğa girecek adet').nth(1).fill('200');
    await goods.getByLabel('SKT', { exact: true }).nth(1).fill(iso(new Date(Date.now() + 400 * 86400000)));
    const freight = lines.filter({ hasText: 'Nakliye' });
    await freight.getByLabel('Mal değil, masraf').check();
    await freight.locator('select').selectOption({ index: 1 });
    if (await page.getByText('Ürünü seçin.').count()) throw new Error('düzeltilen satırın hatası kaldı');
    await shot('11-gelen-dolu');
    await page.setViewportSize({ width: 390, height: 800 });
    await fits();
    await shot('11-gelen-dolu-telefon');
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.getByRole('button', { name: 'Alışı kaydet' }).click();
    await page.getByText('Bu fatura Dirhem\'de kayıtlı.').waitFor();
    await page.getByRole('link', { name: 'Masraf: Nakliye' }).waitFor();
    await shot('12-gelen-kayitli');
    await page.getByRole('link', { name: 'Alış DT-2026-1' }).click();
    await page.getByRole('main').getByRole('link', { name: 'Gelen e-Fatura' }).waitFor();
    await page.getByText('116,01 TRY').first().waitFor();
    purchase = page.url();
  });
  await step('incoming-remembers', async () => {
    const code = arrive('DT-2026-2', [['Besiyeri 100 ml', 'B-7', '2', '30', '16', '9.6'], ['Nakliye', null, '1', '20', '5', '1']], '10.6', '90.6');
    await denetle();
    await page.goto(`${BASE}/gelen-faturalar/${code}`);
    await page.getByText('KÜLTÜR BESİYERİ · MED-1').waitFor();
    if (await page.getByLabel('Stoğa girecek adet').inputValue() !== '200') throw new Error('adet hatırlanmadı');
    if (!(await page.getByLabel('Mal değil, masraf').nth(1).isChecked())) throw new Error('masraf hatırlanmadı');
  });
  // Kayıt bekleyen fatura menüde sayıyla görünür: satırda, grup kapalıyken "Alış" başlığında,
  // telefonda menü düğmesinde nokta.
  await step('incoming-badge-in-the-menu', async () => {
    // Sonraki adım bu sayfadan devam eder.
    const back = page.url();
    const menu = page.getByRole('navigation', { name: 'Ana menü' });
    await menu.getByRole('link', { name: 'Gelen e-Faturalar 1 kayıt bekliyor' }).waitFor();
    // Senaryolarda bütün gruplar açık başlar (lib.cjs): grup kapatılır, sonra yeniden açılır.
    await page.goto(BASE + '/');
    await menu.getByRole('button', { name: 'Alış', exact: true }).click();
    await menu.getByRole('button', { name: 'Alış 1 kayıt bekliyor' }).waitFor();
    await shot('12-gelen-menu-rozeti');
    await menu.getByRole('button', { name: 'Alış 1 kayıt bekliyor' }).click();
    await menu.getByRole('link', { name: 'Gelen e-Faturalar 1 kayıt bekliyor' }).waitFor();
    await page.setViewportSize({ width: 390, height: 800 });
    await page.getByRole('button', { name: 'Menü', exact: true }).locator('span').waitFor();
    await shot('12-gelen-menu-rozeti-telefon');
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(back);
  });
  await step('incoming-suggests-the-same-code', async () => {
    const other = arrive('DT-2026-9', [['Petri kabı', 'dsh-100', '1', '10', '5', '0.5']], '0.5', '10.5');
    const remembered = page.url();
    await denetle();
    await page.goto(`${BASE}/gelen-faturalar/${other}`);
    await page.getByText('100 MM DISH · DSH-100').waitFor();
    await page.getByText('kod aynı, kontrol edin').waitFor();
    await shot('12-gelen-kod-ayni');
    await page.getByRole('button', { name: 'Ürünü değiştir' }).click();
    if (await page.getByText('kod aynı, kontrol edin').count()) throw new Error('işaret kaldı');
    await (await action(page, 'Kaydetme')).click();
    const panel = page.getByRole('region', { name: 'Fatura kaydedilmesin mi?' });
    await panel.getByRole('textbox').fill('Deneme');
    await panel.getByRole('button', { name: 'Kaydetme' }).click();
    await page.getByText('Kaydedilmeme nedeni: Deneme').waitFor();
    await page.goto(remembered);
    await page.getByText('KÜLTÜR BESİYERİ · MED-1').waitFor();
    if (await page.getByText('kod aynı, kontrol edin').count()) throw new Error('hatırlanan ürün işaretli');
  });
  await step('incoming-dismiss-and-restore', async () => {
    await (await action(page, 'Kaydetme')).click();
    await page.getByRole('region', { name: 'Fatura kaydedilmesin mi?' }).getByRole('textbox').fill('Kişisel alışveriş');
    await page.getByRole('region', { name: 'Fatura kaydedilmesin mi?' }).getByRole('button', { name: 'Kaydetme' }).click();
    await page.getByText('Kaydedilmeme nedeni: Kişisel alışveriş').waitFor();
    await (await action(page, 'Yeniden kayda al')).click();
    await page.getByRole('button', { name: 'Alışı kaydet' }).waitFor();
  });
  await step('incoming-expense', async () => {
    const code = arrive('DT-2026-3', [['Akaryakıt', null, '10', '30', '16', '48']], '48', '348');
    await denetle();
    await page.goto(`${BASE}/gelen-faturalar/${code}`);
    const menu = page.getByRole('navigation', { name: 'Ana menü' });
    await menu.getByRole('link', { name: 'Gelen e-Faturalar 2 kayıt bekliyor' }).waitFor();
    await page.getByRole('radio', { name: 'Masraf' }).check();
    await page.getByRole('button', { name: 'Masrafı kaydet' }).click();
    await page.getByText('Gider kategorisini seçin.').waitFor();
    await page.locator('form').getByRole('combobox', { name: /Gider kategorisi/ }).selectOption({ index: 1 });
    await shot('13-gelen-masraf');
    await page.getByRole('button', { name: 'Masrafı kaydet' }).click();
    await page.getByRole('link', { name: 'Masraf: Akaryakıt' }).waitFor();
    // Sayfa değişmeden menüdeki sayı düşer.
    await menu.getByRole('link', { name: 'Gelen e-Faturalar 1 kayıt bekliyor' }).waitFor();
  });
  await step('incoming-cancelled-by-the-seller', async () => {
    ministry.incoming[0].iptalEdildigiTarih = new Date().toISOString();
    await denetle();
    await shot('14-gelen-liste');
    await page.goto(BASE + '/');
    const box = page.getByRole('region', { name: 'e-Fatura uyarıları' });
    await box.getByText(/tedarikçi bu faturayı Maliye'de iptal etti/).waitFor();
    await box.getByRole('link', { name: '1 gelen e-Fatura' }).waitFor();
    await shot('15-ana-sayfa');
    await page.goto(purchase);
    await (await action(page, 'İptal et')).click();
    await page.getByLabel(/neden/i).first().fill('Tedarikçi iptal etti');
    await page.getByRole('button', { name: 'Alışı iptal et' }).click();
    await page.getByText('Alış iptal edildi; partiler stoktan çıktı.').waitFor();
  });

  console.log('console problems:', problems.length ? problems : 'none');
  await browser.close();
  ministry.stop();
  process.exit(failed || problems.length ? 1 : 0);
})();
