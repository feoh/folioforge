# JATS and BITS reader conformance fixtures

`ordinary.xml`, `bits-book.xml`, and `media.xml` were independently authored for Folioforge by the JATS-reader contributor. The article and book describe fictional coastal monitoring organizations and procedures; the media example uses a newly generated one-pixel GIF. None is copied or adapted from Pandoc, a JATS/BITS sample corpus, or other external documentation. They are licensed under this repository's Apache-2.0 OR MIT terms.

The complete `*.expected.json` outputs are captured from the checksum-pinned Pandoc 3.14 Linux x86-64 reference in `compat/3.14/manifest.json`. `footnotes.xml` is an independently authored probe for a JATS `xref ref-type="fn"` resolving to a `fn-group` note; the oracle renders the reference as an inline `Note` and its exact JSON is in `footnotes.expected.json`. Its pinned executable SHA-256 is `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`.

```sh
/tmp/pandoc-3.14/bin/pandoc -f jats -t json ordinary.xml
/tmp/pandoc-3.14/bin/pandoc -f bits -t json bits-book.xml
/tmp/pandoc-3.14/bin/pandoc -f jats -t json media.xml
/tmp/pandoc-3.14/bin/pandoc -f jats -t json footnotes.xml
```

Pandoc accepts `bits` as an alias/profile for the JATS reader, and these commands produce the expected full Pandoc JSON documents. The matching cases in `compat/3.14/cases/` exercise both accepted reader names with the ordinary article, book, and media fixtures; the `jats-reader-footnote-xref` case separately pins the `fn` reference mapping.

Pandoc 3.14 `-f jats -t json media.xml` retains the local image reference as `station.gif` and the data URI as its original URL; the pinned `media.expected.json` therefore verifies that the reader preserves both target strings exactly in ordinary JSON. Its JSON result contains no media bag or content digest. The Folioforge reader additionally resolves allowed local and data-URI graphics through the bounded `ConversionContext` into the document's SHA-256 media store while leaving the AST target strings unchanged. The generated local GIF and data URI contain the same 34 bytes, so the media store deduplicates them to digest `1e85ec81b9800b4c443d39caca0d0926089a3ac201120db1ceb45b93789480b8`. Missing or denied local files and remote references remain unchanged in the AST and do not add media; remote references are never fetched. With `--extract-media=/tmp/jats-extract-test-fixture` (run from this fixture directory), Pandoc rewrites image targets, which is outside ordinary JSON behavior. Entities that the document itself declares are expanded within limits; external DTDs are never loaded. `tab-options.xml` pins default, width-2/8, literal-preserve and explicit-false behavior for `preformat` content, including Unicode, against the same Pandoc 3.14 binary.

`front-matter.xml`, `body-blocks.xml` and `bits-parts.xml` were written for Folioforge; nothing in them comes from Pandoc's tests or another project. They cover the front matter and CSL references, tables, figures, math and lists, and the parts of a BITS book. The expected JSON was produced by the checksum-pinned Pandoc 3.14 with `-f jats -t json` (`-f bits` for `bits-parts.xml`).
