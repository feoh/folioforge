---
references:
- {id: k1, type: book, author: [{family: Kim, given: Anna}], title: First book, issued: 2000, publisher: P}
- {id: k2, type: book, author: [{family: Kim, given: Bert}], title: Second book, issued: 2000, publisher: P}
- {id: k3, type: book, author: [{family: Kim, given: Anna}], title: Third book, issued: 2000, publisher: P}
- {id: k4, type: article-journal, author: [{family: Kim, given: Anna},{family: Lee, given: C.},{family: Park, given: D.},{family: Qi, given: E.}], title: Fourth, issued: 2004, container-title: J}
- {id: k5, type: article-journal, author: [{family: Kim, given: Anna},{family: Lee, given: C.},{family: Ross, given: D.},{family: Qi, given: E.}], title: Fifth, issued: 2004, container-title: J}
- {id: k6, type: article-journal, author: [{family: Kim, given: Anna},{family: Lee, given: C.},{family: Park, given: D.},{family: Qi, given: E.}], title: Sixth, issued: 2004, container-title: J}
- {id: m1, type: article-journal, author: [{family: Mo, given: A.}], title: One, issued: 1990, container-title: J}
- {id: m2, type: article-journal, author: [{family: Mo, given: A.}], title: Two, issued: 1991, container-title: J}
- {id: m3, type: article-journal, author: [{family: Mo, given: A.}], title: Three, issued: 1991, container-title: J}
- {id: m4, type: article-journal, author: [{family: Mo, given: A.}], title: Four, issued: 1991, container-title: J}
- {id: x1, type: book, title: No author, issued: 1990}
- {id: x2, type: book, title: No author, issued: 1990}
---

[@k1; @k2; @k3]. [@k4; @k5; @k6].

[@m1; @m2; @m3; @m4]; [@m2; @m1; @k1; @m3, p. 3; @m4]; [see @m1; and @m2]. @m1 [p. 3; @k1; @m2].

[@x1; @x2]. [@k1, p. 3] [@k1, p. 3] [@k1, p. 4] [@k1] [@k1]. [@m1; @k1; @k2; @k3; @k4]. @k4. [-@k5; -@k6].
