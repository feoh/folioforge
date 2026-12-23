#table(columns: 2)[a][b][c][d]

#table(columns: (1fr, 2fr), [a],[b])

#table(columns: (1fr, auto), [a],[b])

#table(columns: (10%, 20%), [a],[b])

#table(columns: (1cm, 2cm), [a],[b])

#table(columns: (auto, auto), align: center, [a],[b])

#table(columns: 2, align: (left + top, right), [a],[b])

#table(columns: 2, align: (x, y) => if x == 0 { left } else { right }, [a],[b])

#table(columns: 3, align: (left, right), [a],[b],[c])

#table(columns: 2, table.cell(colspan: 2)[a], [b],[c])

#table(columns: 2, table.cell(rowspan: 2)[a], [b],[c])

#table(columns: 3, table.cell(rowspan: 2, colspan: 2)[a], [b],[c],[d],[e],[f])

#table(columns: 2, table.cell(align: right)[a], table.cell(x: 0, y: 1)[b], [c])

#table(columns: 2, table.header[a][b], [c],[d], table.footer[e][f])

#table(columns: 2, table.header(table.cell(colspan: 2)[a],[x],[y]), [c],[d])

#table(columns: 2, table.hline(), [a], table.vline(), [b], table.hline())

#table(columns: 2, [a

b],[c])

#table(columns: 2, [- a],[c])

#table(columns: 2, [],[c])

#table(columns: 2, "a",[c])

#table(columns: 2, 1, 2)

#table([a],[b])

#table(columns: 2, [a],[b],[c])

#table(columns: 2, ..("a","b","c").map(x => [#x]))

#table(columns: 2, table.header[a][b], table.header(level: 2)[c][d], [e], [f])

#table(columns: 0, [a])

#table()

#table(columns: 2, align: right, table.header[a][b],[c],[d])

#table(columns: 2, align: horizon, [c],[d])

#grid(columns: 2, grid.header[a][b], grid.cell(colspan: 2)[c])

#table(columns: 2, [a $x$],[*b* `c`])

#table(columns: 2, [a#footnote[n]],[#image("a.png")])

#table(columns: 2, table.cell(rowspan: 2)[a], [b])

#table(columns: 2, table.cell(colspan: 3)[a], [b])

#table(columns: (1fr,1fr,1fr), [a],[b],[c])

#table(columns: (1fr, 30%), [a],[b])

#table(columns: auto, [a],[b])

#table(columns: 2, align: (_, y) => left, table.header[a][b],[c],[d])

#table(columns: 2, [#block[a]],[b])

#table(columns: 2, [a\ b],[b])

#table(columns: 2, [$ x $],[b])

#table(columns: 2, rows: 2, [a])

#figure(table(columns: 1, [a]), caption: [c]) <x>

#figure(caption: [c], align(center, table(columns: 1, [a])))

#figure(caption: [c], grid(columns: 2, [a],[b]))

#figure(caption: [c])[#table(columns: 1, [a]) <x>]
