---
link-citations: true
references: 
- {id: a, type: book, title: Apple}
- {id: b, type: book, title: Birch, author: [{family: Doe}]}
- {id: c, type: book, title: Cedar, author: [{family: Alf}], issued: {date-parts: [[2001]]}}
---

Word [@a; @c x; @a].

Word @a, next.

[@b; @a; @b, p. 3]

@b [@b]
