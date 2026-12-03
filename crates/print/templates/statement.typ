// Cari hesap ekstresi: A4, düz kâğıt. Veri Rust'tan JSON olarak gelir; sayılar orada
// biçimlenmiştir, burada yalnızca yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let ink = rgb("#1b2a5e")
#let muted = rgb("#5b6478")

#set page(
  paper: "a4",
  margin: (x: 15mm, top: 15mm, bottom: 18mm),
  footer: context [
    #set text(size: 8pt, fill: muted)
    #data.company.name · #data.printed_at
    #h(1fr)
    Sayfa #counter(page).display() / #counter(page).final().first()
  ],
)
#set text(font: "Liberation Sans", size: 9pt, lang: "tr", fill: ink)
#set par(leading: 0.45em, spacing: 0.6em)

// Başlıktaki logo (`logo.rs`): firmanın logosu; yoksa logo basılmaz. Geniş logo en çok 40 mm geniş,
// öteki 18 mm yüksektir.
#let logo = if "logo" in sys.inputs {
  if sys.inputs.logo_wide {
    image(sys.inputs.logo, format: sys.inputs.logo_format, width: 40mm)
  } else {
    image(sys.inputs.logo, format: sys.inputs.logo_format, height: 18mm)
  }
}

#grid(
  columns: if logo == none { (1fr, 1fr) } else { (auto, 1fr, 1fr) },
  gutter: 8mm,
  ..if logo != none { (logo,) },
  [
    #text(size: 13pt, weight: "bold")[#data.company.name] \
    #data.company.address \
    #if data.company.tax != "" [#data.company.tax \ ]
    #data.company.phone
  ],
  align(right)[
    #text(size: 15pt, weight: "bold")[Cari hesap ekstresi] \
    #data.period \
    Para birimi: #data.sections.map(s => s.currency).join(", ")
  ],
)

#v(6mm)
#block(width: 100%, inset: 3mm, stroke: 0.5pt + muted, radius: 2pt)[
  #text(weight: "bold")[#data.party.name] \
  #data.party.address
  #if data.party.tax != "" [\ #data.party.tax]
]
#v(4mm)

#let money(value) = align(right, value)
// Her para birimi kendi tablosundadır; bölüm başlığı birden çok bölüm varsa yazar.
#for (index, section) in data.sections.enumerate() [
  #if index > 0 { v(6mm) }
  #if data.sections.len() > 1 [
    #text(size: 11pt, weight: "bold")[#section.currency hesabı]
    #v(1mm)
  ]
  #table(
    columns: (20mm, 27mm, 1fr, 20mm, 14mm, 22mm, 22mm, 25mm),
    stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rgb("#d5d9e2")) },
    inset: (x: 1.5mm, y: 1.6mm),
    table.header(
      [*Tarih*], [*Belge*], [*Belge no*], [*Vade*], money[*Bekleme*], money[*Borç*], money[*Alacak*],
      money[*Bakiye (#section.currency)*],
    ),
    [], [_Devir_], [], [], [], [], [], money(section.opening),
    ..section.lines.map(l => (
      l.date, l.document, l.number, l.due, money(l.waiting), money(l.debit), money(l.credit), money(l.balance),
    )).flatten(),
    table.cell(colspan: 5)[*Kapanış bakiyesi*], money[*#section.total_debit*], money[*#section.total_credit*], money[*#section.closing*],
  )
  #if section.oldest != "" [
    #v(1mm)
    #text(weight: "bold")[#section.oldest]
  ]
]

#v(4mm)
#text(fill: muted, size: 8pt)[#data.note]
