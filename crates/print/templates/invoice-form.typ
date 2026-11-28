// Matbu fatura formunun gövdesi.
//
// Form A4'tür ve alt alta iki eş yarıdan oluşur; her yarının başlığı (logo, unvan, numara)
// matbaada basılmıştır. Bu şablon yalnızca başlığın altındaki gövdeyi, iki yarıya da aynı
// içerikle basar. Veri Rust'tan JSON olarak gelir: burada hesap yoktur, yalnızca yerleşim vardır.

#let data = json(bytes(sys.inputs.data))
#let L = data.layout

#let ink = rgb("#1b2a5e")
#let hairline = 0.5pt + ink
#let rh = L.row_height * 1mm
#let pad = 1mm
#let columns = L.columns.map(w => w * 1mm)
#let width = columns.sum()

#set page(paper: "a4", margin: 0pt)
#set text(font: "Liberation Sans", size: L.font_size * 1pt, lang: "tr", fill: ink)
#set par(leading: 0.3em, spacing: 0pt)

// Metni verilen genişliğe sığdırır: taşan kısmı keser ve sonuna "…" koyar. Alt satıra geçmez.
#let fit(value, max-width) = context {
  if measure(value).width <= max-width {
    value
  } else {
    let letters = value.clusters()
    let n = letters.len()
    while n > 1 and measure(letters.slice(0, n).join() + "…").width > max-width {
      n -= 1
    }
    letters.slice(0, n).join() + "…"
  }
}

// Sayıyı kesmeden sığdırır: sığmıyorsa yazıyı küçültür. Tutarlar asla kısaltılmaz ve bölünmez.
#let fit-number(value, max-width) = context {
  let natural = measure(value).width
  if natural <= max-width {
    box(value)
  } else {
    box(text(size: 1em * (max-width / natural), value))
  }
}

#let cell(body, align: left) = table.cell(align: align + horizon, body)

// Bir yarının gövdesi. `y`: sayfanın üstünden uzaklık (mm).
#let half(y) = place(top + left, dx: L.left * 1mm, dy: y * 1mm, block(width: width, {
  // 1. Para birimi
  block(
    width: 100%,
    height: L.first_row_height * 1mm,
    inset: (x: pad),
    align(right + horizon)[Para Birimi: #h(2mm) #strong(data.currency_label)],
  )

  // 2. Müşteri ve tarih. Kutunun alt çizgisi, kalem tablosunun üst çizgisidir.
  {
    let label-w = 19mm
    let right-w = 44mm
    let text-w = width - label-w - right-w - 2 * pad
    block(
      width: 100%,
      stroke: (top: hairline, left: hairline, right: hairline),
      inset: (x: pad),
      grid(
        columns: (label-w, 1fr, right-w),
        rows: rh,
        align: left + horizon,
        [Sayın], [: #fit(data.customer.name, text-w - 2mm)],
        align(right)[Tarih: #h(2mm) #data.date],
        // Program numarası basılmaz: matbu formun kendi numarası vardır.
        [Adres], grid.cell(colspan: 2)[: #fit(data.customer.address, text-w + right-w - 2mm)],
        [V. Dairesi],
        grid.cell(colspan: 2)[: #fit(data.customer.tax_office, 60mm) #h(1fr) V.D. Ş.M: #h(1mm) #data.customer.tax_no #h(1fr)],
      ),
    )
  }

  // 3. Kalemler: başlık + sabit sayıda satır. Boş satırlar da çizilir.
  {
    let description-w = columns.at(1) - 2 * pad
    let rows = L.line_rows
    table(
      columns: columns,
      rows: rh,
      inset: (x: pad, y: 0pt),
      stroke: (x, y) => (
        left: hairline,
        right: hairline,
        top: if y <= 1 { hairline },
        bottom: if y == rows { hairline },
      ),
      fill: (x, y) => if L.zebra and y > 0 and calc.even(y) { rgb("#e6edf7") },
      ..("Kod", "Açıklama", "Miktar", "Birim Fiyat", "İsk. %", "KDV %", "Tutar").map(title => cell(
        align: center,
        box(title),
      )),
      ..data
        .lines
        .map(line => (
          cell(fit(line.code, columns.at(0) - 2 * pad)),
          cell(fit(line.description, description-w)),
          cell(align: right, fit-number(line.quantity, columns.at(2) - 2 * pad)),
          cell(align: right, fit-number(line.unit_price, columns.at(3) - 2 * pad)),
          cell(align: right, fit-number(line.discount, columns.at(4) - 2 * pad)),
          cell(align: right, fit-number(line.vat, columns.at(5) - 2 * pad)),
          cell(align: right, fit-number(line.amount, columns.at(6) - 2 * pad)),
        ))
        .flatten(),
      ..range(rows - data.lines.len()).map(_ => range(7).map(_ => cell([]))).flatten(),
    )
  }

  // 4. Toplamlar (sağda), yazıyla tutar ve imzalar (solda).
  {
    let label-w = columns.at(4) + columns.at(5)
    let value-w = columns.at(6)
    let n = calc.max(5, data.totals.len())
    grid(
      columns: (1fr, label-w, value-w),
      rows: rh,
      grid.cell(rowspan: n, inset: (right: 2mm), grid(
        columns: (1fr, 1fr),
        rows: rh,
        align: left + horizon,
        grid.cell(colspan: 2, []),
        grid.cell(colspan: 2, rowspan: 2, stroke: hairline, inset: (x: pad))[
          Yazı ile: #h(1mm) #data.in_words
        ],
        [], grid.cell(inset: (x: pad))[Teslim Alan:],
        grid.cell(inset: (x: pad))[İmza:], grid.cell(inset: (x: pad))[İmza:],
      )),
      ..data
        .totals
        .map(total => {
          let style = if total.bold { strong } else { it => it }
          (
            grid.cell(align: left + horizon, inset: (x: pad), style(total.label)),
            grid.cell(
              align: right + horizon,
              inset: (x: pad),
              stroke: hairline,
              fit-number(style(total.value), value-w - 2 * pad),
            ),
          )
        })
        .flatten(),
    )
  }
}))

#half(L.first_top)
#half(L.second_top)

// Ayar cetvelleri (isteğe bağlı): çıktı boş formun üstüne tutulduğunda kaymayı milimetreyle
// okumak için. Dikey cetvel sağ kenardadır ve kâğıdın üst kenarından ölçer; yatay cetvel
// iki yarının arasındadır ve kâğıdın sol kenarından ölçer.
#if L.ruler {
  let mark = 0.3pt + red
  let label(body) = text(size: 5pt, fill: red, body)
  let tick(mm) = if calc.rem(mm, 10) == 0 { 4mm } else if calc.rem(mm, 5) == 0 { 2.5mm } else { 1.2mm }
  for mm in range(5, 295) {
    place(top + left, dx: 205mm - tick(mm), dy: mm * 1mm, line(length: tick(mm), stroke: mark))
    if calc.rem(mm, 10) == 0 {
      place(top + left, dx: 198.2mm, dy: mm * 1mm - 0.9mm, label(str(mm)))
    }
  }
  let y = 147mm
  for mm in range(5, 206) {
    place(top + left, dx: mm * 1mm, dy: y, line(angle: 90deg, length: tick(mm), stroke: mark))
    if calc.rem(mm, 10) == 0 and mm < 195 {
      place(top + left, dx: mm * 1mm + 0.5mm, dy: y + 3.2mm, label(str(mm)))
    }
  }
}
