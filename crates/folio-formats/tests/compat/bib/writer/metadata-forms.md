---
references:
- id: a
  type: article-journal
  title: 'A *b* **c** ~~d~~ x^2^ H~2~ [sc]{.smallcaps} [nc]{.nocase} `code` $x^2$ [l](u) "q" -- c^[note] [z]{.foo} [u]{.underline} <b>r</b> [p]{style="x"}'
  author:
  - Ida Vane
  - family: Oak *x*
    given: T.
    literal: null
    dropping-particle: da
  - name: The Club
  - given: G
  - literal: 'L *q*'
    comma-suffix: true
    static-ordering: true
    parse-names: true
  editor: Single Name
  translator:
    family: F
    given: G
  issued:
    year: 2019
    month: 5
    day: 3
  accessed: 2019-05-11
  event-date:
  - year: 2019
    month: 5
  - year: 2020
  original-date:
    date-parts:
    - - 2001
      - 2
    literal: x
  submitted: May 2019
  available-date:
    raw: 2019-05
    season: 2
  DOI: '10.1/x_*y*'
  URL: http://a.b/c
  volume: 3
  issue: true
  note: |
    para *one*

    para two
  keyword:
  - a
  - b
  custom:
    k: v
  abstract: "x\\\ny"
  Volume-Title: q
  isbn: 12
- title: no id
  type: [x]
- id: '*i* d'
  type: '*book*'
- id: 5
  issued: 2019/2020
  page: 11--19
- id: g
  issued: ''
  accessed: {literal: abc, circa: true}
  event-date: {season: 1, year: 2010}
  author: []
- notamap
- id: a
  title: dup
- {id: lit-a, type: book, issued: {literal: "abc *d* & e", circa: true}}
- {id: lit-b, type: book, issued: {literal: abc, year: 2019, month: 3}, accessed: {literal: "x"}}
- {id: lit-c, type: book, issued: {year: 2019, season: 3}}
- {id: lit-d, type: book, issued: {year: 2019, circa: true}, language: de, title: "x *Y* z", container-title: q}
- {id: lit-e, type: chapter, language: de, container-title: "q Z", collection-title: "s Q"}
---
