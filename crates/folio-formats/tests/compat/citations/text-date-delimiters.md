---
references:
- {id: a, title: A, author: [{family: Doe}], issued: {literal: spring}}
- {id: b, title: B, author: [{family: Doe}], issued: {literal: spring}}
- {id: c, title: C, author: [{family: Doe}], issued: {date-parts: [[2001]]}}
- {id: d, title: D, author: [{family: Doe}], issued: {date-parts: [[2001]]}}
- {id: e, title: E, author: [{family: Roe}]}
- {id: f, title: F, author: [{family: Roe}], issued: {literal: spring}}
---

[@a; @b; @c; @d; @e; @f]

[@a; @c]
