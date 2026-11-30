# Native-format writer candidate

`folio_formats::native::NativeWriter` is an intentionally unregistered experiment: it is not advertised by the CLI or the live format registry. It writes only an evidenced subset of Pandoc's `native` syntax: an empty document, `Para`/`Plain` with `Str`, `Space`, `Emph`, `Strong`, and `Code` with modeled `Attr`, `Header` with an `Attr`, `BlockQuote`, a simple `BulletList`, `CodeBlock`, and `HorizontalRule`. It rejects unsupported constructors, unsafe/unverified string characters, long nested forms, and any constructor that needs internal line wrapping.

Fixtures under `crates/folio-formats/tests/compat/native/writer/` are independently authored synthetic probes released under CC0-1.0. Their `.expected` files were captured with the checksum-pinned Pandoc 3.14 binary (`pandoc -f json -t native`); the archive SHA-256 is `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`, matching `compat/3.14/manifest.json`. The short probe establishes inline comma spacing. `nested-inline-probe.json` verifies nested emphasis and a code constructor carrying an identifier `Attr`. The Unicode/control probe pins a narrow slice of Haskell string escaping. The wrapped probe establishes the root block-list layout: at the observed width the opening bracket shares the first item's line, subsequent commas begin new lines, and the closing bracket is on its own line. The candidate caps root and nested one-line forms at the observed 60-column ribbon; when the root list exceeds it, it only breaks the list if every item fits the verified one-line form.

The independently authored `unicode-control-probe.json` verifies Haskell-style decimal escapes for non-ASCII text, `\\&` disambiguation before following digits, and named control escapes (`\\SOH`), byte-for-byte against Pandoc 3.14. The subset still does not claim complete Haskell `Show` escaping or Pandoc's general pretty-printer behavior. In particular, wrapping inside an individual constructor and wrapped bullet-list item collections are rejected rather than approximated. Probe regeneration (from the repository root, with the verified oracle at the path used in this environment):

```sh
/tmp/pandoc314/pandoc-3.14/bin/pandoc -f json -t native \
  crates/folio-formats/tests/compat/native/writer/wrapped-probe.json
```
