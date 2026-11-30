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
  '/eski-faturalar', '/alis', '/alis/yeni', '/ithalat', '/ithalat/yeni', '/tahsilat', '/odemeler',
  '/cekler', '/vade', '/hatirlatmalar', '/giderler', '/demirbaslar', '/krediler', '/krediler/yeni',
  '/uretim', '/haftalik-ozet', '/personel', '/urunler', '/urunler/yeni',
  '/urunler/01900000-0000-7000-8000-0000000000a1', '/urunler/01900000-0000-7000-8000-0000000000a1/duzenle',
  '/cariler', '/cariler/yeni',
  '/cariler/01900000-0000-7000-8000-0000000000c1', '/cariler/01900000-0000-7000-8000-0000000000c1/duzenle',
  '/kasa-banka', '/kasa-banka/yeni', '/stok', '/stok/giris', '/sayim',
  '/uretim/yeni', '/stok-cikis/yeni',
  '/stok-cikis', '/kurlar', '/ayarlar', '/kurulum', '/kurulum?adim=4', '/kurulum?adim=5', '/gecmis', '/kullanicilar', '/kullanicilar/yeni', '/roller', '/kdv', '/matbu',
  '/musavir-paketi', '/donem-sonu', '/aktarim', '/eski-program', '/acilis', '/guncelleme', '/yedek', '/verileri-sil', '/raporlar',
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

module.exports = { chromium, exe, BASE, out, PAGES, overflow };
