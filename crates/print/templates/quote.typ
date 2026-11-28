// Teklif ve proforma: A4, düz kâğıt, logolu başlık. Veri Rust'tan JSON olarak gelir; sayılar
// ve tarihler orada biçimlenmiştir, burada yalnızca yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let ink = rgb("#1b2a5e")
#let muted = rgb("#5b6478")
#let rule = rgb("#d5d9e2")

#set page(
  paper: "a4",
  margin: (x: 15mm, top: 15mm, bottom: 18mm),
  background: if data.draft {
    rotate(-30deg, text(size: 96pt, weight: "bold", fill: ink.transparentize(88%))[TASLAK])
  },
  footer: context [
    #set text(size: 8pt, fill: muted)
    #data.title #data.number · #data.company.name · #data.printed_at
    #h(1fr)
    Sayfa #counter(page).display() / #counter(page).final().first()
  ],
)
#set text(font: "Liberation Sans", size: 9pt, lang: "tr", fill: ink)
#set par(leading: 0.45em, spacing: 0.6em)

// Boş olmayan satırları alt alta yazar.
#let stacked(items) = items.filter(x => x != "").join(linebreak())
#let label(body) = text(fill: muted, body)

// Başlık: logo ve firma solda, belgenin adı ve bilgileri sağda.
// Başlıktaki logo (`logo.rs`): firmanın logosu ya da Dirhem'in. Geniş logo en çok 40 mm geniş,
// öteki 18 mm yüksektir.
#let logo = if "logo" in sys.inputs {
  if sys.inputs.logo_wide {
    image(sys.inputs.logo, format: sys.inputs.logo_format, width: 40mm)
  } else {
    image(sys.inputs.logo, format: sys.inputs.logo_format, height: 18mm)
  }
}

#grid(
  columns: (auto, 1fr, auto),
  column-gutter: 4mm,
  align: (left + top, left + top, right + top),
  logo,
  [
    #text(size: 13pt, weight: "bold")[#data.company.name] \
    #stacked((data.company.address, data.company.tax, data.company.phone))
  ],
  [
    #text(size: 16pt, weight: "bold")[#data.title]
    #v(1mm)
    #grid(
      columns: 2,
      column-gutter: 3mm,
      row-gutter: 1.4mm,
      align: (right, left),
      label[Numara], strong(data.number),
      label[Tarih], data.date,
      ..(if data.valid_until != "" { (label[Geçerlilik], data.valid_until) } else { () }),
      label[Para birimi], data.currency,
    )
  ],
)

#v(6mm)
#block(width: 100%, inset: 3mm, stroke: 0.5pt + muted, radius: 2pt)[
  #label[Sayın] \
  #text(weight: "bold")[#data.customer.name]
  #if data.customer.address != "" [\ #data.customer.address]
  #if data.customer.tax != "" [\ #data.customer.tax]
  #if data.customer.phone != "" [\ #data.customer.phone]
]
#v(4mm)

#let num(value) = align(right, value)
#table(
  columns: (7mm, 22mm, 1fr, 13mm, 21mm, 11mm, 11mm, 24mm),
  stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rule) },
  inset: (x: 1.3mm, y: 1.6mm),
  table.header(
    num[*No*], [*Kod*], [*Açıklama*], num[*Miktar*], num[*Birim fiyat*],
    num[*İsk.*], num[*KDV*], num[*Tutar*],
  ),
  ..data.lines.map(l => (
    num(l.no), l.code, l.description, num(l.quantity), num(l.unit_price),
    num(l.discount), num(l.vat), num(l.amount),
  )).flatten(),
)

// Toplamlar ve not birlikte kalır; son kalemle aynı sayfada başlamazsa yeni sayfaya geçer.
#block(breakable: false, width: 100%)[
  #v(2mm)
  #align(right, block(width: 82mm, table(
    columns: (1fr, auto),
    align: (left, right),
    stroke: none,
    inset: (x: 1.3mm, y: 0.9mm),
    ..data.totals.map(t => (label(t.label), num(t.value))).flatten(),
    table.hline(stroke: 0.7pt + ink),
    table.cell(inset: (x: 1.3mm, top: 1.8mm))[#text(size: 11pt, weight: "bold")[Genel toplam]],
    table.cell(inset: (x: 1.3mm, top: 1.8mm), num(text(size: 11pt, weight: "bold", data.gross))),
  )))
]

#if data.notes != "" {
  v(4mm)
  block(width: 100%, breakable: false)[
    #text(weight: "bold")[Not] \
    #data.notes
  ]
}

#if data.banks.len() > 0 {
  v(4mm)
  block(width: 100%, breakable: false)[
    #text(weight: "bold")[Banka hesaplarımız]
    #table(
      columns: (1fr, 20mm, auto),
      stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rule) },
      inset: (x: 1.3mm, y: 1.6mm),
      table.header([*Hesap*], [*Para birimi*], [*IBAN*]),
      ..data.banks.map(b => (b.name, b.currency, b.iban)).flatten(),
    )
  ]
}

#if data.footnote != "" {
  v(4mm)
  text(size: 8pt, fill: muted)[#data.footnote]
}
