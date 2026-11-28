// Hesap bildirisi: carinin açık faturaları, bekleme ve durumuyla. A4, düz kâğıt, logolu başlık.
// Veri Rust'tan JSON olarak gelir; sayılar ve tarihler orada biçimlenmiştir, burada yalnızca
// yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let ink = rgb("#1b2a5e")
#let muted = rgb("#5b6478")
#let rule = rgb("#d5d9e2")
// Durumun satır rengi: DİKKAT sarı, GECİKMİŞ somon, KRİTİK kırmızı.
#let fills = (
  waiting: none,
  attention: rgb("#fdf1c7"),
  late: rgb("#fbdccf"),
  critical: rgb("#f6c3c3"),
)

#set page(
  paper: "a4",
  margin: (x: 15mm, top: 15mm, bottom: 18mm),
  footer: context [
    #set text(size: 8pt, fill: muted)
    Hesap bildirisi · #data.company.name · #data.printed_at
    #h(1fr)
    Sayfa #counter(page).display() / #counter(page).final().first()
  ],
)
#set text(font: "Liberation Sans", size: 9pt, lang: "tr", fill: ink)
#set par(leading: 0.45em, spacing: 0.6em)

#let stacked(items) = items.filter(x => x != "").join(linebreak())
#let label(body) = text(fill: muted, body)
#let num(value) = align(right, value)

// Başlık: logo ve firma solda, belgenin adı ve rapor tarihi sağda.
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
    #text(size: 16pt, weight: "bold")[Hesap bildirisi]
    #v(1mm)
    #label[Rapor tarihi] #h(2mm) #strong(data.as_of)
  ],
)

#v(6mm)
#grid(
  columns: (1fr, auto),
  column-gutter: 6mm,
  block(width: 100%, inset: 3mm, stroke: 0.5pt + muted, radius: 2pt)[
    #label[Sayın] \
    #text(weight: "bold")[#data.party.name]
    #if data.party.address != "" [\ #data.party.address]
    #if data.party.tax != "" [\ #data.party.tax]
    #if data.party.phone != "" [\ #data.party.phone]
  ],
  align(right + bottom)[
    #for section in data.sections [
      #label[#section.headline] #h(2mm) #text(size: 11pt, weight: "bold")[#section.net #section.currency] \
    ]
  ],
)
#v(4mm)

#if data.sections.len() == 0 [
  #block(width: 100%, inset: 4mm, fill: rgb("#f1f3f7"), radius: 2pt)[
    Açık fatura yok. Bakiye bu tarihte kapalıdır.
  ]
]

#for (index, section) in data.sections.enumerate() [
  #if index > 0 { v(6mm) }
  #text(size: 11pt, weight: "bold")[#section.title]
  #v(1mm)
  #table(
    columns: (19mm, 1fr, 19mm, 23mm, 23mm, 16mm, 16mm, 20mm),
    stroke: (x, y) => if y == 0 { (bottom: 0.7pt + ink) } else { (bottom: 0.3pt + rule) },
    inset: (x: 1.3mm, y: 1.6mm),
    table.header(
      [*Tarih*], [*Fatura*], [*Vade*], num[*Tutar*], num[*Kalan (#section.currency)*], num[*Bekleme*],
      num[*Gecikme*], [*Durum*],
    ),
    ..section.rows.map(r => {
      let fill = fills.at(r.level, default: none)
      (
        r.date, r.document, r.due, num(r.amount), num(r.open), num(r.waiting), num(r.overdue),
        strong(r.status),
      ).map(body => table.cell(fill: fill, body))
    }).flatten(),
    table.cell(colspan: 4)[*Toplam açık*], num[*#section.total_open*], table.cell(colspan: 3)[],
    ..(if section.unapplied != "" {
      (
        table.cell(colspan: 4)[#section.unapplied_label], num[−#section.unapplied], table.cell(colspan: 3)[],
        table.cell(colspan: 4)[*Net bakiye*], num[*#section.net*], table.cell(colspan: 3)[],
      )
    } else { () }),
  )
]

#v(4mm)
#text(fill: muted, size: 8pt)[#data.note]
