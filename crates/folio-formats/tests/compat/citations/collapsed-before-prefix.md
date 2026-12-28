---
references: 
- {id: a, type: book, title: Apple, author: [{family: Doe}], issued: {date-parts: [[2001]]}}
- {id: b, type: book, title: Birch, author: [{family: Roe}], issued: {date-parts: [[2001]]}}
- {id: c, type: book, title: Cedar, author: [{family: Doe}], issued: {date-parts: [[2001]]}}
- {id: d, type: book, title: Dogwood, author: [{family: Doe}], issued: {date-parts: [[2002]]}}
---

[@a; @c; see @b]

[@a; @a; see @b]

[@b; see @a]

[@a; @d; @b x; @b]
