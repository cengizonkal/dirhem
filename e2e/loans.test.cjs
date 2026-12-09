// Krediler (Faz 5 3.4): kredi kartı, eşit taksitli plan, kullandırım, taksit ödemesi, iptal;
// dövizli kredide kur farkı; onaylı silme. Pencere yok: plan, kullandırım ve erken kapama
// başlıktaki düğmelerin, taksit ödemesi taksitin, iptal ekstre satırının altında açılır.
// Sonda kurlar sayfası: düzeltilebilir kur düğmedir, giriş bölümü başlığın altında açılır.
// Kurlar e2e/run.sh'tan: her gün EUR 50, USD 42. Dövizli kredinin taksit günü için 52 elle girilir.
const { chromium, exe, BASE, out } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-loans-${name}.png`, fullPage: true }); }
  };
  const region = name => page.getByRole('region', { name });
  const noDialog = async () => { if (await page.getByRole('dialog').count()) throw new Error('pencere açıldı'); };

  await page.goto(BASE + '/');
  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await page.getByRole('button', { name: 'Çıkış' }).waitFor();

  // Banka hesapları ve dövizli kredi (API ile): 10.000 EUR 60 gün önce 50'den kullandırıldı,
  // 1. taksit (4.000 EUR + 100 EUR faiz) 30 gün önce 52'den ödendi → 8.000 TL kur zararı.
  const euroLoan = await page.evaluate(async () => {
    const call = async (method, url, body) => {
      const r = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const t = await r.text();
      if (!r.ok) throw new Error(`${method} ${url} ${r.status} ${t}`);
      return t ? JSON.parse(t) : null;
    };
    const iso = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    const daysFrom = n => { const d = new Date(); d.setDate(d.getDate() + n); return iso(d); };
    await call('PUT', '/api/v1/money-accounts/' + crypto.randomUUID(), { kind: 'bank', name: 'Ziraat TL', currency: 'TRY', iban: null, is_active: true });
    const eurAccount = crypto.randomUUID();
    await call('PUT', '/api/v1/money-accounts/' + eurAccount, { kind: 'bank', name: 'Ziraat EUR', currency: 'EUR', iban: null, is_active: true });
    await call('PUT', `/api/v1/rates/${daysFrom(-30)}/EUR/buying`, { rate: '52' });
    const id = crypto.randomUUID();
    await call('PUT', '/api/v1/loans/' + id, {
      name: 'Euro kredisi', reference: 'EUR-2025-01', lender_name: 'Ziraat Bankası', party_id: null,
      money_account_id: eurAccount, currency: 'EUR', principal: '10000', disbursement_fee: '0',
      interest_rate: '6', disbursed_on: daysFrom(-60), notes: null,
    });
    const first = crypto.randomUUID();
    await call('PUT', `/api/v1/loans/${id}/installments`, { installments: [
      { id: first, due_date: daysFrom(-30), principal: '4000', interest: '100', charges: '0' },
      { id: crypto.randomUUID(), due_date: daysFrom(15), principal: '6000', interest: '60', charges: '0' },
    ] });
    await call('POST', `/api/v1/loans/${id}/disburse`, {});
    await call('PUT', '/api/v1/loan-payments/' + crypto.randomUUID(), {
      loan_id: id, kind: 'installment', installment_id: first, paid_on: daysFrom(-30), money_account_id: eurAccount,
    });
    // Kullandırılmamış, silinebilir bir kredi.
    await call('PUT', '/api/v1/loans/' + crypto.randomUUID(), {
      name: 'Vazgeçilen kredi', reference: null, lender_name: 'Ziraat Bankası', party_id: null,
      money_account_id: eurAccount, currency: 'EUR', principal: '5000', disbursement_fee: '0',
      interest_rate: null, disbursed_on: daysFrom(0), notes: null,
    });
    return id;
  });

  await step('new-loan', async () => {
    await page.goto(BASE + '/krediler');
    await page.getByRole('heading', { name: 'Krediler' }).waitFor();
    // Liste kart: kartın adı kredinin sayfasını açar.
    await page.getByRole('list', { name: 'Krediler' }).getByRole('link', { name: 'Euro kredisi' }).waitFor();
    await page.getByRole('button', { name: 'Yeni kredi' }).click();
    await page.waitForURL('**/krediler/yeni');
    await page.getByLabel('Kredinin adı').fill('İşletme kredisi');
    await page.getByLabel('Banka', { exact: true }).fill('Ziraat Bankası');
    await page.getByLabel('Kredi no').fill('ZB-445566');
    await page.getByLabel('Kredi tutarı').fill('60.000,00');
    await page.getByLabel('Kullandırımın yattığı hesap').selectOption({ label: 'Ziraat TL' });
    await page.getByLabel('Kullandırım masrafı').fill('600,00');
    await page.getByLabel('Yıllık faiz %').fill('24');
    await page.screenshot({ path: `${out}/loans-1-yeni.png`, fullPage: true });
    await page.getByRole('button', { name: 'Kaydet', exact: true }).click();
    await page.waitForURL(/\/krediler\/[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: /İşletme kredisi/ }).waitFor();
    // Boş plan sıradaki adımı söyler.
    await page.getByText('Henüz ödeme planı yok.').waitFor();
    await page.getByText(/"Ödeme planı" ile bankanın planını girin/).waitFor();
  });

  await step('plan', async () => {
    await page.getByRole('button', { name: 'Ödeme planı' }).click();
    const plan = region('Ödeme planını düzenle');
    await plan.getByLabel('Taksit sayısı').fill('6');
    await noDialog();
    await plan.getByRole('button', { name: 'Planı üret' }).click();
    // 60.000 TL, %24, 6 ay: eşit taksit 10.711,55; ilk taksit faizi 1.200,00, anaparası 9.511,55.
    const principal = plan.getByLabel('1. taksit anaparası');
    if ((await principal.inputValue()) !== '9.511,55') throw new Error('1. taksit anaparası: ' + await principal.inputValue());
    // Bankanın planında ilk taksitte 25,00 TL masraf var.
    await plan.getByLabel('1. taksit masrafı').fill('25,00');
    await page.screenshot({ path: `${out}/loans-2-plan.png`, fullPage: true });
    await plan.getByRole('button', { name: 'Planı kaydet' }).click();
    await plan.waitFor({ state: 'detached' });
    await page.getByRole('list', { name: 'Ödeme planı' }).getByText('10.736,55 TRY').waitFor();
  });

  await step('disburse-and-pay', async () => {
    await page.getByRole('button', { name: 'Kullandır', exact: true }).click();
    const disburse = region('Kullandırım');
    await disburse.getByText('59.400,00 TRY').waitFor();
    await noDialog();
    await disburse.getByRole('button', { name: 'Kullandırımı kaydet' }).click();
    await disburse.waitFor({ state: 'detached' });
    await page.getByText('devam ediyor').first().waitFor();
    // Ödeme bölümü taksitin kendi satırının altında açılır.
    const first = page.getByRole('list', { name: 'Ödeme planı' }).getByRole('listitem').first();
    await first.getByRole('button', { name: 'Öde', exact: true }).click();
    const pay = first.getByRole('region', { name: '1. taksitin ödemesi' });
    await pay.getByRole('heading', { name: '1. taksitin ödemesi' }).waitFor();
    await pay.getByText('Ödenecek: 10.736,55 TRY').waitFor();
    await noDialog();
    await pay.getByRole('button', { name: 'Ödemeyi kaydet' }).click();
    await pay.waitFor({ state: 'detached' });
    // Kalan anapara: 60.000 − 9.511,55 = 50.488,45.
    await page.getByText('50.488,45 TRY').first().waitFor();
    await page.getByText('ödendi').first().waitFor();
  });
  await page.screenshot({ path: `${out}/loans-3-kredi.png`, fullPage: true });

  await step('cancel-payment', async () => {
    // Neden, ekstrede iptal edilen satırın altında sorulur.
    const statement = page.getByRole('list', { name: 'Kredi ekstresi' });
    const row = statement.getByRole('listitem').filter({ has: page.getByRole('button', { name: 'İptal et', exact: true }) });
    await row.getByRole('button', { name: 'İptal et', exact: true }).click();
    const cancel = row.getByRole('region', { name: 'Kredi ödemesi iptal edilsin mi?' });
    await cancel.getByText(/İptal geri alınamaz/).waitFor();
    await noDialog();
    await cancel.getByLabel('Neden').fill('Banka tarihi farklı yazdı');
    await page.screenshot({ path: `${out}/loans-4a-iptal-bolumu.png`, fullPage: true });
    await cancel.getByRole('button', { name: 'Ödemeyi iptal et' }).click();
    await cancel.waitFor({ state: 'detached' });
    await page.getByText('İptal nedeni: Banka tarihi farklı yazdı').waitFor();
    // Ekstrede iptal görünür; kalan anapara yeniden 60.000.
    const tile = page.locator('div.rounded-xl', { hasText: 'Kalan anapara' }).first();
    await tile.getByText('60.000,00 TRY').waitFor();
    await page.getByRole('button', { name: 'Geçmiş' }).click();
    await page.getByText(/Kredi ödemesi iptal edildi/).waitFor();
  });
  await page.screenshot({ path: `${out}/loans-4-iptal.png`, fullPage: true });

  await step('euro-loan', async () => {
    await page.goto(`${BASE}/krediler/${euroLoan}`);
    await page.getByRole('heading', { name: /Euro kredisi/ }).waitFor();
    // 4.000 EUR × (52 − 50) = 8.000 TL kur zararı: sade dille, hesap kodu olmadan.
    const tile = page.locator('div.rounded-xl', { hasText: 'Kur farkı' }).first();
    await tile.getByText('8.000,00 TRY').waitFor();
    await tile.getByText('kur farkı zararı').waitFor();
    await page.getByText('kullandırım günü kuruyla 300.000,00 TRY').waitFor();
    for (const jargon of ['zarar (780)', 'kâr (646)', 'defter değeri 300']) {
      if (await page.getByText(jargon).count()) throw new Error(`sade metinde "${jargon}" var`);
    }
    // Kodlar müşavir satırında durur.
    await page.getByText('Muhasebe ayrıntısı (müşavir için)').first().click();
    await page.getByText(/646 Kambiyo Kârları/).first().waitFor();
  });
  await page.screenshot({ path: `${out}/loans-5-euro.png`, fullPage: true });

  await step('delete-needs-confirmation', async () => {
    await page.goto(BASE + '/krediler');
    await page.getByRole('link', { name: 'Vazgeçilen kredi' }).click();
    await page.getByRole('heading', { name: /Vazgeçilen kredi/ }).waitFor();
    // "Sil" onay penceresiyle sorar; vazgeçince kredi durur.
    await page.getByRole('button', { name: 'Sil', exact: true }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Onay' });
    await confirm.getByText(/silinen kredi geri getirilemez/).waitFor();
    await confirm.getByRole('button', { name: 'Vazgeç' }).click();
    await page.getByRole('button', { name: 'Sil', exact: true }).waitFor();
    await page.getByRole('heading', { name: /Vazgeçilen kredi/ }).waitFor();
    await page.getByRole('button', { name: 'Sil', exact: true }).click();
    await page.getByRole('alertdialog', { name: 'Onay' }).getByRole('button', { name: 'Krediyi sil' }).click();
    await page.getByText('Kredi silindi.').waitFor();
    await page.waitForURL(/\/krediler$/);
    await page.getByRole('link', { name: 'Euro kredisi' }).first().waitFor();
    if (await page.getByRole('link', { name: 'Vazgeçilen kredi' }).count()) throw new Error('silinen kredi listede');
  });

  await step('list', async () => {
    await page.goto(BASE + '/krediler');
    await page.getByRole('link', { name: 'İşletme kredisi' }).first().waitFor();
    await page.getByText('Kalan kredi borcu (EUR)').waitFor();
    await page.getByText('6.000,00 EUR').first().waitFor();
    await page.getByText(/Ziraat Bankası · 2\. taksit/).waitFor();
  });
  await page.screenshot({ path: `${out}/loans-6-liste.png`, fullPage: true });

  await step('phone-width', async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${BASE}/krediler/${euroLoan}`);
    await page.getByRole('heading', { name: /Euro kredisi/ }).waitFor();
    const overflow = () => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    if (await overflow() > 1) throw new Error('yatay taşma: ' + await overflow());
    // Taksitin altında açılan ödeme bölümü telefonda da ekrana sığar: düğmesi görünür yerdedir.
    const plan = page.getByRole('list', { name: 'Ödeme planı' });
    await plan.getByRole('button', { name: 'Öde', exact: true }).first().click();
    const pay = plan.getByRole('region', { name: /taksitin ödemesi/ });
    const box = await pay.getByRole('button', { name: 'Ödemeyi kaydet' }).boundingBox();
    if (!box || box.x < 0 || box.x + box.width > 390) throw new Error('ödeme düğmesi ekranın dışında: ' + JSON.stringify(box));
    if (await overflow() > 1) throw new Error('ödeme bölümü açıkken yatay taşma: ' + await overflow());
  });
  await page.screenshot({ path: `${out}/loans-7-telefon.png`, fullPage: true });

  // Ödeme planı düzenleyicisi telefonda yana kaymaz: her taksit kendi bloğunda, kutuların
  // üstünde adları; ödenmiş taksitte "ödendi", ötekilerde "Sil" görünür.
  await step('phone-plan-editor', async () => {
    await page.goto(`${BASE}/krediler/${euroLoan}`);
    await page.getByRole('heading', { name: /Euro kredisi/ }).waitFor();
    await page.getByRole('button', { name: 'Ödeme planı' }).click();
    const plan = region('Ödeme planını düzenle');
    await plan.getByLabel('2. taksit anaparası').waitFor();
    const wide = await plan.evaluate(el => [...el.querySelectorAll('*')]
      .filter(e => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== 'visible').length);
    if (wide) throw new Error('planda yana kayan kutu var: ' + wide);
    if (await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth) > 1) throw new Error('plan açıkken yatay taşma');
    await plan.getByRole('button', { name: '2. taksiti sil' }).waitFor();
    await plan.getByText('ödendi', { exact: true }).locator('visible=true').waitFor();
    await page.screenshot({ path: `${out}/loans-7b-telefon-plan.png`, fullPage: true });
    await plan.getByRole('button', { name: 'Vazgeç' }).click();
  });

  // Kurlar: düzeltilebilir kur basılabildiği belli olan bir düğmedir; düzeltme bölümü başlığın
  // altında açılır, kurun kaynağı yazıyla görünür.
  await step('rates', async () => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(BASE + '/kurlar');
    await page.getByRole('heading', { name: 'Kurlar' }).waitFor();
    const d = new Date(); d.setDate(d.getDate() - 5);
    const day = `${String(d.getDate()).padStart(2, '0')}.${String(d.getMonth() + 1).padStart(2, '0')}.${d.getFullYear()}`;
    const row = page.locator('tbody tr', { hasText: day });
    await row.getByRole('button', { name: `${day} USD satış kurunu düzelt: 42,0000` }).click();
    const panel = region('Kuru düzelt');
    await panel.getByText(/Bu kur KKTC Merkez Bankası'ndan alındı/).waitFor();
    await noDialog();
    await panel.getByLabel(/1 birim döviz kaç TL/).fill('43,5');
    await page.screenshot({ path: `${out}/loans-8-kur-duzelt.png`, fullPage: false });
    await panel.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText(/Kur kaydedildi/).waitFor();
    await panel.waitFor({ state: 'detached' });
    await row.getByRole('button', { name: `${day} USD satış kurunu düzelt: 43,5000` }).waitFor();
    await row.getByText('elle', { exact: true }).waitFor();
    // Elle girilen kuru yeniden açınca kimin girdiği yazar.
    await row.getByRole('button', { name: `${day} USD satış kurunu düzelt: 43,5000` }).click();
    await region('Kuru düzelt').getByText('Bu kuru Ali Yılmaz elle girdi').waitFor();
    await region('Kuru düzelt').getByRole('button', { name: 'Vazgeç' }).click();
    // "Kur gir" de başlığın altında açılır.
    await page.getByRole('button', { name: 'Kur gir' }).click();
    await region('Kur gir').getByLabel('Bülten tarihi').waitFor();
    await region('Kur gir').getByRole('button', { name: 'Kapat' }).click();
    await region('Kur gir').waitFor({ state: 'detached' });
  });
  await page.screenshot({ path: `${out}/loans-9-kurlar.png`, fullPage: false });

  if (problems.length) { failed++; console.log('Konsol hataları:\n' + problems.join('\n')); }
  await browser.close();
  console.log(failed ? `${failed} adım başarısız` : 'hepsi geçti');
  process.exit(failed ? 1 : 0);
})();
