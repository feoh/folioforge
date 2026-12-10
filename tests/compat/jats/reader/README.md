# JATS and BITS reader conformance fixtures

`ordinary.xml`, `bits-book.xml`, and `media.xml` were independently authored for Folioforge by the JATS-reader contributor. The article and book describe fictional coastal monitoring organizations and procedures; the media example uses a newly generated one-pixel GIF. None is copied or adapted from Pandoc, a JATS/BITS sample corpus, or other external documentation. They are licensed under this repository's Apache-2.0 OR MIT terms.

The complete `*.expected.json` outputs are captured from the checksum-pinned Pandoc 3.14 Linux x86-64 reference in `compat/3.14/manifest.json`:

```sh
/tmp/pandoc-3.14/bin/pandoc -f jats -t json ordinary.xml
/tmp/pandoc-3.14/bin/pandoc -f bits -t json bits-book.xml
/tmp/pandoc-3.14/bin/pandoc -f jats -t json media.xml
```

Pandoc accepts `bits` as an alias/profile for the JATS reader, and these commands produce the expected full Pandoc JSON documents. The matching cases in `compat/3.14/conformance-cases.json` exercise both accepted reader names with the ordinary article, book, and media fixtures.

Pandoc 3.14 `-f jats -t json media.xml` retains the local image reference as `station.gif` and the data URI as its original URL; the JSON result contains no media bag or content digest. With `--extract-media=/tmp/jats-extract-test-fixture` (run from this fixture directory), Pandoc rewrites the local target to `/tmp/jats-extract-test-fixture/station.gif` and the data URI to `/tmp/jats-extract-test-fixture/dba80835d31175bdcf0bcad1abafefb06d86e304.gif`. This option is outside the reader's ordinary JSON output path, so the candidate preserves targets without reading or embedding bytes. No media digest parity is established by these probes.

The candidate intentionally does not resolve named entities defined in DTDs; see the JATS reader documentation in source for that compatibility and safety boundary.
