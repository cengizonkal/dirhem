// e-Fatura: A4, düz kâğıt. Zorunlu öğeler (tüzük m.8, m.19): Daire amblemi, "Maliye Bakanlığı"
// ibaresi, karekod, düzenleme tarihi ve saati, satıcının ve alıcının kimliği, imza ve kaşe yeri.
// Veri Rust'tan JSON olarak gelir; sayılar orada biçimlenmiştir, burada yalnızca yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let ink = rgb("#1b2a5e")
#let muted = rgb("#5b6478")
#let rule = rgb("#d5d9e2")
#let warn = rgb("#b42318")

#set page(
  paper: "a4",
  margin: (x: 15mm, top: 12mm, bottom: 18mm),
  footer: context [
    #set text(size: 8pt, fill: muted)
    e-Fatura #data.number
    #h(1fr)
    Sayfa #counter(page).display() / #counter(page).final().first()
  ],
)
#set text(font: "Liberation Sans", size: 9pt, lang: "tr", fill: ink)
#set par(leading: 0.45em, spacing: 0.6em)

#let logo = if "logo" in sys.inputs {
  if sys.inputs.logo_wide {
    image(sys.inputs.logo, format: sys.inputs.logo_format, width: 40mm)
  } else {
    image(sys.inputs.logo, format: sys.inputs.logo_format, height: 16mm)
  }
}

#let party(p) = {
  text(size: 10pt, weight: "bold", p.name)
  let rows = (
    p.address,
    if p.vkn != "" { "VKN: " + p.vkn } else { "" },
    p.document,
    if p.branch != "" { "Şube: " + p.branch } else { "" },
    if p.phone != "" { "Tel: " + p.phone } else { "" },
    p.email,
  ).filter(row => row != "")
  if rows.len() > 0 {
    linebreak()
    rows.join(linebreak())
  }
}

#if data.trial {
  block(width: 100%, inset: 2mm, stroke: 0.7pt + warn, radius: 2pt, align(center, text(
    fill: warn,
    weight: "bold",
  )[DENEME · Test ortamında düzenlendi, mali değeri yoktur]))
  v(1mm)
}

// Başlık: solda satıcı, ortada amblem ve ibareler, sağda karekod.
#grid(
  columns: (1fr, 46mm, 1fr),
  column-gutter: 4mm,
  align: (left + top, center + top, right + top),
  {
    if logo != none {
      logo
      v(1.5mm)
    }
    party(data.seller)
  },
  {
    image(sys.inputs.emblem, format: "svg", height: 20mm)
    v(1mm)
    text(size: 9pt, weight: "bold")[Maliye Bakanlığı]
    linebreak()
    text(size: 8pt)[Gelir ve Vergi Dairesi]
    v(1mm)
    text(size: 16pt, weight: "bold")[e-Fatura]
  },
  image(sys.inputs.qr, format: "svg", width: 34mm),
)

#v(4mm)
#grid(
  columns: (1fr, 84mm),
  column-gutter: 5mm,
  block(width: 100%, inset: 3mm, stroke: 0.5pt + muted, radius: 2pt)[
    #text(fill: muted)[Sayın] \
    #party(data.customer)
  ],
  grid(
    columns: (auto, 1fr),
    column-gutter: 3mm,
    row-gutter: 0.65em,
    align: (left, right),
    text(fill: muted)[e-Fatura no], text(size: 8.5pt, weight: "bold", box(data.number)),
    text(fill: muted)[Düzenleme], data.issued_at,
    text(fill: muted)[Vade], data.due_date,
    text(fill: muted)[Para birimi], data.currency,
    ..if data.rate != "" { (text(fill: muted)[Kur], data.rate) },
    ..if data.invoice_no != "" { (text(fill: muted)[Belge no], data.invoice_no) },
    text(fill: muted)[Doğrulama kodu], text(size: 7.5pt, data.code),
  ),
)
#v(4mm)

#let num(value) = align(right, value)
#let head = ([*\#*], [*Kod*], [*Açıklama*], num[*Miktar*], num[*Birim fiyat*])
#let head = head + if data.has_discount { (num[*İsk. %*],) } else { () }
#let head = head + (num[*KDV %*], num[*Tutar*])
#let widths = (8mm, 22mm, 1fr, 15mm, 23mm) + if data.has_discount { (14mm,) } else { () } + (14mm, 26mm)

#table(
  columns: widths,
  stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rule) },
  inset: (x: 1.5mm, y: 1.6mm),
  table.header(..head),
  ..data
    .lines
    .map(l => {
      let cells = (str(l.no), l.code, l.description, num(l.quantity), num(l.unit_price))
      if data.has_discount { cells.push(num(l.discount)) }
      cells + (num(l.vat), num(l.amount))
    })
    .flatten(),
)

// Toplamlar, notlar ve imza yeri sayfa sonunda birbirinden ayrılmaz.
#block(breakable: false, width: 100%)[
  #v(2mm)
  #grid(
    columns: (1fr, 75mm),
    column-gutter: 8mm,
    [
      #text(fill: muted)[Yazı ile:] #data.in_words
      #if data.gross_try != "" [
        #v(2mm)
        #text(fill: muted)[TL karşılığı:] #data.gross_try
      ]
      #if data.notes != "" [
        #v(2mm)
        #text(fill: muted)[Açıklama:] #data.notes
      ]
    ],
    table(
      columns: (1fr, auto),
      stroke: none,
      inset: (x: 1.5mm, y: 1.4mm),
      ..data
        .totals
        .map(t => {
          if t.bold {
            (
              table.cell(stroke: (top: 0.7pt + ink))[*#t.label*],
              table.cell(stroke: (top: 0.7pt + ink), num[*#t.value*]),
            )
          } else {
            (t.label, num(t.value))
          }
        })
        .flatten(),
    ),
  )
  #v(6mm)
  #grid(
    columns: (1fr, 60mm),
    column-gutter: 8mm,
    align(bottom, text(size: 8pt, fill: muted)[
      Faturayı doğrulamak için karekodu okutun.
    ]),
    block(width: 100%, height: 26mm, inset: 2mm, stroke: 0.5pt + muted, radius: 2pt, text(
      size: 8pt,
      fill: muted,
    )[Satıcı: imza ve kaşe]),
  )
]
