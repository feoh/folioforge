# AsciiDoc writer conformance probe

`independent-probe.json` is an independently authored Pandoc 1.23.1.2 JSON AST fixture created specifically for Folioforge (CC0-1.0, authored by Folioforge contributors, 2026-11-30). It is not a Folioforge-reader round trip and contains no copied Pandoc/AsciiDoc sample. It covers source-language code-block attributes, AsciiDoc-sensitive literal characters, a heading identifier and internal cross-reference, a substitution-sensitive code span, a table, and a footnote. The footnote is included as a potentially lossy construct, not a claim of adapter support.

Reference files were obtained from the checksum-pinned official Pandoc 3.14 Linux amd64 executable at `/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc`, verified with `--version` as `pandoc 3.14`. Reproduce each exact writer comparison from the repository root with:

```sh
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoc < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoc_legacy < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoctor < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
```

The stdout outputs are `asciidoc.expected`, `asciidoc_legacy.expected`, and `asciidoctor.expected` respectively. `asciidoctor` prints a deprecation warning to stderr and otherwise matches modern `asciidoc`. The code-span feature demonstrates the observed modern/legacy difference: modern writers protect brackets inside monospace content with `++` passthrough delimiters; legacy does not. The reference executable is test infrastructure only and is never invoked by normal Folioforge conversions.
