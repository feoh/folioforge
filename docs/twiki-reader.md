# TWiki reader

`folioforge -f twiki` reads TWiki markup into the Pandoc-compatible document model, targeting the observed behaviour of Pandoc 3.14's `twiki` reader. It is a native port of the reference grammar in `crates/folio-formats/src/twiki/`; it never invokes Pandoc.

## Layout

- `twiki/mod.rs` — the `Reader` adapter: UTF-8 decoding, input preparation as done by the reference CLI (BOM and carriage returns removed, tabs expanded to four-column stops, final newlines ensured), and extension handling.
- `twiki/dialect.rs` — the block and inline grammar. The reference is a backtracking Parsec parser whose output depends on Parsec's commit rule (an alternative runs only if the previous one failed without consuming input; only `try` rewinds). The port keeps that rule, so recoveries and hard errors match the reference.
- `twiki/autolink.rs` — bare URI and e-mail recognition (Pandoc's shared `uri`/`emailAddress` parsers, with the same scheme list and URI escaping).
- `twiki/entities.rs` — character references; `twiki/identifiers.rs` — heading identifiers; `twiki/builder.rs` — inline sequence melding identical to pandoc-types' `Inlines` monoid.

Link targets and visible labels are parsed separately: the text of `[[target]]` / `[[target][label]]` becomes the URL verbatim, while the label is parsed as inlines with links disabled. Bare URIs and e-mail addresses are percent-escaped in the target only.

## Extensions

Pandoc 3.14 lists `ascii_identifiers`, `auto_identifiers` (on), `east_asian_line_breaks`, `gfm_auto_identifiers` and `smart` for `twiki`.

| Extension | Folioforge | Evidence |
| --- | --- | --- |
| `auto_identifiers` | on by default; `-auto_identifiers` leaves identifiers empty | `identifiers.expected.json`, `identifiers-no-auto.expected.json` (`tests/twiki_reader.rs`) |
| `gfm_auto_identifiers` | GitHub-style identifiers when enabled | `identifiers-gfm.expected.json` |
| `east_asian_line_breaks` | accepted; no effect, because the reader emits no soft breaks (as in the reference) | `tests/twiki_reader.rs` |
| `smart` | `-smart` accepted (default); `+smart` is rejected as not implemented | — |
| `ascii_identifiers` | `-ascii_identifiers` accepted (default); enabling it is rejected as not implemented (it needs Unicode decomposition data) | — |

## Probes

The pinned differential cases and their expected outcomes are listed in `crates/folio-formats/tests/compat/twiki/reader/README.md`; run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader twiki \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

All twelve cases match the reference AST exactly (the malformed case matches the reference's failure; Folioforge exits 2 rather than 64, like the other readers).

## Known limitations

- Input must be UTF-8. The reference falls back to Latin-1 with a warning; Folioforge reports an error.
- Named character references cover the HTML 4 set plus common HTML5 aliases. Other HTML5 names (which the reference decodes) stay literal text.
- HTML-style elements (`<verbatim>`, `<pre>`, `<literal>`, `<blockquote>`, `<noautolink>`, `<b>`, `<strong>`, `<i>`, `<em>`, `<code>`) are recognized with a tag scanner that follows tagsoup for ordinary tags and quoted/unquoted attributes. Unusual tag syntax (for example attributes without separating white space) may be read differently.
- Nesting of blocks and inlines is limited to 512 levels (the document model's default validation depth) to protect the native stack. The reference has no limit.
- The reference grammar retries unclosed `*`/`_`/`=` delimiters and deeply nested list items exponentially often; Folioforge memoizes list and inline results (a transparent optimization), so such input stays fast where the reference may not finish.
- Only the probes above are claimed as parity; other TWiki constructs follow the ported grammar but are not separately pinned.
