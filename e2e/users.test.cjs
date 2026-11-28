// Kullanıcılar ve roller: kullanıcılar kart olarak listelenir, kullanıcının formu kendi
// sayfasındadır (/kullanicilar/yeni, /kullanicilar/{id}); rollerde bir kartı kaydetmek öteki
// kartlardaki kaydedilmemiş işaretleri silmez. İzni olmayan, sayfanın yerine nedenini okur.
// Veri: e2e/seed.sql.
const { chromium, exe, BASE, out, overflow } = require('./lib.cjs');

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error' && !/status of 4/.test(m.text())) problems.push(m.text().slice(0, 200)); });
  let failed = 0;
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message.split('\n')[0]); await page.screenshot({ path: `${out}/fail-users-${name}.png`, fullPage: true }); }
  };
  const login = async (p, user, pass) => {
    await p.goto(BASE + '/');
    await p.fill('input[name=username]', user);
    await p.fill('input[name=password]', pass);
    await p.click('button[type=submit]');
    await p.getByRole('button', { name: 'Çıkış' }).waitFor();
  };

  await login(page, 'ali', 'deneme-parola-1');
  const cards = page.getByRole('list', { name: 'Kullanıcılar' }).getByRole('listitem');

  await step('list-as-cards', async () => {
    await page.goto(BASE + '/kullanicilar');
    const me = cards.filter({ hasText: 'Ali Yılmaz' });
    await me.getByText('ali', { exact: true }).waitFor();
    await me.getByText('Yönetici').waitFor();
    await me.getByText(/son görülme \d\d\.\d\d\.\d{4}/).waitFor();
    if (await page.getByRole('table').count()) throw new Error('liste tablo');
  });

  await step('new-user-on-its-own-page', async () => {
    await page.getByRole('button', { name: 'Yeni kullanıcı' }).click();
    await page.waitForURL('**/kullanicilar/yeni');
    if (await page.getByRole('dialog').count()) throw new Error('form pencerede açıldı');
    await page.getByRole('heading', { name: 'Yeni kullanıcı', level: 1 }).waitFor();
    // İpuçları gerçeği söyler: kullanıcı adının kuralı, parolanın nasıl değiştiği.
    await page.getByText('3–32 karakter: küçük harf (Türkçe harf olmadan), rakam, nokta, tire ya da alt çizgi', { exact: false }).waitFor();
    await page.getByText('Kullanıcı parolasını kendisi değiştiremez', { exact: false }).waitFor();
    if (await page.getByText('ilk girişten sonra').count()) throw new Error('olmayan parola değiştirme ekranı öneriliyor');
    // Kurala uymayan kullanıcı adı: hata alanın altında, sayfa yerinde.
    await page.getByLabel('Görünen ad').fill('Ayşe Kaya');
    await page.getByLabel('Kullanıcı adı').fill('Ayşe K');
    await page.getByLabel('Parola').fill('calisan-parola-1');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Kullanıcı adı 3–32 karakter olmalı', { exact: false }).waitFor();
    await page.screenshot({ path: `${out}/users-1-yeni.png`, fullPage: true });
    await page.getByLabel('Kullanıcı adı').fill('ayse');
    await page.getByLabel('Parola').fill('calisan-parola-1');
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL(/\/kullanicilar$/);
    await page.getByText('Kullanıcı eklendi: Ayşe Kaya (ayse)').waitFor();
    const card = cards.filter({ hasText: 'Ayşe Kaya' });
    await card.getByText('Çalışan').waitFor();
    await card.getByText('hiç giriş yapmadı').waitFor();
  });
  await page.screenshot({ path: `${out}/users-2-liste.png`, fullPage: true });

  await step('edit-user-on-its-own-page', async () => {
    await cards.filter({ hasText: 'Ayşe Kaya' }).getByRole('link', { name: 'Ayşe Kaya' }).click();
    await page.waitForURL(/\/kullanicilar\/[0-9a-f-]{36}$/);
    await page.getByRole('heading', { name: 'Kullanıcıyı düzenle: Ayşe Kaya', level: 1 }).waitFor();
    if (await page.getByLabel('Kullanıcı adı').inputValue() !== 'ayse') throw new Error('form dolu gelmedi');
    // Adres yenilenince de aynı kullanıcı açılır.
    await page.reload();
    await page.getByRole('heading', { name: 'Kullanıcıyı düzenle: Ayşe Kaya', level: 1 }).waitFor();
    await page.getByText('Boş bırakırsanız parola değişmez', { exact: false }).waitFor();
    await page.getByLabel('Aktif').uncheck();
    await page.getByRole('button', { name: 'Kaydet' }).click();
    await page.waitForURL(/\/kullanicilar$/);
    await cards.filter({ hasText: 'Ayşe Kaya' }).getByText('pasif', { exact: true }).waitFor();
    // "Vazgeç" kaydetmeden listeye döner.
    await cards.filter({ hasText: 'Ayşe Kaya' }).getByRole('link', { name: 'Ayşe Kaya' }).click();
    await page.getByLabel('Aktif').check();
    await page.getByRole('button', { name: 'Vazgeç' }).click();
    await page.waitForURL(/\/kullanicilar$/);
    await cards.filter({ hasText: 'Ayşe Kaya' }).getByText('pasif', { exact: true }).waitFor();
    // Olmayan kullanıcı: boş sayfa değil, açık mesaj.
    await page.goto(BASE + '/kullanicilar/01900000-0000-7000-8000-00000000ffff');
    await page.getByText('Kullanıcı bulunamadı.').waitFor();
    await page.getByRole('link', { name: '← Kullanıcılar' }).click();
    await page.waitForURL(/\/kullanicilar$/);
  });

  // Roller: bir kartı kaydetmek (ya da yeni rol eklemek) öteki kartlardaki kaydedilmemiş
  // işaretleri silmez.
  const roleCard = index => page.locator('form').filter({ has: page.getByRole('textbox', { name: 'Rol adı' }) }).nth(index);
  await step('unsaved-role-ticks-survive', async () => {
    await page.goto(BASE + '/roller');
    await page.getByText('aktif kullanıcı').first().waitFor();
    if (await page.getByText('etkin kullanıcı').count()) throw new Error('"etkin" yazıyor');
    // Kartlar: önce hazır roller (Çalışan, Yönetici sırası sunucudan), sonra yeni roller.
    const names = await page.getByRole('textbox', { name: 'Rol adı' }).evaluateAll(list => list.map(i => i.value));
    const employee = roleCard(names.indexOf('Çalışan'));
    const admin = roleCard(names.indexOf('Yönetici'));
    const cost = employee.getByRole('checkbox', { name: /Maliyet ve kârı görme/ });
    if (await cost.isChecked()) throw new Error('çalışan zaten maliyet görüyor');
    await cost.check();
    await employee.getByText('Kaydedilmemiş değişiklik var.').waitFor();
    // Yeni rol eklemek öteki kartları yeniden kurmaz.
    await page.getByRole('button', { name: 'Yeni rol' }).click();
    const draft = roleCard(names.length);
    await draft.getByRole('textbox', { name: 'Rol adı' }).fill('Depo');
    await draft.getByRole('checkbox', { name: /Kart ekleme ve değiştirme/ }).check();
    if (!(await cost.isChecked())) throw new Error('yeni rol eklenince işaret silindi');
    // Yeni rolü ve Yönetici kartını kaydetmek Çalışan kartındaki işareti silmez.
    await draft.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Rol eklendi: Depo').waitFor();
    await draft.getByText('0 aktif kullanıcı').waitFor();
    if (await draft.getByRole('button', { name: 'Vazgeç' }).count()) throw new Error('kaydedilen rol hâlâ taslak');
    await admin.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Rol kaydedildi: Yönetici').waitFor();
    if (!(await cost.isChecked())) throw new Error('başka kart kaydedilince işaret silindi');
    await employee.getByText('Kaydedilmemiş değişiklik var.').waitFor();
    await page.screenshot({ path: `${out}/users-3-roller.png`, fullPage: true });
    // Sunucuda henüz yok; kendi "Kaydet"iyle yazılır.
    const before = await page.evaluate(async () => (await (await fetch('/api/v1/roles')).json()).find(r => r.name === 'Çalışan').permissions);
    if (before.includes('cost.view')) throw new Error('kaydedilmeden yazıldı');
    await employee.getByRole('button', { name: 'Kaydet' }).click();
    await page.getByText('Rol kaydedildi: Çalışan').waitFor();
    await employee.getByText('Kaydedilmemiş değişiklik var.').waitFor({ state: 'detached' });
    const after = await page.evaluate(async () => (await (await fetch('/api/v1/roles')).json()).find(r => r.name === 'Çalışan').permissions);
    if (!after.includes('cost.view')) throw new Error('kaydedilmedi: ' + after);
    await page.reload();
    await page.getByRole('textbox', { name: 'Rol adı' }).first().waitFor();
    const reloaded = await page.getByRole('textbox', { name: 'Rol adı' }).evaluateAll(list => list.map(i => i.value));
    if (!reloaded.includes('Depo')) throw new Error('yeni rol kalıcı değil: ' + reloaded);
  });

  // İzni olmayan: kullanıcı sayfaları yerine nedenini okur (yeni adresler de korumalı).
  await step('guarded', async () => {
    await page.evaluate(async () => {
      const users = await (await fetch('/api/v1/users')).json();
      const u = users.find(x => x.username === 'ayse');
      const r = await fetch('/api/v1/users/' + u.id, { method: 'PUT', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ username: u.username, display_name: u.display_name, role_id: u.role_id, is_active: true, new_password: null }) });
      if (!r.ok) throw new Error('aktife alınamadı: ' + r.status);
    });
    const employee = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
    await employee.goto(BASE + '/');
    await employee.fill('input[name=username]', 'ayse');
    await employee.fill('input[name=password]', 'calisan-parola-1');
    await employee.click('button[type=submit]');
    await employee.getByRole('button', { name: 'Menü', exact: true }).waitFor();
    for (const url of ['/kullanicilar', '/kullanicilar/yeni', '/roller']) {
      await employee.goto(BASE + url);
      await employee.getByText('Bu sayfa için rolünüzde "Kullanıcı ve rol yönetimi" izni gerekir.', { exact: false }).waitFor();
    }
    await employee.close();
  });

  // Telefon genişliğinde liste ve form sayfaya sığar.
  const phone = await (await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true })).newPage();
  await step('phone', async () => {
    await phone.goto(BASE + '/');
    await phone.fill('input[name=username]', 'ali');
    await phone.fill('input[name=password]', 'deneme-parola-1');
    await phone.click('button[type=submit]');
    await phone.getByRole('button', { name: 'Menü', exact: true }).waitFor();
    for (const url of ['/kullanicilar', '/kullanicilar/yeni', '/roller']) {
      await phone.goto(BASE + url);
      await phone.waitForLoadState('networkidle');
      const found = await overflow(phone);
      if (found) throw new Error(`${url} ${found.extra} px taşıyor: ${JSON.stringify(found.widest)}`);
    }
    await phone.goto(BASE + '/kullanicilar');
    await phone.getByRole('list', { name: 'Kullanıcılar' }).getByRole('link', { name: 'Ayşe Kaya' }).waitFor();
    await phone.screenshot({ path: `${out}/users-4-telefon.png`, fullPage: true });
    await phone.goto(BASE + '/kullanicilar/yeni');
    await phone.getByLabel('Kullanıcı adı').waitFor();
    await phone.screenshot({ path: `${out}/users-5-telefon-form.png`, fullPage: true });
  });

  console.log('failed:', failed, 'problems:', problems);
  await browser.close();
  process.exitCode = failed + problems.length > 0 ? 1 : 0;
})();
