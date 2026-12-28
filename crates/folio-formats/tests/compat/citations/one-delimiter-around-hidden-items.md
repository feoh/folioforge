---
references: 
- {id: a, type: book, title: Apple, author: [{family: Doe}]}
- {id: b, type: book, title: Birch, author: [{family: Roe}]}
- {id: c, type: book, title: Cedar, author: [{family: Poe}]}
---

[@a; -@b; @c]

[@a; -@b; see @c]

[@a; -@b; -@c]

[-@a; @b]
