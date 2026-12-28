---
references: 
- {id: a, type: book, title: Apple, author: [{family: Doe}, {family: Alf}, {family: Roe}], issued: {date-parts: [[2001]]}}
- {id: b, type: book, title: Birch, author: [{family: Doe}, {family: bee}, {family: Roe}], issued: {date-parts: [[2002]]}}
- {id: c, type: book, title: Cedar, language: en, author: [{family: Doe}, {family: Bee}, {family: Roe}], issued: {date-parts: [[2003]]}}
- {id: d, type: book, title: Dogwood, author: [{family: Doe}], issued: {date-parts: [[2004]]}}
- {id: e, type: book, title: Elm, editor: [{family: Doe}], issued: {date-parts: [[2005]]}}
---

[@a; @b]

[@a; @c]

[@d; @e]
