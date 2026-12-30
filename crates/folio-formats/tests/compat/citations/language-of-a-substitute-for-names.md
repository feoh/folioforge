---
references:
- {id: p1, type: book, title: T, issued: 2001, container-title: plain, language: de}
- {id: p2, type: book, title: T, issued: 2002, container-title: plain}
- {id: c1, type: book, title: T, issued: 2001, publisher: cased, language: de}
- {id: c2, type: book, title: T, issued: 2002, publisher: cased}
- {id: c3, type: book, title: T, issued: 2003, publisher: cased, language: de}
- {id: c4, type: book, title: T, issued: 2004, publisher: cased, language: fr}
- {id: r1, type: book, title: T, issued: 2001, publisher: region, language: de-DE}
- {id: r2, type: book, title: T, issued: 2002, publisher: region, language: de_de}
- {id: r3, type: book, title: T, issued: 2003, publisher: region, language: de}
- {id: g1, type: book, title: T, issued: 2001, volume: 3, language: de}
- {id: g2, type: book, title: T, issued: 2002, volume: 3}
- {id: g3, type: book, title: T, issued: 2003, volume: 3}
- {id: n1, type: book, title: T, issued: 2001, author: [{family: Au}], language: de}
- {id: n2, type: book, title: T, issued: 2002, author: [{family: Au}]}
...

Plain text [@p1; @p2].

Changed case [@c1; @c2; @c3; @c4].

Regions [@r1; @r2; @r3].

Several parts [@g1; @g2; @g3].

Names [@n1; @n2].
