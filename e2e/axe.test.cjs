// Erişilebilirlik: axe-core her sayfayı WCAG 2.2 AA kurallarına göre denetler (karşıtlık, alan
// etiketi, düğme adı, başlık sırası, yinelenen id vb.). Bir kural bozulursa sayfa, kural ve öğe
// yazılır. axe kuralların bir bölümünü bulur; okunurluk ve iş akışı insan incelemesi ister.
// Kurulum: (cd e2e && npm install). Veri: e2e/seed.sql.
const path = require('path');
const { chromium, exe, BASE, out, PAGES } = require('./lib.cjs');

const AXE = path.join(path.dirname(require.resolve('axe-core')), 'axe.min.js');
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'];

(async () => {
  const browser = await chromium.launch({ executablePath: exe });
  const problems = [];
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  let failed = 0;
  const byRule = new Map();
  const step = async (name, fn) => {
    try { await fn(); console.log('OK  ', name); }
    catch (e) { failed++; console.log('FAIL', name, e.message); }
  };

  // Sayfayı (ya da yalnız `scope` içini) denetler; bulunan her kural bir satır olur.
  const check = async (name, scope) => {
    await page.addScriptTag({ path: AXE });
    const violations = await page.evaluate(async ({ tags, scope }) => {
      const result = await window.axe.run(scope ? { include: [scope] } : document, { runOnly: { type: 'tag', values: tags } });
      return result.violations.map(v => ({
        id: v.id, impact: v.impact, help: v.help,
        nodes: v.nodes.map(n => ({ target: n.target.join(' '), summary: n.failureSummary.split('\n').slice(1, 2).join('').trim() })),
      }));
    }, { tags: TAGS, scope });
    if (!violations.length) return;
    const lines = violations.map(v => {
      const rule = byRule.get(v.id) || { impact: v.impact, help: v.help, pages: new Set() };
      rule.pages.add(name);
      byRule.set(v.id, rule);
      const nodes = v.nodes.slice(0, 3).map(n => `      ${n.target}${n.summary ? '  — ' + n.summary : ''}`);
      if (v.nodes.length > 3) nodes.push(`      … ${v.nodes.length - 3} öğe daha`);
      return `\n    [${v.impact}] ${v.id}: ${v.help}\n${nodes.join('\n')}`;
    });
    const file = name === '/' ? 'ana' : name.replace(/^\//, '').replace(/[^a-z0-9]+/gi, '-');
    await page.screenshot({ path: `${out}/axe-${file}.png`, fullPage: true });
    throw new Error(lines.join(''));
  };
  const settle = async () => {
    await page.getByRole('button', { name: 'Yardım', exact: true }).waitFor();
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(150);
  };

  // Giriş sayfası oturum açmadan denetlenir.
  await page.goto(BASE + '/');
  await page.locator('input[name=username]').waitFor();
  await step('giris', () => check('giris'));

  await page.fill('input[name=username]', 'ali');
  await page.fill('input[name=password]', 'deneme-parola-1');
  await page.click('button[type=submit]');
  await settle();

  const reports = await page.evaluate(async () => (await (await fetch('/api/v1/reports')).json()));
  const keys = (Array.isArray(reports) ? reports : reports.groups?.flatMap(g => g.reports) ?? [])
    .map(r => r.key).filter(Boolean);
  const pages = PAGES.concat(['/tahsilat/yeni', '/odemeler/yeni'], keys.map(k => `/raporlar/${k}`));

  for (const url of pages) {
    await step(url, async () => {
      await page.goto(BASE + url);
      await settle();
      await check(url);
    });
  }

  // Yardım paneli açıkken panelin kendisi.
  await step('yardim-paneli', async () => {
    await page.goto(BASE + '/satis');
    await settle();
    await page.getByRole('button', { name: 'Yardım', exact: true }).click();
    await page.locator('#yardim').waitFor();
    await check('yardim-paneli', '#yardim');
  });

  if (byRule.size) {
    console.log('\nKurallar (sayfa sayısı):');
    for (const [id, r] of [...byRule].sort((a, b) => b[1].pages.size - a[1].pages.size)) {
      console.log(`  ${String(r.pages.size).padStart(3)}  [${r.impact}] ${id}: ${r.help}`);
    }
  }
  await browser.close();
  console.log('failed:', failed, 'problems:', JSON.stringify(problems.slice(0, 5)));
  process.exit(failed || problems.length ? 1 : 0);
})();
