// Sahte Maliye: e-Fatura servisinin (API v2.6.1) bellekteki küçük taklidi. Sunucu ona
// `DIRHEM_E_INVOICE_URL` ile bağlanır (e2e/run.sh); gerçek Maliye'ye hiçbir test bağlanmaz.
// Ayrıntılı denetimler Rust testlerindedir (crates/server/tests/common/ministry.rs).
const http = require('http');

const VKN = '123456789';
const PASSWORD = 'çok+gizli&parola';

const start = port => {
  const world = () => ({
    invoices: new Map(), cancelled: new Set(), stamps: 30,
    branches: [{ subeKod: 'MERKEZ', ulkeKodu: 'XCT', sehir: 'Lefkoşa', adresSatir1: 'Örnek Sokak 1',
      adresSatir2: null, telefon: '0392 000 00 00', email: null, pasifEdilmeTarihi: null }],
  });
  // Gerçek ortam ve test ortamı ayrı kayıt tutar; hangisi olduğu jetondan anlaşılır.
  const worlds = { production: world(), test: world() };
  const state = { worlds, incoming: [], ubl: new Map(), loseReply: 0, refuse: null };

  const server = http.createServer((request, response) => {
    const parts = [];
    request.on('data', part => parts.push(part));
    request.on('end', () => {
      const body = Buffer.concat(parts).toString('utf8');
      const url = new URL(request.url, 'http://maliye');
      const send = (status, value, type = 'application/json') => {
        response.writeHead(status, { 'content-type': type });
        response.end(type === 'application/json' ? JSON.stringify(value) : value);
      };
      const refuse = (status, kod, mesaj) => send(status, { kod, mesaj, hatalar: [] });
      if (url.pathname === '/amblem.svg') {
        return send(200, '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><circle cx="5" cy="5" r="5"/></svg>', 'image/svg+xml');
      }
      const realm = url.pathname.match(/^\/realms\/(\w+)\/protocol\/openid-connect\/token$/);
      if (realm) {
        const form = new URLSearchParams(body);
        return form.get('password') === PASSWORD
          ? send(200, { access_token: realm[1], expires_in: 300 })
          : send(401, { error: 'invalid_grant' });
      }
      const path = url.pathname.replace(/^\/api\//, '').split('/');
      if (path[0] === 'open') {
        const found = state.incoming.find(row => row.dogrulamaKodu === path[2]);
        if (!found) return refuse(404, 'FATURA_BULUNAMADI', 'Fatura bulunamadı.');
        return path[3] === 'ubl' ? send(200, `<Invoice><UUID>${path[2]}</UUID></Invoice>`, 'application/xml') : send(200, found);
      }
      const own = worlds[(request.headers.authorization || '').replace('Bearer ', '')];
      if (!own) return send(401, {});
      const route = `${request.method} ${path[0]}${path.length > 1 ? '/' + path.slice(2).join('/') : ''}`;
      const code = path[3];
      const detail = () => {
        const invoice = structuredClone(own.invoices.get(code));
        for (const item of invoice.malHizmetler) item.birimFiyat = item.fiyat;
        return { ...invoice, pulUcreti: 2.5, iptalEdildigiTarih: own.cancelled.has(code) ? '2026-12-15T10:00:00Z' : null };
      };
      switch (path.length > 3 ? route.replace(code, ':kod') : route) {
        case 'GET mukellefler': return send(200, [{ vkn: VKN, unvan: 'ÖRNEK MEDİKAL LTD.' }]);
        case 'GET vergiler': return send(200, [{ ad: 'KDV', vergiKodu: '0002' }]);
        case 'GET birim-turleri': return send(200, [{ kod: 'C62', aciklama: 'Adet' }]);
        case 'GET para-birimleri': return send(200, [{ kod: 'TRY' }, { kod: 'EUR' }, { kod: 'USD' }]);
        case 'GET mukellefler/':
          return send(200, { vkn: VKN, unvan: 'ÖRNEK MEDİKAL LTD.', belgeNo: '12345', belgeTipi: 'VERGI_SICILNO', pulBakiyesi: own.stamps });
        case 'GET mukellefler/subeler': return send(200, own.branches);
        case 'POST mukellefler/subeler':
          own.branches.push({ ...JSON.parse(body), pasifEdilmeTarihi: null });
          return send(201, {});
        case 'GET mukellefler/pullar/:kod': return send(200, { muaf: false, birimUcret: 2.5 });
        case 'GET mukellefler/gelen-faturalar':
          return send(200, { data: [...state.incoming].reverse(), toplamSayfa: 1 });
        case 'GET mukellefler/faturalar': {
          const rows = [...own.invoices.values()].filter(row => row.faturaNo.includes(url.searchParams.get('faturaNo') || ''));
          rows.sort((a, b) => (a.faturaNo < b.faturaNo ? 1 : -1));
          return send(200, { data: rows, toplamSayfa: 1 });
        }
        case 'POST mukellefler/faturalar': {
          const invoice = JSON.parse(body).faturalar[0];
          const fail = (kod, mesaj) => send(422, { sonuclar: [{ basarili: false, faturaNo: invoice.faturaNo, hatalar: [{ alan: null, kod, mesaj }] }] });
          if (state.refuse) {
            const [kod, mesaj] = state.refuse;
            state.refuse = null;
            return fail(kod, mesaj);
          }
          if (own.invoices.has(invoice.dogrulamaKodu)) return fail('DOGRULAMA_KODU_ZATEN_KULLANILMIS', 'Kod kullanılmış.');
          if ([...own.invoices.values()].some(row => row.faturaNo === invoice.faturaNo)) return fail('FATURA_NO_ZATEN_KULLANILMIS', 'Numara kullanılmış.');
          own.invoices.set(invoice.dogrulamaKodu, invoice);
          own.stamps -= 2.5;
          // Maliye faturayı kaydeder, cevabı yolda kaybolur.
          if (state.loseReply > 0) {
            state.loseReply -= 1;
            return request.socket.destroy();
          }
          return send(201, { sonuclar: [{ basarili: true, faturaNo: invoice.faturaNo, hatalar: [] }] });
        }
        case 'GET mukellefler/faturalar/:kod':
          return own.invoices.has(code) ? send(200, detail()) : refuse(404, 'FATURA_BULUNAMADI', 'Fatura bulunamadı.');
        case 'GET mukellefler/faturalar/:kod/ubl':
          return send(200, `<Invoice><UUID>${code}</UUID></Invoice>`, 'application/xml');
        case 'DELETE mukellefler/faturalar/:kod':
          if (!own.invoices.has(code)) return refuse(404, 'FATURA_BULUNAMADI', 'Fatura bulunamadı.');
          own.cancelled.add(code);
          return send(200, {});
        default:
          console.log('sahte Maliye bilmiyor:', route);
          return send(404, {});
      }
    });
  });
  return new Promise(resolve => server.listen(port, '127.0.0.1', () => resolve({ ...state, state, stop: () => server.close() })));
};

module.exports = { start, VKN, PASSWORD };
