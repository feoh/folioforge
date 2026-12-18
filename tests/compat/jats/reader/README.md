# JATS and BITS reader conformance fixtures

`ordinary.xml`, `bits-book.xml`, and `media.xml` were independently authored for Folioforge by the JATS-reader contributor. The article and book describe fictional coastal monitoring organizations and procedures; the media example uses a newly generated one-pixel GIF. None is copied or adapted from Pandoc, a JATS/BITS sample corpus, or other external documentation. They are licensed under this repository's Apache-2.0 OR MIT terms.

The complete `*.expected.json` outputs are captured from the checksum-pinned Pandoc 3.14 Linux x86-64 reference in `compat/3.14/manifest.json`:

```sh
/tmp/pandoc-3.14/bin/pandoc -f jats -t json ordinary.xml
/tmp/pandoc-3.14/bin/pandoc -f bits -t json bits-book.xml
/tmp/pandoc-3.14/bin/pandoc -f jats -t json media.xml
```

Pandoc accepts `bits` as an alias/profile for the JATS reader, and these commands produce the expected full Pandoc JSON documents. The matching cases in `compat/3.14/cases/` exercise both accepted reader names with the ordinary article, book, and media fixtures.

Pandoc 3.14 `-f jats -t json media.xml` retains the local image reference as `station.gif` and the data URI as its original URL; the pinned `media.expected.json` therefore verifies that the reader preserves both target strings exactly in ordinary JSON. Its JSON result contains no media bag or content digest. The Folioforge reader additionally resolves allowed local and data-URI graphics through the bounded `ConversionContext` into the document's SHA-256 media store while leaving the AST target strings unchanged. The generated local GIF and data URI contain the same 34 bytes, so the media store deduplicates them to digest `1e85ec81b9800b4c443d39caca0d0926089a3ac201120db1ceb45b93789480b8`. Missing or denied local files and remote references remain unchanged in the AST and do not add media; remote references are never fetched. With `--extract-media=/tmp/jats-extract-test-fixture` (run from this fixture directory), Pandoc rewrites image targets, which is outside ordinary JSON behavior. The candidate intentionally does not resolve named entities defined in DTDs; see the JATS reader documentation in source for that compatibility and safety boundary. `tab-options.xml` pins default, width-2/8, literal-preserve and explicit-false behavior for `preformat` content, including Unicode, against the same Pandoc 3.14 binary.
