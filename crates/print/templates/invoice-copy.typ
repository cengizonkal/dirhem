// Fatura sureti: A4, düz kâğıt, logolu başlık. Müşteriye WhatsApp ya da e-postayla gönderilir.
// Veri Rust'tan JSON olarak gelir; sayılar orada biçimlenmiştir, burada yalnızca yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let ink = rgb("#1b2a5e")
#let muted = rgb("#5b6478")
#let rule = rgb("#d5d9e2")

#set page(
  paper: "a4",
  margin: (x: 15mm, top: 14mm, bottom: 18mm),
  footer: context [
    #set text(size: 8pt, fill: muted)
    #(data.company.name, data.invoice_no, data.printed_at).filter(part => part != "").join(" · ")
    #h(1fr)
    Sayfa #counter(page).display() / #counter(page).final().first()
  ],
)
#set text(font: "Liberation Sans", size: 9pt, lang: "tr", fill: ink)
#set par(leading: 0.45em, spacing: 0.6em)

// Başlık: logo, firma; sağda belge bilgileri.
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
  column-gutter: 5mm,
  align: top,
  logo,
  {
    let lines = (data.company.address, data.company.tax, data.company.phone).filter(l => l != "")
    if data.company.name != "" { text(size: 13pt, weight: "bold", data.company.name) }
    if lines.len() > 0 { linebreak(); lines.join(linebreak()) }
  },
  align(right)[
    #text(size: 15pt, weight: "bold")[Fatura sureti] \
    #grid(
      columns: (auto, auto),
      column-gutter: 3mm,
      row-gutter: 0.6em,
      align: (right, left),
      text(fill: muted)[Fatura no], strong(data.invoice_no),
      ..if data.form_no != "" { (text(fill: muted)[Matbu no], data.form_no) },
      text(fill: muted)[Tarih], data.date,
      text(fill: muted)[Vade], data.due_date,
      text(fill: muted)[Para birimi], data.currency,
    )
  ],
)

#v(5mm)
#block(width: 100%, inset: 3mm, stroke: 0.5pt + muted, radius: 2pt)[
  #text(fill: muted)[Sayın] \
  #text(weight: "bold")[#data.customer.name]
  #if data.customer.address != "" [\ #data.customer.address]
  #if data.customer.tax != "" [\ #data.customer.tax]
]
#v(4mm)

#let num(value) = align(right, value)
#let head = ([*Kod*], [*Açıklama*], num[*Miktar*], num[*Birim fiyat*])
#let head = head + if data.has_discount { (num[*İsk. %*],) } else { () }
#let head = head + (num[*KDV %*], num[*Tutar*])
#let widths = (22mm, 1fr, 15mm, 23mm) + if data.has_discount { (15mm,) } else { () } + (15mm, 26mm)

#table(
  columns: widths,
  stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rule) },
  inset: (x: 1.5mm, y: 1.8mm),
  table.header(..head),
  ..data
    .lines
    .map(l => {
      let cells = (l.code, l.description, num(l.quantity), num(l.unit_price))
      if data.has_discount { cells.push(num(l.discount)) }
      cells + (num(l.vat), num(l.amount))
    })
    .flatten(),
)

#v(3mm)
#grid(
  columns: (1fr, 75mm),
  column-gutter: 8mm,
  [
    #text(fill: muted)[Yazı ile:] #data.in_words
    #if data.rate != "" [
      #v(2mm)
      #text(fill: muted)[Kur:] #data.rate \
      #text(fill: muted)[TL karşılığı:] #data.gross_try
    ]
    #if data.notes != "" [
      #v(2mm)
      #text(fill: muted)[Not:] #data.notes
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
#text(size: 8pt, fill: muted)[
  Bu belge faturanın suretidir; asıl fatura matbu formdur.
]
