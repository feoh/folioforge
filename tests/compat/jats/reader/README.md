# JATS and BITS reader conformance fixtures

`ordinary.xml` and `bits-book.xml` were independently authored for Folioforge by the JATS-reader contributor. Both describe fictional coastal monitoring organizations and procedures; neither is copied or adapted from Pandoc, a JATS/BITS sample corpus, or other external documentation. They are licensed under this repository's Apache-2.0 OR MIT terms.

The complete `*.expected.json` outputs are captured from the checksum-pinned Pandoc 3.14 Linux x86-64 reference in `compat/3.14/manifest.json`:

```sh
/tmp/pandoc-3.14/bin/pandoc -f jats -t json ordinary.xml
/tmp/pandoc-3.14/bin/pandoc -f bits -t json bits-book.xml
```

Pandoc accepts `bits` as an alias/profile for the JATS reader, and both commands produce the expected full Pandoc JSON document. The matching cases in `compat/3.14/conformance-cases.json` exercise both accepted reader names with the ordinary article and book fixtures. The candidate intentionally does not resolve named entities defined in DTDs; see the JATS reader documentation in source for that compatibility and safety boundary.
