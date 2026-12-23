---
references:
- {"id": "a", "type": "book", "author": [{"family": "Doe", "given": "J"}], "issued": {"date-parts": [[2001]]}, "title": "Ta?"}
- {"id": "b", "type": "book", "author": [{"family": "Doe", "given": "J"}], "issued": {"date-parts": [[2002]]}, "title": "Tb"}
- {"id": "c", "type": "book", "author": [{"family": "Doe", "given": "J"}], "issued": {"date-parts": [[2002]]}, "title": "Tc"}
- {"id": "d", "type": "book", "author": [{"family": "Roe", "given": "J"}], "issued": {"date-parts": [[2001, 5], [2001, 7]]}, "title": "Td", "URL": "http://x/d"}
- {"id": "e", "type": "book", "author": [{"family": "Roe", "given": "J"}], "issued": {"date-parts": [[2001, 5]]}, "edition": "2nd ed.", "URL": "http://x/e"}
- {"id": "f", "type": "chapter", "author": [{"family": "Roe", "given": "J"}], "issued": {"date-parts": [[2003, 5], [2004, 6]]}, "title": "Tf"}
- {"id": "g", "type": "book", "title": "Tg"}
- {"id": "n", "type": "book"}
---

[@a; @a]

[@a; @d; @a]

[@a, p. 3; @a]

[@a; @a and]

[@a; see @a; @a]

[@a; @b; @a; @c; @b]

[-@a; @a]

@a [@b; @c]

[@d; see @e; @d; @b]

[@n]

[see @n]

[@g; @n]

@a

[@f; @g]
