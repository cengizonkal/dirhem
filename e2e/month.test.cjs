// Açılış (geçiş), KDV dökümü ve dönem kilidi, matbu formlar, form düzeni (Faz 2 3.4, 3.11, 3.13).
const { chromium, exe, BASE, out } = require('./lib.cjs');
(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, locale: 'tr-TR' });
  const problems = [];
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error') problems.push(m.text()); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-${name}.png`, fullPage: true }); }
  };
  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();
  // Veri: firma ayarları, ürünler, müşteri, banka.
  const ids = await page.evaluate(async () => {
    const put = async (u, b) => { const r = await fetch(u, { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify(b) }); if (!r.ok) throw new Error(u + ' ' + await r.text()); return r.json(); };
    const id = () => crypto.randomUUID();
    await put('/api/v1/settings', { legal_name: 'Firma', tax_office: null, tax_no: null, address: null, phone: null, rate_kind: 'buying', rate_date_rule: 'same_day', expiry_warn_days: [180, 90], invoice_max_lines: 15 });
    const lk = await (await fetch('/api/v1/lookups')).json();
    const vat = lk.tax_rates.find(t => t.percent.startsWith('5')).id;
    const product = (code, price) => ({ code, name: code + ' ürün', brand: null, kind: 'goods', category: null, tax_rate_id: vat, default_currency: 'EUR', list_price: price, expiry_tracked: false, units_per_box: null, reorder_level: null, is_active: true });
    await put('/api/v1/products/' + id(), product('A', '100'));
    await put('/api/v1/products/' + id(), product('B', '25'));
    const customer = (await put('/api/v1/parties/' + id(), { name: 'Klinik', is_customer: true, is_supplier: false, tax_office: null, tax_no: null, address: null, phone: null, email: null, default_currency: 'EUR', payment_term_days: 30, default_discount_percent: '0', credit_limits: [], supplier_origin: null, supplier_payment_terms: null, iban: null, swift: null, notes: null, is_active: true })).id;
    await put('/api/v1/money-accounts/' + id(), { kind: 'bank', name: 'Banka EUR', currency: 'EUR', iban: null, is_active: true });
    return { customer };
  });
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;

  // Açılışın her adımı onay ister: onay ne yazılacağını söyler; "Vazgeç" hiçbir şey yazmaz.
  const opening = async () => (await page.evaluate(async () => (await fetch('/api/v1/opening')).json()));
  const onay = box => box.getByRole('alertdialog', { name: 'Onay' });

  await step('opening-series', async () => {
    await page.getByRole('link', { name: 'Açılış (geçiş günü)' }).click();
    // Sayfanın başı dört adımı söyler: hiçbiri yapılmadı.
    const steps = page.getByRole('region', { name: 'Açılış adımları' });
    await steps.getByText('Gerekirse: önceki programda bu yıl fatura kestiyseniz yapın.').waitFor();
    if (await steps.getByText('Yapılmadı', { exact: false }).count() !== 3) throw new Error('yapılmayan adımlar listelenmedi');
    if (await steps.getByLabel('Geçiş günü').inputValue() !== today) throw new Error('geçiş günü bugün değil');
    const box = page.getByRole('region', { name: 'Fatura numarasının devri' });
    await box.getByText('Dirhem bu yıl henüz fatura kesmedi (sıradaki KM-2026-00001).', { exact: false }).waitFor();
    await box.getByLabel('Eski programın son numarası').fill('235');
    await box.getByRole('button', { name: 'Devral…' }).click();
    await onay(box).getByText('sıradaki fatura KM-2026-00236 numarasını alır', { exact: false }).waitFor();
    await onay(box).getByText('numara sonradan küçültülemez', { exact: false }).waitFor();
    // Vazgeçilirse numara devralınmaz.
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    if ((await opening()).last_invoice_number !== 0) throw new Error('onaysız devralındı');
    await box.getByRole('button', { name: 'Devral…' }).click();
    await onay(box).getByRole('button', { name: 'Devral', exact: true }).click();
    await box.getByText('son fatura numarası: 235 (sıradaki KM-2026-00236)', { exact: false }).waitFor();
    // Kutu ne yazıldığını ve adımın yapıldığını söyler.
    await box.getByText(/Yazıldı:.*sıradaki fatura KM-2026-00236/).waitFor();
    await box.getByText(/Bu adım \d\d\.\d\d\.\d{4} tarihinde yapıldı\./).waitFor();
    // Daha küçük numara sunucuya gitmeden reddedilir.
    await box.getByLabel('Eski programın son numarası').fill('10');
    await box.getByRole('button', { name: 'Devral…' }).click();
    await box.getByRole('alert').getByText('Numara küçültülemez', { exact: false }).waitFor();
  });
  await step('opening-money', async () => {
    const box = page.getByRole('region', { name: 'Kasa ve banka bakiyeleri' });
    const amount = box.getByRole('textbox', { name: /Banka EUR/ });
    // Okunamayan tutar hesabın altında nedeniyle yazar (nokta binlik ayırıcıdır).
    await amount.fill('5000.50');
    await box.getByRole('button', { name: 'Bakiyeleri aç…' }).click();
    await box.getByText('Nokta binlik ayırıcıdır; ondalık için virgül kullanın.', { exact: false }).waitFor();
    await box.getByRole('alert').getByText('1 hesapta düzeltme gerekiyor.', { exact: false }).waitFor();
    if (await amount.getAttribute('aria-invalid') !== 'true') throw new Error('hatalı tutar işaretlenmedi');
    await amount.fill('5.000');
    await box.getByRole('button', { name: 'Bakiyeleri aç…' }).click();
    // Onay hesap hesap tutarları ve para birimindeki toplamı söyler.
    await onay(box).getByText('1 hesabın açılış bakiyesi yazılacak:', { exact: false }).waitFor();
    await onay(box).getByText('• Banka EUR: 5.000,00 EUR', { exact: false }).waitFor();
    await onay(box).getByText('Toplam: 5.000,00 EUR.', { exact: false }).waitFor();
    await onay(box).getByText('Açılış kaydı geri alınamaz ve iptal edilemez.', { exact: false }).waitFor();
    if (await onay(box).getByText('zaten yapıldı').count()) throw new Error('ilk açılışta "zaten yapıldı" uyarısı');
    // Onay penceredir (açıkken form değiştirilemez); Esc vazgeçer, hiçbir şey yazılmaz.
    await page.keyboard.press('Escape');
    await onay(box).waitFor({ state: 'detached' });
    if ((await opening()).entries.some(e => e.kind === 'money')) throw new Error('Esc ile kapanan onay yazdı');
    await box.getByRole('button', { name: 'Bakiyeleri aç…' }).click();
    await onay(box).getByRole('button', { name: 'Bakiyeleri aç', exact: true }).click();
    await page.getByText('Kasa ve banka bakiyeleri açıldı.').waitFor();
    // Yazıldıktan sonra formu kapanır: kutuda tek bir yeşil bilgi kalır. Bilgi adımın yapıldığını
    // ve ne yazıldığını kendi para biriminde söyler; TL karşılığı gri ikinci bilgidir.
    const done = box.getByRole('status');
    await done.getByText(/kasa ve banka bakiyeleri.*Banka EUR: 5\.000,00 EUR/).waitFor();
    await done.getByText('Geçiş günü kuruyla karşılığı 250.000,00 TRY').waitFor();
    await done.getByText(/✓ Bu adım \d\d\.\d\d\.\d{4} tarihinde yapıldı \(Ali Yılmaz\)\./).waitFor();
    await page.getByRole('region', { name: 'Açılış adımları' }).getByText(/\d\d\.\d\d\.\d{4} tarihinde yapıldı \(Ali Yılmaz\)\./).first().waitFor();
    if (await amount.count()) throw new Error('yazılan adımın formu açık');
    // "Bir açılış daha gir" formu açar: kutu boştur, hesabın satırında açılış bakiyesi yazar.
    await done.getByRole('button', { name: 'Bir açılış daha gir' }).click();
    await box.getByText(/Açılış bakiyesi: 5\.000,00 EUR/).waitFor();
    if (await amount.inputValue() !== '') throw new Error('tutar kutuda kaldı: ' + await amount.inputValue());
    await box.getByText('Yeniden gönderirseniz öncekinin üstüne ikinci bir açılış yazılır', { exact: false }).waitFor();
    // İkinci gönderim: onay üstüne ikinci açılış yazılacağını söyler; vazgeçilince yazılmaz.
    await amount.fill('5.000');
    await box.getByRole('button', { name: 'Bakiyeleri aç…' }).click();
    await onay(box).getByText('zaten yapıldı. Onaylarsanız öncekinin üstüne ikinci bir açılış yazılır', { exact: false }).waitFor();
    await page.screenshot({ path: `${out}/month-0-acilis-uyari.png`, fullPage: true });
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    const money = (await opening()).entries.filter(e => e.kind === 'money');
    if (money.length !== 1 || money[0].total_try !== '250000.00') throw new Error('kasa açılışı: ' + JSON.stringify(money));
    await amount.fill('');
  });
  await step('opening-items', async () => {
    const box = page.getByRole('region', { name: 'Açık kalemler' });
    // Satırın bütün sorunları bir seferde, satırın altında.
    await box.getByRole('textbox', { name: 'Belge no' }).fill('KM-2026-00230');
    await box.getByRole('textbox', { name: 'Tutar' }).fill('4.2');
    await box.getByRole('button', { name: 'Kalemleri aç…' }).click();
    await box.getByText('Cari seçin ya da satırı silin. Belge tarihini seçin. Vadeyi seçin. Nokta binlik ayırıcıdır', { exact: false }).waitFor();
    await box.getByRole('alert').getByText('1 satırda düzeltme gerekiyor.', { exact: false }).waitFor();
    // Satırlar tarayıcıda saklanır: sayfa yenilenince geri gelir.
    await page.reload();
    await page.getByRole('region', { name: 'Açık kalemler' }).getByRole('textbox', { name: 'Belge no' }).waitFor();
    if (await box.getByRole('textbox', { name: 'Belge no' }).inputValue() !== 'KM-2026-00230') throw new Error('açık kalem taslağı saklanmadı');
    await box.getByRole('combobox', { name: 'Cari' }).selectOption({ label: 'Klinik' });
    await box.getByRole('textbox', { name: 'Belge no' }).fill('KM-2026-00230');
    await box.getByLabel('Belge tarihi').fill(today);
    await box.getByLabel('Vade', { exact: true }).fill(today);
    await box.getByRole('textbox', { name: 'Tutar' }).fill('4.200');
    // Boş bırakılan ikinci satır gönderilmez; onay bunu söyler.
    await box.getByRole('button', { name: 'Satır ekle' }).click();
    await box.getByRole('button', { name: 'Kalemleri aç…' }).click();
    await onay(box).getByText('1 açık kalem yazılacak: alacak 4.200,00 EUR; borç yok. 1 boş satır atlanır.', { exact: false }).waitFor();
    await onay(box).getByRole('button', { name: 'Kalemleri aç', exact: true }).click();
    await page.getByText('1 açık kalem').first().waitFor();
    await box.getByRole('status').getByText(/1 açık kalem/).waitFor();
    await box.getByRole('button', { name: 'Bir açılış daha gir' }).click();
    if (await box.getByRole('textbox', { name: 'Tutar' }).count() !== 1) throw new Error('satırlar temizlenmedi');
    if (await box.getByRole('textbox', { name: 'Tutar' }).inputValue() !== '') throw new Error('tutar kutuda kaldı');
  });
  await step('opening-stock', async () => {
    const box = page.getByRole('region', { name: 'Açılış stoğu' });
    const enter = box.getByRole('button', { name: 'Açılış stoğunu gir…' });
    await box.getByLabel('Toplam bedel (EUR)').fill('1.700');
    await box.getByRole('combobox', { name: 'Ürün' }).first().selectOption({ label: 'A ürün · A' });
    await box.getByRole('textbox', { name: 'Adet' }).first().fill('10');
    await box.getByRole('button', { name: 'Satır ekle' }).click();
    await box.getByRole('combobox', { name: 'Ürün' }).nth(1).selectOption({ label: 'B ürün · B' });
    await box.getByRole('textbox', { name: 'Adet' }).nth(1).fill('28');
    // Ürünü seçilmemiş boş satır atlanır ve atlandığı söylenir.
    await box.getByRole('button', { name: 'Satır ekle' }).click();
    if (!(await enter.isDisabled())) throw new Error('dağıtım gösterilmeden girilebiliyor');
    await box.getByRole('button', { name: 'Dağıtımı göster' }).click();
    await box.getByRole('cell', { name: '1.000,00' }).waitFor();
    await box.getByRole('cell', { name: '700,00' }).waitFor();
    await box.getByText('Ürün seçilmemiş 1 boş satır atlandı', { exact: false }).waitFor();
    // Form dağıtımdan sonra değişirse yeni dağıtım istenir: girilen, gösterilen satırlardır.
    await box.getByRole('textbox', { name: 'Adet' }).nth(1).fill('30');
    await box.getByText('Form değişti', { exact: false }).waitFor();
    if (!(await enter.isDisabled())) throw new Error('değişen form dağıtımı gösterilmeden girilebiliyor');
    // Ürünsüz ama dolu satır sorulur.
    await box.getByRole('textbox', { name: 'Adet' }).nth(2).fill('5');
    await box.getByRole('button', { name: 'Dağıtımı göster' }).click();
    // Hata satırın altında yazılır; kutunun altı hatalı satır sayısını söyler.
    await box.getByText('Ürün seçin ya da satırı silin.', { exact: true }).waitFor();
    await box.getByRole('alert').getByText('1 satırda düzeltme gerekiyor.', { exact: false }).waitFor();
    await box.getByRole('textbox', { name: 'Adet' }).nth(2).fill('');
    await box.getByRole('textbox', { name: 'Adet' }).nth(1).fill('28');
    await box.getByRole('button', { name: 'Dağıtımı göster' }).click();
    await box.getByRole('cell', { name: '700,00' }).waitFor();
    await enter.click();
    await onay(box).getByText('2 satır stok girilecek: toplam 38 adet, bedel 1.700,00 EUR (85.000,00 TRY). 2 satırın partisi "tahmini maliyet" olarak açılır.', { exact: false }).waitFor();
    await onay(box).getByText('1 boş satır atlanır.', { exact: false }).waitFor();
    await onay(box).getByRole('button', { name: 'Açılış stoğunu gir', exact: true }).click();
    await page.getByText(/Açılış stoğu .*: 2 kalem/).first().waitFor();
    await box.getByRole('status').getByText(/2 kalem, tahmini bedel 1\.700,00 EUR/).waitFor();
    await box.getByRole('button', { name: 'Bir açılış daha gir' }).waitFor();
    const stock = (await opening()).entries.filter(e => e.kind === 'stock');
    if (stock.length !== 1) throw new Error('stok açılışı: ' + stock.length);
  });
  await page.screenshot({ path: `${out}/month-1-acilis.png`, fullPage: true });

  await step('vat-and-lock', async () => {
    await page.getByRole('link', { name: 'KDV ve dönem kilidi' }).click();
    await page.getByText('Ödenecek KDV').waitFor();
    const box = page.getByRole('region', { name: 'Dönem kilidi' });
    const lockDate = async () => (await page.evaluate(async () => (await (await fetch('/api/v1/settings')).json()).period_lock_date));
    await box.getByText('Şu an dönem kilidi yok.').waitFor();
    // Kilit yokken kaldıracak bir şey yok: düğme görünmez.
    if (await box.getByRole('button', { name: 'Kilidi kaldır' }).count()) throw new Error('kilit yokken "Kilidi kaldır" görünüyor');
    await box.getByLabel('Kilit tarihi').fill('2026-10-31');
    await box.getByRole('button', { name: 'Kilitle' }).click();
    await page.getByText('Şu an 31.10.2026 ve öncesine kayıt atılamaz.').waitFor();
    // Kilidi geri almak ve bugünden sonraki tarih onay ister.
    await box.getByLabel('Kilit tarihi').fill('2026-09-30');
    await box.getByRole('button', { name: 'Kilitle' }).click();
    await onay(box).getByText('Kilit 31.10.2026 tarihinden 30.09.2026 tarihine geri alınacak', { exact: false }).waitFor();
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    await box.getByLabel('Kilit tarihi').fill(`${tomorrow.getFullYear()}-${String(tomorrow.getMonth() + 1).padStart(2, '0')}-${String(tomorrow.getDate()).padStart(2, '0')}`);
    await box.getByRole('button', { name: 'Kilitle' }).click();
    await onay(box).getByText('bugünden sonra: kilitlenirse bugün dahil o güne kadar yeni kayıt girilemez', { exact: false }).waitFor();
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    if (await lockDate() !== '2026-10-31') throw new Error('onaysız kilit değişti: ' + await lockDate());
    // "Kilidi kaldır" onay penceresiyle sorar; vazgeçilince kilit durur.
    await box.getByRole('button', { name: 'Kilidi kaldır' }).click();
    await onay(box).getByText('Dönem kilidi kaldırılacak: 31.10.2026 ve öncesine yeniden kayıt girilebilir', { exact: false }).waitFor();
    await page.screenshot({ path: `${out}/month-2-kilit-onay.png`, fullPage: true });
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    if (await lockDate() !== '2026-10-31') throw new Error('vazgeçince kilit kalktı');
    await box.getByRole('button', { name: 'Kilidi kaldır' }).click();
    await onay(box).getByRole('button', { name: 'Kilidi kaldır' }).click();
    await page.getByText('Dönem kilidi kaldırıldı.').waitFor();
    await box.getByText('Şu an dönem kilidi yok.').waitFor();
    if (await lockDate() !== null) throw new Error('kilit kalkmadı');
    await box.getByLabel('Kilit tarihi').fill('2026-10-31');
    await box.getByRole('button', { name: 'Kilitle' }).click();
    await page.getByText('Şu an 31.10.2026 ve öncesine kayıt atılamaz.').waitFor();
  });
  await page.screenshot({ path: `${out}/month-2-kdv.png`, fullPage: true });

  await step('forms', async () => {
    await page.getByRole('link', { name: 'Matbu formlar' }).click();
    const box = page.getByRole('region', { name: 'Boşa giden form' });
    const record = box.getByRole('button', { name: 'Boşa çıkar…' });
    if (!(await record.isDisabled())) throw new Error('numara ve neden yazılmadan kaydedilebiliyor');
    await box.getByLabel('Form no').fill('12');
    await box.getByLabel('Neden').fill('yazıcı sıkıştı');
    // Kayıt geri alınamaz: onay numarayı söyler.
    await record.click();
    await onay(box).getByText('12 numaralı form boşa giden form olarak kaydedilecek. Geri alınamaz', { exact: false }).waitFor();
    await onay(box).getByRole('button', { name: 'Vazgeç' }).click();
    if (await page.getByText('yazıcı sıkıştı').count()) throw new Error('onaysız kaydedildi');
    await record.click();
    await onay(box).getByRole('button', { name: 'Boşa çıkar', exact: true }).click();
    await page.getByText('12 numaralı form boşa çıkarıldı.').waitFor();
    await page.getByText('yazıcı sıkıştı').waitFor();
    // Aynı numara ikinci kez kaydedilmez: başarı bildirimi değil, açık bir mesaj.
    await box.getByLabel('Form no').fill('12');
    await box.getByLabel('Neden').fill('başka neden');
    await record.click();
    await onay(box).getByRole('button', { name: 'Boşa çıkar', exact: true }).click();
    await box.getByRole('alert').getByText('Bu numara zaten boşa çıkarılmış.').waitFor();
    await page.getByText('Boşa giden formlar (1)').waitFor();
    if (await page.getByRole('listitem').filter({ hasText: 'başka neden' }).count()) throw new Error('ikinci neden yazıldı');
    // Sıradaki matbu no: kullanılan en büyük numaranın bir fazlası; ilk matbu no ondan küçük
    // olamaz.
    const next = page.getByRole('region', { name: 'Sıradaki matbu no' });
    await next.getByText('Faturayı keserken önerilen matbu no: 13.').waitFor();
    await next.getByLabel('İlk matbu no').fill('5');
    await next.getByRole('button', { name: 'Kaydet' }).click();
    await next.getByText('12 numaralı form kullanıldı; sıradaki matbu no zaten 13.', { exact: false }).waitFor();
    await next.getByLabel('İlk matbu no').fill('5001');
    await next.getByRole('button', { name: 'Kaydet' }).click();
    await next.getByText('Faturayı keserken önerilen matbu no: 5001.').waitFor();
    await next.getByText('İlk matbu no 5001 olarak yazıldı.', { exact: false }).waitFor();
  });
  await page.screenshot({ path: `${out}/month-3-matbu.png`, fullPage: true });

  await step('layout', async () => {
    await page.getByRole('link', { name: 'Baskı denemesi' }).click();
    await page.getByLabel('Üst yarı başlangıcı').fill('29,5');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Form düzeni kaydedildi.').waitFor();
    await page.reload();
    const v = await page.getByLabel('Üst yarı başlangıcı').inputValue();
    if (v !== '29,5') throw new Error('kayıt ' + v);
    await page.getByLabel('Alt yarı başlangıcı').fill('10');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Alt yarı üst yarıdan sonra').waitFor();
    // "Varsayılana dön" kaydedilen ölçüleri siler: önce sorar, vazgeçilince düzen durur.
    const firstTop = async () => (await page.evaluate(async () => (await (await fetch('/api/v1/print-layouts/invoice-form')).json()).first_top));
    await page.getByRole('button', { name: 'Varsayılana dön' }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText('Kaydettiğiniz bütün ölçüler silinir', { exact: false }).waitFor();
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    if (await firstTop() !== 29.5) throw new Error('vazgeçince düzen değişti: ' + await firstTop());
    await page.getByRole('button', { name: 'Varsayılana dön' }).click();
    await confirm.getByRole('button', { name: 'Varsayılana dön' }).click();
    await page.getByText('Form düzeni varsayılana döndü.').waitFor();
    if (await firstTop() === 29.5) throw new Error('düzen varsayılana dönmedi');
  });
  await page.screenshot({ path: `${out}/month-4-duzen.png`, fullPage: true });
  const real = problems.filter(p => !/40[149]|422/.test(p));
  console.log('failed:', failed, 'problems:', real);
  await browser.close();
  process.exitCode = failed + real.length > 0 ? 1 : 0;
})();
