---
references:
- {"id": "a", "type": "book", "author": [{"family": "Doe", "given": "K"}], "issued": {"date-parts": [[2001]]}, "title": "A"}
- {"id": "b", "type": "book", "author": [{"family": "Roe", "given": "K"}], "issued": {"date-parts": [[2002]]}, "title": "B"}
- {"id": "c", "type": "book", "author": [{"family": "Poe", "given": "K"}], "issued": {"date-parts": [[2003]]}, "title": "C"}
---

[@a, see [@b]]

[@b]

[@a, *see [@b]*]

[@a, see [@b] and [@c]]

[see [@b] @a, and [@c]]

[@a, see [@b, and [@c]]]

@a [see @b; @c]

[@a, ^[n @b]]

x^[t [@a, see [@b]].]

x^[[@a]]

-@a [p. 3]
