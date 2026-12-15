// Uçtan uca testlerin ortak ayarları. `e2e/run.sh` ortamı kurar ve değişkenleri verir.
//   PLAYWRIGHT          playwright modülünün yolu (yoksa `require('playwright')`)
//   PLAYWRIGHT_CHROMIUM isteğe bağlı Chromium yolu (playwright'ın kendi tarayıcısı yerine)
//   E2E_BASE            sunucunun adresi
//   E2E_SHOTS           ekran görüntülerinin dizini
const path = require('path');

const { chromium } = require(process.env.PLAYWRIGHT || 'playwright');
const exe = process.env.PLAYWRIGHT_CHROMIUM || undefined;
const BASE = process.env.E2E_BASE || 'http://127.0.0.1:18099';
const out = process.env.E2E_SHOTS || path.join(__dirname, '..', 'target', 'e2e-shots');

// Sol menünün grupları kullanıcıda kapalı başlar (yalnızca Satış açık). Senaryolar menüden
// sayfa açtığı için her bağlamda bütün gruplar açık başlar; menünün kendi davranışını
// `menu.test.cjs` dener (`E2E_MENU_DEFAULT=1`).
const ALL_GROUPS = 'satis,alis,stok,para,raporlar,ayarlar';
if (!process.env.E2E_MENU_DEFAULT) {
  const launch = chromium.launch.bind(chromium);
  chromium.launch = async (options) => {
    const browser = await launch(options);
    const newContext = browser.newContext.bind(browser);
    browser.newContext = async (contextOptions) => {
      const context = await newContext(contextOptions);
      // Kaydedilmemiş taslak varken sayfadan çıkılırsa tarayıcı sorar ("beforeunload"); senaryolar
      // `goto` ile çıkar, soru kabul edilir. Öteki pencereler önceki gibi: sayfanın kendi dinleyicisi
      // yoksa kapatılır.
      context.on('dialog', dialog => {
        if (dialog.type() === 'beforeunload') dialog.accept().catch(() => {});
        else if (!dialog.page() || dialog.page().listenerCount('dialog') === 0) dialog.dismiss().catch(() => {});
      });
      await context.addInitScript(groups => {
        if (localStorage.getItem('dirhem.menu.pinned') === null) localStorage.setItem('dirhem.menu.pinned', groups);
      }, ALL_GROUPS);
      return context;
    };
    browser.newPage = async (pageOptions) => (await browser.newContext(pageOptions)).newPage();
    return browser;
  };
}

// Bütün sayfalar (e2e/seed.sql'deki ürün ve cariyle). Mobil uyum ve yardım senaryoları gezer.
const PAGES = [
  '/', '/teklifler', '/teklifler/yeni', '/satis', '/satis/yeni', '/teslimat', '/bekleyen',
  '/eski-faturalar', '/alis', '/alis/yeni', '/gelen-faturalar', '/ithalat', '/ithalat/yeni', '/tahsilat', '/odemeler',
  '/cekler', '/vade', '/hatirlatmalar', '/giderler', '/demirbaslar', '/krediler', '/krediler/yeni',
  '/uretim', '/haftalik-ozet', '/personel', '/urunler', '/urunler/yeni',
  '/urunler/01900000-0000-7000-8000-0000000000a1', '/urunler/01900000-0000-7000-8000-0000000000a1/duzenle',
  '/cariler', '/cariler/yeni',
  '/cariler/01900000-0000-7000-8000-0000000000c1', '/cariler/01900000-0000-7000-8000-0000000000c1/duzenle',
  '/kasa-banka', '/kasa-banka/yeni', '/stok', '/stok/giris', '/sayim',
  '/uretim/yeni', '/stok-cikis/yeni',
  '/stok-cikis', '/kurlar', '/ayarlar', '/e-fatura', '/kurulum', '/kurulum?adim=4', '/kurulum?adim=5', '/gecmis', '/kullanicilar', '/kullanicilar/yeni', '/roller', '/kdv', '/matbu',
  '/musavir-paketi', '/donem-sonu', '/aktarim', '/eski-program', '/acilis', '/guncelleme', '/yedek', '/hata-kayitlari', '/verileri-sil', '/raporlar',
  '/giderler/yeni', '/giderler?sekme=tekrarlayan', '/giderler?sekme=kategoriler', '/personel/yeni', '/demirbaslar/yeni',
];

// Sayfanın yatay taşması (px) ve taşan en geniş öğe; taşma yoksa null.
const overflow = page => page.evaluate(() => {
  const extra = document.documentElement.scrollWidth - window.innerWidth;
  if (extra <= 1) return null;
  let widest = null;
  for (const el of document.querySelectorAll('body *')) {
    const r = el.getBoundingClientRect();
    if (r.right > window.innerWidth + 1 && (!widest || r.right > widest.right)) {
      // Kendi kaydırma kutusunun içindekiler sayılmaz.
      let p = el.parentElement, clipped = false;
      while (p && p !== document.body) {
        const s = getComputedStyle(p);
        if (/(auto|scroll|hidden|clip)/.test(s.overflowX)) { clipped = true; break; }
        p = p.parentElement;
      }
      if (!clipped) widest = { right: r.right, tag: el.tagName.toLowerCase(), cls: String(el.className).slice(0, 80), text: (el.innerText || '').slice(0, 40) };
    }
  }
  return { extra, widest };
});

// Sayfanın sağ üstündeki işlemler (`ui::PageActions`). Tek işlem düğme olarak durur; birden çok
// işlem "İşlemler" menüsündedir. Menü açıkken sayfanın kalanına basılamaz (basış menüyü kapatır):
// bu yüzden yardımcılar yalnız bakıyorsa menüyü kapatıp döner. `scope` sayfa ya da bir bölümdür.
const actionsMenu = scope => scope.getByRole('button', { name: 'İşlemler', exact: true });
const actionItem = (scope, name) =>
  scope.getByRole('button', { name, exact: true }).or(scope.getByRole('link', { name, exact: true }));
const menuIsOpen = async menu => (await menu.count()) > 0 && (await menu.getAttribute('aria-expanded')) === 'true';
// İşlemin düğmesi ya da bağlantısı; menüdeyse menüyü açar. Basmak için: (await action(p, ad)).click().
const action = async (scope, name) => {
  const menu = actionsMenu(scope);
  await menu.or(actionItem(scope, name)).first().waitFor();
  if ((await menu.count()) && !(await menuIsOpen(menu))) await menu.click();
  return actionItem(scope, name).first();
};
// Açık menüyü kapatır (Esc).
const closeActions = async scope => {
  const menu = actionsMenu(scope);
  if (await menuIsOpen(menu)) await menu.press('Escape');
};
// İşlem var mı? Beklemez: sayfa yüklendikten sonra sorulur. Menüyü açtıysa kapatır.
const hasAction = async (scope, name) => {
  const menu = actionsMenu(scope);
  const opened = (await menu.count()) > 0 && !(await menuIsOpen(menu));
  if (opened) await menu.click();
  const found = (await actionItem(scope, name).count()) > 0;
  if (opened) await closeActions(scope);
  return found;
};
// Menüdeki işlemlerin adları, sırasıyla (menü yoksa boş liste). Menüyü kapatıp döner.
const actionNames = async scope => {
  const menu = actionsMenu(scope);
  if (!(await menu.count())) return [];
  if (!(await menuIsOpen(menu))) await menu.click();
  const names = (await scope.locator('#islemler-menusu li').allTextContents()).map(t => t.trim());
  await closeActions(scope);
  return names;
};
// Bağlantı olan işlemin adresi. İşlemi bekler; menüyü kapatıp döner.
const actionHref = async (scope, name) => {
  const href = await (await action(scope, name)).getAttribute('href');
  await closeActions(scope);
  return href;
};
// "İşlemler" menüsü açıkken ekrana sığıyor mu? Menü yoksa ya da sığıyorsa null; taşıyorsa menünün
// kutusu. Menüyü kapatıp döner.
const actionsMenuOutside = async page => {
  const menu = actionsMenu(page);
  if (!(await menu.count())) return null;
  if (!(await menuIsOpen(menu))) await menu.click();
  const box = await page.locator('#islemler-menusu').boundingBox();
  await closeActions(page);
  return box && box.x >= 0 && box.x + box.width <= page.viewportSize().width + 1 ? null : box;
};

module.exports = { chromium, exe, BASE, out, PAGES, overflow, action, closeActions, hasAction, actionNames, actionHref, actionsMenuOutside };
