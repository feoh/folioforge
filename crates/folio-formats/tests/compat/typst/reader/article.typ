#set page(paper: "a4", margin: 2cm)
#set text(font: "New Computer Modern", size: 11pt)
#set par(justify: true)
#set heading(numbering: "1.1")
#show heading.where(level: 1): set align(center)
#show link: underline

#align(center)[
  #text(17pt)[*A study of tides*]

  Mara Quill \
  Gannet Cove \
  #link("mailto:mara@example.org")
]

#outline()

= Introduction <intro>
As shown in @intro and @fig, see also @netwok.

#figure(
  [A drawing],
  caption: [The _coast_ at low water.],
) <fig>

== Method
#lorem(10)

$ integral_0^oo e^(-x^2) dif x = sqrt(pi)/2 $ <gauss>

#bibliography("works.bib")
