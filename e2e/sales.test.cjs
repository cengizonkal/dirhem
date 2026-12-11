// Satış: fatura kesme akışı (Faz 2 3.2–3.4). Veri: e2e/seed.sql.
const { chromium, exe, BASE, out, action, hasAction, actionNames, actionHref } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const watch = p => {
    p.on('pageerror', e => problems.push('pageerror: ' + e.message));
    p.on('console', m => { if (m.type() === 'error' && /panicked/.test(m.text())) console.log('PANIC', m.text().slice(0, 900)); if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  };
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  watch(page);
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };
  await login(page, 'ali', 'deneme-parola-1');

  // Çalışan kullanıcı.
  await page.evaluate(async () => {
    const roles = await (await fetch('/api/v1/roles')).json();
    const role = roles.find(r => r.name === 'Çalışan').id;
    await fetch('/api/v1/users/' + crypto.randomUUID(), { method: 'PUT', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ username: 'ayse', display_name: 'Ayşe Kaya', role_id: role, is_active: true, new_password: 'calisan-parola-1' }) });
  });

  const pickCustomer = async () => {
    const box = page.getByRole('searchbox', { name: 'Müşteri' });
    await box.fill('ışık');
    await page.getByRole('option', { name: /Işık Tüp Bebek/ }).dispatchEvent('mousedown');
    await page.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]').placeholder.includes('Işık'));
  };
  const productSearch = () => page.getByRole('searchbox', { name: 'Ürün ekle' });

  let firstUrl;
  await step('new-invoice-multi-select', async () => {
    await page.getByRole('link', { name: 'Satış faturaları', exact: true }).click();
    await page.getByRole('button', { name: 'Yeni fatura' }).click();
    await page.waitForURL('**/satis/yeni');
    await pickCustomer();
    // Sonuçta satış fiyatı ve satılabilir stok yazar; "Seçilenleri ekle" kutu işaretlenince çıkar.
    await productSearch().fill('DSH');
    const dish = page.getByRole('option', { name: /100 MM DISH · Marka A · DSH-100/ });
    await dish.getByText('satış 42,50 EUR', { exact: true }).waitFor();
    await dish.getByText('stok 16 adet', { exact: true }).waitFor();
    await page.getByText(/Ürüne basın, ürün eklenir\. Birden çok ürün için kutularını işaretleyin\./).waitFor();
    if (await page.getByRole('button', { name: /Seçilenleri ekle/ }).count()) throw new Error('işaretsiz "Seçilenleri ekle" görünüyor');
    // Birden çok ürün kutularla işaretlenir, "Seçilenleri ekle" birlikte ekler.
    await page.getByRole('option', { name: /100 MM DISH · Marka A · DSH-100/ }).getByRole('checkbox').check();
    await productSearch().fill('PIP');
    await page.getByRole('option', { name: /ICSI PIPET · PIP-1/ }).getByRole('checkbox').check();
    await page.getByRole('button', { name: 'Seçilenleri ekle (2)' }).click();
    await page.getByText('100 MM DISH · Marka A · DSH-100').first().waitFor();
    await page.getByText('ICSI PIPET · PIP-1').first().waitFor();
    await page.getByText('öneri 42,50 · liste fiyatı').waitFor();
    await page.getByText('öneri 12,75 · liste fiyatı').waitFor();
    // Kalemde miktarın altında stok yazar.
    await page.getByText('stok 16 adet', { exact: true }).waitFor();
    await page.getByText('stok 3 adet', { exact: true }).waitFor();
    // Yeni satırın miktarına odaklanılır.
    const focused = await page.evaluate(() => document.activeElement && document.activeElement.getAttribute('inputmode'));
    if (focused !== 'numeric') throw new Error('focus ' + focused);
  });
  await step('keyboard-enter-flow', async () => {
    // Miktar → fiyat → iskonto → ürün araması.
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    const label = await page.evaluate(() => document.activeElement && document.activeElement.getAttribute('aria-label'));
    if (label !== 'Ürün ekle') throw new Error('focus ' + label);
  });
  await step('lot-pick', async () => {
    await page.getByRole('button', { name: 'Parti' }).first().click();
    // Parti seçimi satırın içinde açılır (pencere değil).
    const dlg = page.getByRole('region', { name: /Parti seçimi/ });
    await dlg.getByRole('cell', { name: /SKT|\d\d\.\d\d\.\d{4}/ }).first().waitFor();
    const inputs = dlg.getByRole('textbox', { name: 'Bu partiden' });
    await inputs.nth(1).fill('1');
    await dlg.getByRole('button', { name: 'Uygula' }).click();
    await page.getByText('1 parti seçildi').waitFor();
  });
  await step('totals-and-try', async () => {
    await page.getByText('Genel toplam').waitFor();
    await page.getByText('TL karşılığı').waitFor();
    await page.getByText('2 / 15 kalem').waitFor();
  });
  await step('save-draft', async () => {
    await page.getByRole('button', { name: 'Taslağı kaydet' }).click();
    await page.getByText('Taslak kaydedildi.').waitFor();
    await page.waitForFunction(() => /\/satis\/[0-9a-f-]{36}$/.test(location.pathname));
    // Kaydedilen fatura taslaktır: başlık yenilemeden de "Taslak fatura" der.
    await page.getByRole('heading', { name: 'Taslak fatura' }).waitFor();
    firstUrl = page.url();
  });
  await page.screenshot({ path: `${out}/1-taslak.png`, fullPage: true });
  await step('post-needs-confirmation', async () => {
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const dlg = page.getByRole('region', { name: 'Faturayı kes' });
    await dlg.getByText('KM-2026-00001').waitFor();
    await dlg.getByText(/Fatura kuru: 1 EUR =/).waitFor();
    await dlg.getByRole('button', { name: 'Faturayı kes' }).click();
    await dlg.getByText('Yazıcıdaki formun numarasını kontrol edip onaylayın.').waitFor();
    await page.screenshot({ path: `${out}/2-kesinlestirme.png` });
    await dlg.getByRole('checkbox').check();
    await dlg.getByRole('button', { name: 'Faturayı kes' }).click();
    await page.getByText('Fatura kesildi: KM-2026-00001').waitFor();
    await actionHref(page, 'Yazdır (PDF)');
    await page.getByText(/Parti: SKT/).first().waitFor();
  });
  await page.screenshot({ path: `${out}/3-kesildi.png`, fullPage: true });
  await step('pdf', async () => {
    const href = await actionHref(page, 'Yazdır (PDF)');
    const result = await page.evaluate(async url => {
      const r = await fetch(url);
      const bytes = new Uint8Array(await r.arrayBuffer());
      return { status: r.status, type: r.headers.get('content-type'), magic: String.fromCharCode(...bytes.slice(0, 4)) };
    }, href);
    if (result.status !== 200 || !result.type.startsWith('application/pdf') || result.magic !== '%PDF') throw new Error(JSON.stringify(result));
  });

  // KDV'siz (%0) kalemi olan fatura onaysız kesilmez; onay "Faturayı kes" bölümündedir.
  await step('vat-free-needs-approval', async () => {
    await page.goto(BASE + '/satis/yeni');
    await pickCustomer();
    await productSearch().fill('DSH');
    await productSearch().press('Enter');
    await page.getByRole('textbox', { name: 'Birim fiyat' }).waitFor();
    await page.getByLabel('KDV').first().selectOption({ label: '%0' });
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const dlg = page.getByRole('region', { name: 'Faturayı kes' });
    await dlg.getByText("KDV'siz satış", { exact: true }).waitFor();
    await dlg.getByText("Bu fatura KDV'siz (%0) kesilecek.").waitFor();
    const cut = dlg.getByRole('button', { name: 'Faturayı kes' });
    if (!(await cut.isDisabled())) throw new Error("KDV'siz satış onaysız kesilebiliyor");
    const why = dlg.getByText("Kesmek için KDV'siz satışı onaylayın.");
    await why.waitFor();
    await page.screenshot({ path: `${out}/2b-kdvsiz-onay.png` });
    await dlg.getByRole('checkbox', { name: "KDV'siz satışı onaylıyorum." }).check();
    await why.waitFor({ state: 'detached' });
    if (await cut.isDisabled()) throw new Error('onaydan sonra düğme kapalı');
    // Kesilmez: taslak silinir, fatura numaraları sonraki adımlarda değişmesin.
    await dlg.getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByRole('button', { name: 'Taslağı sil' }).click();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Sil', exact: true }).click();
    await page.waitForURL(/\/satis$/);
  });

  // Stok yetmeyen fatura: PIP'ten 2 kaldı, 5 istenir.
  let secondUrl;
  await step('shortage-with-approval', async () => {
    await page.goto(BASE + '/satis/yeni');
    await pickCustomer();
    await productSearch().fill('PIP');
    await productSearch().press('Enter');
    const qty = page.getByRole('textbox', { name: 'Miktar (adet)' }).first();
    // Eksik kesmeden önce görünür: miktarın altında stok, satırda eksik adet.
    await page.getByText('stok 2 adet', { exact: true }).waitFor();
    await qty.fill('5');
    await page.getByText('Stok yetmiyor, 3 adet eksik. Faturayı keserken eksik kısım için onay istenir.').waitFor();
    await page.getByRole('button', { name: 'Faturayı kes…' }).click();
    const dlg = page.getByRole('region', { name: 'Faturayı kes' });
    await dlg.getByText('Stok yetmiyor', { exact: true }).waitFor();
    await dlg.getByText(/5 istendi, 2 var; 3 adet stoğu bekleyecek/).waitFor();
    await dlg.getByRole('checkbox').check();
    if (!(await dlg.getByRole('button', { name: 'Faturayı kes' }).isDisabled())) throw new Error('should wait for reason');
    // Kapalı düğmenin altında nedeni yazar.
    const why = dlg.getByText('Kesmek için eksik satırda neden seçin.');
    await why.waitFor();
    await dlg.getByRole('combobox', { name: 'Bekleme nedeni' }).selectOption('Ödünç mal gelecek');
    await why.waitFor({ state: 'detached' });
    await dlg.getByRole('button', { name: 'Faturayı kes' }).click();
    await page.getByText('Fatura kesildi: KM-2026-00002').waitFor();
    await page.getByText('stoğu bekliyor').waitFor();
    secondUrl = page.url();
  });

  // Ödeme durumu: tahsilat faturaya eşlendikçe başlıkta, toplamlarda ve listede görünür.
  await step('paid-status', async () => {
    const customer = '01900000-0000-7000-8000-0000000000c1';
    const id = secondUrl.split('/').pop();
    await page.getByRole('heading', { name: /KM-2026-00002/ }).getByText('ödenmedi', { exact: true }).waitFor();
    // Kesilen faturanın işlemleri sağ üstteki "İşlemler" menüsündedir; iptal kırmızı yazar.
    const names = (await actionNames(page)).join(' | ');
    if (names !== 'Yazdır (PDF) | Tahsilat gir | Aynısından yeni | İptal et') throw new Error('fatura işlemleri: ' + names);
    const collect = await actionHref(page, 'Tahsilat gir');
    if (collect !== `/tahsilat/yeni?cari=${customer}&fatura=${id}`) throw new Error('tahsilat bağlantısı ' + collect);
    const gross = Number((await page.evaluate(async id => (await (await fetch('/api/v1/sales-invoices/' + id)).json()).gross_amount, id)));
    // Havale tahsilatı, bu faturaya eşlenmiş.
    const account = crypto.randomUUID();
    const pay = amount => page.evaluate(async ([customer, id, account, amount]) => {
      const call = async (method, url, data) => {
        const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(data) });
        if (!r.ok) throw new Error(url + ' ' + r.status + ' ' + await r.text());
      };
      if (!(await fetch('/api/v1/money-accounts/' + account)).ok) {
        await call('PUT', '/api/v1/money-accounts/' + account, { kind: 'bank', name: 'Banka EUR', currency: 'EUR', iban: null, is_active: true });
      }
      const payment = crypto.randomUUID();
      await call('PUT', '/api/v1/payments/' + payment, {
        direction: 'in', party_id: customer, payment_date: new Date().toLocaleDateString('sv-SE'), method: 'transfer',
        money_account_id: account, cheque: null, currency: 'EUR', amount, conversion_rate: null, import_file_id: null,
        notes: null, allocations: [{ document_id: id, settled_amount: amount }],
      });
      await call('POST', `/api/v1/payments/${payment}/post`, {});
    }, [customer, id, account, amount]);
    const euro = n => n.toLocaleString('tr-TR', { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + ' EUR';
    await pay('20');
    await page.reload();
    await page.getByRole('heading', { name: /KM-2026-00002/ }).getByText(`kalan ${euro(gross - 20)}`, { exact: true }).waitFor();
    await page.getByText('Tahsil edilen', { exact: true }).locator('..').getByText('20,00 EUR', { exact: true }).waitFor();
    await page.getByText('Kalan', { exact: true }).locator('..').getByText(euro(gross - 20), { exact: true }).waitFor();
    await (await action(page, 'Tahsilat gir')).waitFor();
    await page.screenshot({ path: `${out}/3b-kismen-odendi.png`, fullPage: true });
    await pay((gross - 20).toFixed(2));
    await page.reload();
    await page.getByRole('heading', { name: /KM-2026-00002/ }).getByText('ödendi', { exact: true }).waitFor();
    if (await hasAction(page, 'Tahsilat gir')) throw new Error('ödenen faturada "Tahsilat gir" var');
  });

  await step('cancel-and-reissue', async () => {
    await page.goto(firstUrl);
    await (await action(page, 'İptal et')).click();
    const dlg = page.getByRole('region', { name: /iptal edilsin mi/ });
    await dlg.getByRole('button', { name: 'Faturayı iptal et' }).click();
    await dlg.getByText('İptal nedenini yazın.').waitFor();
    await dlg.getByRole('textbox').fill('yanlış adet');
    await dlg.getByRole('button', { name: 'Faturayı iptal et' }).click();
    await page.getByText('Fatura iptal edildi').waitFor();
    await page.getByText('İptal nedeni:').waitFor();
    await page.getByRole('button', { name: 'Düzelterek yeniden kes' }).click();
    await page.getByText('Kopya taslak olarak açıldı').waitFor();
    await page.getByText(/yerine düzeltilerek kesilecek/).waitFor();
    await page.getByText('100 MM DISH · DSH-100').first().waitFor();
  });
  await page.screenshot({ path: `${out}/4-yeniden-kes.png`, fullPage: true });

  await step('agreed-price', async () => {
    const customer = '01900000-0000-7000-8000-0000000000c1';
    // Müşterinin anlaşmalı fiyatları: ürün kodu → fiyat.
    const agreed = () => page.evaluate(async customer => {
      const list = await (await fetch('/api/v1/customer-prices?customer_id=' + customer)).json();
      return Object.fromEntries(list.map(p => [p.product.split(' · ').pop(), Number(p.unit_price)]));
    }, customer);
    const make = n => page.getByRole('button', { name: 'Anlaşmalı yap' }).nth(n);
    const price = page.getByRole('textbox', { name: 'Birim fiyat' });
    // Kaydedilemeyen fiyatın hatası satırda görünür (bildirim olarak geçip gitmez).
    await price.nth(0).fill('1,23456');
    await make(0).click();
    await page.getByText('Anlaşmalı fiyat kaydedilemedi: Fiyat en çok 4 ondalık basamak taşıyabilir.').waitFor();
    if (Object.keys(await agreed()).length) throw new Error('hatalı fiyat kaydedildi');
    await price.nth(0).fill('42,50');
    await make(0).click();
    await page.getByText('Anlaşmalı fiyat kaydedildi: 42,50 EUR').waitFor();
    await page.getByText(/anlaşmalı fiyat$/).first().waitFor();
    await page.getByText(/Anlaşmalı fiyat kaydedilemedi/).waitFor({ state: 'detached' });
    // Var olan anlaşmalı fiyatın üzerine yazmadan önce satırın içinde sorulur.
    await price.nth(0).fill('40');
    await make(0).click();
    const ask = page.getByRole('alertdialog', { name: 'Onay' });
    await ask.getByText('100 MM DISH · DSH-100 için anlaşmalı fiyat 42,50 EUR; 40,00 EUR olarak değiştirilsin mi?', { exact: false }).waitFor();
    // Soru telefon genişliğinde de sayfayı taşırmaz.
    const fitsPhone = async (name, box) => {
      await page.setViewportSize({ width: 390, height: 800 });
      // Menü dar ekranda kayarak kapanır; geçiş bitsin.
      await page.waitForTimeout(400);
      await box.scrollIntoViewIfNeeded();
      const extra = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      await page.screenshot({ path: `${out}/${name}-telefon.png` });
      await page.setViewportSize({ width: 1280, height: 900 });
      await page.waitForTimeout(400);
      await box.scrollIntoViewIfNeeded();
      await page.screenshot({ path: `${out}/${name}.png` });
      if (extra > 1) throw new Error(`${name}: sayfa telefonda ${extra} px taşıyor`);
    };
    await fitsPhone('5a-anlasmali-degistir-onayi', ask);
    await ask.getByRole('button', { name: 'Vazgeç' }).click();
    await ask.waitFor({ state: 'detached' });
    if ((await agreed())['DSH-100'] !== 42.5) throw new Error('vazgeçilen değişiklik kaydedildi: ' + JSON.stringify(await agreed()));
    await make(0).click();
    await ask.getByRole('button', { name: 'Fiyatı değiştir' }).click();
    await page.getByText('Anlaşmalı fiyat kaydedildi: 40,00 EUR').waitFor();
    if ((await agreed())['DSH-100'] !== 40) throw new Error('onaylanan değişiklik kaydedilmedi: ' + JSON.stringify(await agreed()));
    // Aynı fiyat yeniden sorulmaz, yeniden kaydedilmez.
    await make(0).click();
    await page.getByText('Anlaşmalı fiyat zaten 40,00 EUR.').waitFor();
    // Anlaşmalı fiyatı olmayan üründe soru çıkmaz.
    await make(1).click();
    await page.getByText('Anlaşmalı fiyat kaydedildi: 12,75 EUR').waitFor();
    if (await ask.count()) throw new Error('ilk anlaşmalı fiyatta onay soruldu');

    await page.goto(BASE + '/cariler/' + customer);
    await page.getByRole('button', { name: /Anlaşmalı fiyatlar/ }).click();
    const box = page.getByRole('region', { name: 'Anlaşmalı fiyatlar' });
    const dish = box.getByRole('listitem').filter({ hasText: '100 MM DISH · Marka A · DSH-100' });
    const pipet = box.getByRole('listitem').filter({ hasText: 'ICSI PIPET · PIP-1' });
    await dish.getByText('40,00 EUR', { exact: true }).waitFor();
    // Son fatura fiyatı yanında yazar (iptal edilen fatura sayılmaz: DISH'te yok).
    await dish.getByText('son değiştiren Ali Yılmaz', { exact: true }).waitFor();
    await pipet.getByText('son fatura fiyatı 12,75 EUR · son değiştiren Ali Yılmaz', { exact: true }).waitFor();
    await dish.getByRole('button', { name: 'Değiştir', exact: true }).click();
    // Kaydedilemeyen fiyatın hatası kutuda, fiyatın altında görünür.
    await dish.getByRole('textbox', { name: 'Anlaşmalı fiyat' }).fill('1,23456');
    await dish.getByRole('button', { name: 'Kaydet', exact: true }).click();
    await dish.getByRole('alert').getByText('Anlaşmalı fiyat kaydedilemedi: Fiyat en çok 4 ondalık basamak taşıyabilir.').waitFor();
    await dish.getByRole('textbox', { name: 'Anlaşmalı fiyat' }).fill('41,25');
    await dish.getByRole('textbox', { name: 'Anlaşmalı fiyat' }).press('Enter');
    await page.getByText('Anlaşmalı fiyat kaydedildi.').waitFor();
    await dish.getByText('41,25 EUR', { exact: true }).waitFor();
    // Enter yalnızca fiyatı kaydetti: carinin sayfası açık.
    if (!page.url().endsWith('/cariler/' + customer)) throw new Error('cari sayfasından çıkıldı: ' + page.url());
    await page.getByRole('heading', { name: 'Işık Tüp Bebek Merkezi' }).waitFor();
    // "Kaldır" hemen silmez: ürünün adıyla sorar; "Vazgeç" fiyatı korur.
    await pipet.getByRole('button', { name: 'Kaldır', exact: true }).click();
    const confirm = pipet.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText(/ICSI PIPET · PIP-1 için anlaşmalı fiyat \(12,75 EUR\) kaldırılacak\. Sonraki faturada son fatura fiyatı, o da yoksa liste fiyatı önerilir\./).waitFor();
    await fitsPhone('5b-anlasmali-kaldir-onayi', confirm);
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await confirm.waitFor({ state: 'detached' });
    if ((await agreed())['PIP-1'] !== 12.75) throw new Error('vazgeçilen kaldırma yapıldı');
    await pipet.getByRole('button', { name: 'Kaldır', exact: true }).click();
    await confirm.getByRole('button', { name: 'Kaldır', exact: true }).click();
    await page.getByText('Anlaşmalı fiyat kaldırıldı.').waitFor();
    await pipet.waitFor({ state: 'detached' });
    if (JSON.stringify(await agreed()) !== JSON.stringify({ 'DSH-100': 41.25 })) throw new Error('kalan fiyatlar: ' + JSON.stringify(await agreed()));
  });
  await page.screenshot({ path: `${out}/5-anlasmali-fiyatlar.png`, fullPage: true });

  await step('sixteen-lines', async () => {
    // Cari sayfasından açılan fatura (`?cari=`) müşteriyi seçili getirir.
    await page.goto(BASE + '/satis/yeni?cari=01900000-0000-7000-8000-0000000000c1');
    await page.waitForFunction(() => document.querySelector('input[aria-label="Müşteri"]')?.placeholder.includes('Işık'));
    // Bulunamayan ürün: yeni ürün formu yeni sekmede açılır, fatura kalır.
    await productSearch().fill('böyle bir ürün yok');
    await page.getByText('"böyle bir ürün yok" bulunamadı.').waitFor();
    const create = page.getByRole('link', { name: 'Yeni ürün aç' });
    if (await create.getAttribute('href') !== '/urunler/yeni' || await create.getAttribute('target') !== '_blank') throw new Error('yeni ürün bağlantısı');
    await productSearch().fill('TEST');
    const options = page.getByRole('option', { name: /Deneme ürünü/ });
    await options.first().waitFor();
    await options.first().getByText('stokta yok', { exact: true }).waitFor();
    const n = await options.count();
    if (n !== 16) throw new Error('options ' + n);
    for (let i = 0; i < n; i++) await options.nth(i).getByRole('checkbox').check();
    await page.getByRole('button', { name: 'Seçilenleri ekle (16)' }).click();
    await page.getByText('16 / 15 kalem').waitFor();
    await page.getByText(/Matbu forma en çok 15 kalem sığar/).waitFor();
    if (!(await page.getByRole('button', { name: 'Taslağı kaydet' }).isDisabled())) throw new Error('save enabled');
    await page.getByRole('button', { name: 'Satırı sil' }).first().click();
    await page.getByText('15 / 15 kalem').waitFor();
    await page.getByText('Kalem sınırına yaklaşıldı (15).').waitFor();
  });
  await page.screenshot({ path: `${out}/6-kalem-siniri.png` });

  await step('global-search-invoice', async () => {
    await page.goto(BASE + '/');
    await page.getByRole('button', { name: 'Çıkış' }).waitFor();
    await page.keyboard.press('/');
    await page.keyboard.type('KM-2026-00002');
    await page.getByRole('option', { name: /KM-2026-00002/ }).waitFor();
    await page.keyboard.press('Enter');
    await page.waitForURL(secondUrl);
    await page.getByText('stoğu bekliyor').waitFor();
  });

  await step('list-filters', async () => {
    await page.goto(BASE + '/satis');
    await page.getByRole('link', { name: 'KM-2026-00001' }).waitFor();
    // Taslağın kartında numara yerine "Taslak fatura" yazar; durum ikinci kez yazılmaz.
    const draft = page.getByRole('listitem').filter({ has: page.getByRole('link', { name: 'Taslak fatura' }) });
    await draft.waitFor();
    if (await draft.getByText('taslak', { exact: true }).count()) throw new Error('"Taslak taslak"');
    // Ödeme durumu kartta.
    await page.getByRole('listitem').filter({ hasText: 'KM-2026-00002' }).getByText('ödendi', { exact: true }).waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('cancelled');
    await page.getByText('1 fatura').waitFor();
    await page.getByRole('combobox', { name: 'Durum' }).selectOption('');
    await page.getByRole('searchbox', { name: 'Faturalarda ara' }).fill('00002');
    await page.getByText('1 fatura').waitFor();
  });
  await page.getByRole('searchbox', { name: 'Faturalarda ara' }).fill('');
  await page.getByRole('combobox', { name: 'Durum' }).selectOption('');
  await page.waitForTimeout(300);
  await page.screenshot({ path: `${out}/7-liste.png` });

  // Çalışan: iptal düğmesi yok.
  const emp = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  watch(emp);
  await step('employee-no-cancel', async () => {
    await login(emp, 'ayse', 'calisan-parola-1');
    await emp.goto(secondUrl);
    await actionHref(emp, 'Yazdır (PDF)');
    if (await hasAction(emp, 'İptal et')) throw new Error('cancel visible');
    // Kalem tablosu telefonda sığar: "Tutar" sütunu kesilmez.
    const cut = await emp.evaluate(() => { const box = document.querySelector('main table').parentElement; return box.scrollWidth - box.clientWidth; });
    if (cut > 0) throw new Error(`kalem tablosu telefonda ${cut} px kesik`);
  });
  await emp.screenshot({ path: `${out}/8-telefon-fatura.png`, fullPage: true });
  await step('phone-editor', async () => {
    await emp.goto(BASE + '/satis/yeni');
    await emp.getByRole('searchbox', { name: 'Müşteri' }).fill('ışık');
    await emp.getByRole('option', { name: /Işık/ }).dispatchEvent('mousedown');
    // Sonuca basmak ürünü hemen ekler.
    await emp.getByRole('searchbox', { name: 'Ürün ekle' }).fill('MED');
    await emp.getByRole('option', { name: /KÜLTÜR BESİYERİ/ }).tap();
    await emp.getByText('öneri 74,20 · liste fiyatı').waitFor();
    if (await emp.getByRole('listbox', { name: 'Bulunan ürünler' }).count()) throw new Error('sonuç listesi açık kaldı');
    // Çalışanın kart izni var: anlaşmalı fiyat sabitleyebilir.
    await emp.getByRole('button', { name: 'Anlaşmalı yap' }).waitFor();
  });
  await emp.screenshot({ path: `${out}/9-telefon-editor.png`, fullPage: true });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  // Konsoldaki beklenmedik hatalar da başarısızlıktır.
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
