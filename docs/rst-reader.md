# reStructuredText reader

`folioforge -f rst` reads reStructuredText into the Pandoc-compatible document model, targeting the observed behaviour of Pandoc 3.14's `rst` reader. The grammar is a native port in `crates/folio-formats/src/rst/reader/`; Folioforge never invokes Pandoc or docutils. The writer in `rst.rs` shares the module.

## Layout

- `reader.rs`: the `Reader` adapter. It prepares input as the reference CLI does (UTF-8 only, byte-order mark and carriage returns removed, tabs expanded to four-column stops), handles extensions, appends the citation list, runs the resolution passes and, with `--standalone`, promotes the title/subtitle and bibliographic fields to metadata.
- `reader/blocks.rs`: Pandoc's `block` alternatives in reference order: `::` literal blocks, block quotes, field lists, target/footnote/substitution definitions, directives, anchors, comments, sections (with and without overline), transitions, line blocks, tables, option lists, bullet and enumerated lists, definition lists and paragraphs.
- `reader/inlines.rs`: inline markup, the "not right after a word" start rule, roles, references, autolinks, plus the pandoc-types `Inlines` builder whose neighbours meld only at the junction.
- `reader/directives.rs`: directive argument/option/body parsing, the supported directives and substitution definitions.
- `reader/tables.rs`: grid tables (row and column spans via corner scanning) and simple tables.
- `reader/resolve.rs`: placeholder resolution.

Like the reference, the reader resolves references after the whole document has been read. Hyperlink references, substitution references and footnote references are first read as placeholder links (`##REF##name`, `##SUBST##|name|`, `##NOTE##label`). Targets, substitution definitions and footnotes may be defined anywhere, including inside indented bodies. References and substitutions are then resolved bottom-up over the document and the citation list. Footnote placeholders are replaced last, so placeholders inside footnote bodies stay visible, as they do in Pandoc 3.14. Images keep their source URLs; embedded `data:` images are additionally resolved into the document media store and references, while relative/remote resources are never fetched.

## Extensions

Pandoc 3.14 lists `ascii_identifiers`, `auto_identifiers` (on), `east_asian_line_breaks`, `gfm_auto_identifiers`, `literate_haskell` and `smart` for `rst` input.

| Extension | Folioforge | Evidence |
| --- | --- | --- |
| `auto_identifiers` | on by default; `-auto_identifiers` leaves headings without identifiers | `rst-reader-identifiers-default`, `rst-reader-identifiers-off` |
| `gfm_auto_identifiers` | GitHub-style identifiers | `rst-reader-identifiers-gfm` |
| `ascii_identifiers` | identifiers reduced to ASCII | `rst-reader-identifiers-ascii` |
| `east_asian_line_breaks` | off by default; drops soft breaks between two wide characters | `rst-reader-east-asian-default`, `rst-reader-east-asian-on` |
| `smart` | not implemented: `+smart` is rejected with an error, `-smart` (the default) is accepted | `tests/rst_reader.rs` |
| `literate_haskell` | not implemented: `+literate_haskell` is rejected, `-literate_haskell` is accepted | `tests/rst_reader.rs` |

Any other extension is rejected, as the reference rejects it.

## Probes

The pinned differential cases and their expected outcomes are listed in `crates/folio-formats/tests/compat/rst/reader/README.md`. Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader rst \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

The extension cases run with `compat reader rst+east_asian_line_breaks`, `rst-auto_identifiers`, `rst+gfm_auto_identifiers` and `rst+ascii_identifiers`. All twenty-one cases match the reference AST exactly, metadata included. The embedded-image integration test also verifies that decoded `data:` bytes are retained in the document media store under the matching content digest; JSON itself continues to preserve the Pandoc-compatible data URI target. During development about 400 randomized token-soup inputs were also compared: none panicked and about two thirds matched the reference exactly. The rest exercise the constructs listed below.

## Known limitations

- Only the probes above are claimed as parity. Unprobed corners of the grammar follow the port but may differ, for example interpreted text followed by `_word`, unusual enumerator/marker combinations and edge cases of the bare-URI scheme list.
- Not implemented: the `include` directive (no file access), `table`, `csv-table` and `list-table`, `date`, `role` and `default-role` (custom roles), `highlight`, `title`, `meta`, `sectnum`/`contents` semantics, and doctest blocks. Unknown directives become a classed `Div` as in the reference, so directives the reference interprets but Folioforge does not will differ.
- Pandoc's warnings (unresolved references, skipped content) are not reported.
- Relative and remote images remain references and are not fetched; only embedded `data:` images are copied into the media store.
- Embedded-URI links register their label as a target only when that name is not already defined. The reference's ordering for a name defined both ways, inside a footnote, differs in a case observed during development.
- Block and inline nesting is limited to 64 levels so the native stack stays bounded. Deeper input fails with a clear error, while the reference has no fixed limit.
- Input that is not UTF-8 is rejected, while the reference falls back to Latin-1.
