---
link-citations: true
references: [{id: a, type: book, author: {family: Aa}}, {id: b, type: book, author: {family: Bb}}]
---

[@b, x; -@a; @b]

[@b; -@a; @a, x]

[@b; @a; -@b; @a, x]
