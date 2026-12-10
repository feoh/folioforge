# XML AST reader fixture provenance

`ordinary.xml` is an independently authored Folioforge fixture (CC0-1.0), not copied or adapted from Pandoc or another corpus. Its complete expected output was captured without editing from the checksum-pinned Pandoc 3.14 binary:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=xml --to=json crates/folio-formats/tests/compat/xmlast/reader/ordinary.xml
```

The captured stdout is `ordinary.expected.json`. `xtask compat reader xml` compares the reader's JSON output with the same pinned Pandoc command.
