# XML AST writer fixture provenance

`field-note.json` is an independently authored Pandoc 1.23.1.2 JSON AST for a short, ordinary field note. `field-note.xml` is captured from the checksum-pinned Pandoc 3.14 oracle with `pandoc -f json -t xml`; it covers fragment output, a header carrying an identifier/class/custom attribute, nested emphasis, and a paragraph. The oracle invocation used `/tmp/folioforge-pandoc-3.14/bin/pandoc`. The global compatibility reference archive and binary checksums are recorded in `compat/3.14/manifest.json` and `compat/3.14/conformance-cases.json`.

The fixture is independent of the XML writer implementation. This fixture does not cover the full AST constructor set; additional constructor probes remain required before claiming full writer compatibility.
