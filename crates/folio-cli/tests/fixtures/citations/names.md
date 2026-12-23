---
references:
- {id: p1, type: book, author: [{family: Lee, given: Ann Marie},{family: Lee, given: Bo}], title: "Sorting: the a-b-c's of \"it\"", issued: 2010, publisher: "P. & Co.", publisher-place: "Boston, MA"}
- {id: p2, type: book, author: [{family: Lee, given: Ann Marie}], title: "What now?", issued: 2010-12, publisher: P}
- {id: p3, type: article-journal, author: [{family: Lee, given: Al}], title: "End with dot.", issued: 2011, container-title: "J. Dot.", volume: 1, issue: 2, page: 1}
- {id: p4, type: chapter, author: [{family: Núñez, given: Íñigo, suffix: Sr.}], editor: [{family: Lee, given: Bo},{family: Øst, given: Kai}], translator: [{family: Tr, given: T.}], title: "Chapter: *Homo sapiens* and H~2~O", container-title: "Handbook of x^2^", issued: 2012, publisher: Springer, page: 55-67, edition: 2, volume: 3, DOI: 10.9/xx}
- {id: p5, type: article-journal, author: [{family: Zed, given: Z.},{literal: The Working Group}], title: "Group work", container-title: Annals, container-title-short: Ann., issued: 2013-04-05, volume: 12, issue: "3-4", page: 1034-1045, ISSN: 1234-5678, URL: "https://a.b/c"}
- {id: p6, type: book, author: [{family: Lee, given: Ann Marie}], title: Reprint, issued: 2010, original-date: 1850, publisher: Q}
- {id: p7, type: report, author: [{literal: OECD}], title: Outlook, issued: 2014-06, number: 7, genre: Working paper, URL: "https://oecd.org/x", accessed: 2015-01-02, publisher: OECD, publisher-place: Paris}
- {id: p8, type: manuscript, author: [{family: Man, given: U.}], title: Papers, archive: Library of X, archive_location: "box 3", issued: 1901, genre: letter}
- {id: p9, type: post-weblog, author: [{family: Blo, given: G.}], title: My post, container-title: Blog, issued: 2016-07-08, URL: "http://blog.example/p?q=1", accessed: 2016-08-09}
- {id: p10, type: speech, author: [{family: Spe, given: K.}], title: A speech, event-title: Conf X, event-place: Oslo, issued: 2017-02-03, genre: Keynote}
nocite: |
  @p10, @p9
---

As @p1 [chap. 3] shows, and also [see @p2; @p3, pp. 1-2; compare @p4, and others]. "Quoted" [@p5]. (See [@p6].) Then *@p7 [§ 4]*[^n].

[^n]: Note citing [@p1, p. 7; @p8] and @p2.

> Quote [-@p3, p. 9]. More [@p1; @p2; @p6]!

- item [@p5; @nokey]
- @p4 said [@p8].
