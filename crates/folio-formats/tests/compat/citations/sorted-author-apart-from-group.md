---
references: 
- {id: b, type: book, title: Birch, author: [{family: Doe}]}
- {id: d, type: book, title: Dogwood, author: [{family: Alf}], issued: {date-parts: [[2001]]}}
- {id: e, type: book, title: Elm, author: [{family: Doe}], issued: {date-parts: [[2002]]}}
---

@e [@b]

@d [@b; @e]

@b [@d; @e]
