---
references: [{id: a, type: book, title: Ap, issued: {date-parts: [[2010]]}},{id: b, type: book, title: Bi, author: [{family: Doe}]},{id: c, type: book},{id: d, type: book},{id: e, type: book, author: [{family: Doe}]}]
---

@a next.

[-@b]

[@c; @a; @c]

@d x
