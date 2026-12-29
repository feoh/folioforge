---
references: [{id: a, type: book, title: the pie, author: [{family: doe}, {family: "of roe"}], editor: [{family: ed}], issued: {date-parts: [[2001]]}}, {id: b, type: book, title: the pie, author: [{family: doe}, {family: "of roe"}], editor: [{family: ed}], issued: {date-parts: [[2001]]}}, {id: c, type: book, title: some pie, issued: {date-parts: [[2002]]}}]
---

[@a; @b]

@a

@c

[@c]
