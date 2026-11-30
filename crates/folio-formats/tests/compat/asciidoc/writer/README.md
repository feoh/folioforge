# AsciiDoc writer conformance probe

`independent-probe.json` is an independently authored Pandoc 1.23.1.2 JSON AST fixture created specifically for Folioforge (CC0-1.0, authored by Folioforge contributors, 2026-11-30). It is not a Folioforge-reader round trip and contains no copied Pandoc/AsciiDoc sample. It covers source-language code-block attributes, AsciiDoc-sensitive literal characters, a heading identifier and internal cross-reference, a substitution-sensitive code span, a table, and a footnote. The footnote is included as a potentially lossy construct, not a claim of adapter support.

Reference files were obtained from the checksum-pinned official Pandoc 3.14 Linux amd64 executable at `/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc`, verified with `--version` as `pandoc 3.14`. Reproduce each exact writer comparison from the repository root with:

```sh
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoc < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoc_legacy < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc --from=json --to=asciidoctor < crates/folio-formats/tests/compat/asciidoc/writer/independent-probe.json
```

The stdout outputs are `asciidoc.expected`, `asciidoc_legacy.expected`, and `asciidoctor.expected` respectively. `asciidoctor` prints a deprecation warning to stderr and otherwise matches modern `asciidoc`. The code-span feature demonstrates the observed modern/legacy difference: modern writers protect brackets inside monospace content with `++` passthrough delimiters; legacy does not. The reference executable is test infrastructure only and is never invoked by normal Folioforge conversions.

## Typed partial-writer probe

`partial-probe.json` is a separate, independently authored CC0-1.0 probe covering only un-attributed level-2 headings, safe alphanumeric paragraph text and a code span containing square brackets. `partial-asciidoc.expected`, `partial-asciidoc_legacy.expected`, and `partial-asciidoctor.expected` record stdout from the same checksum-pinned executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The outputs establish that modern `asciidoc` and `asciidoctor` use `++[++`/`++]++` passthrough delimiters inside the monospace span while legacy writes the brackets directly. They provide evidence only for that restricted typed subset, not for tables, attributes, links, arbitrary text escaping, standalone output, or other AST constructors.
