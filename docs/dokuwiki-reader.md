# DokuWiki reader

`folioforge -f dokuwiki` reads DokuWiki page markup into the pandoc-types
1.23.1.2 document model, targeting the observed behaviour of the Pandoc 3.14
`dokuwiki` reader. The implementation lives in
`crates/folio-formats/src/dokuwiki/` (the writer stays in `dokuwiki.rs`) and
never invokes Pandoc, a shell or the network.

## Structure

| Module | Responsibility |
| --- | --- |
| `reader.rs` | `Reader` entry point, input normalisation (BOM, CR, tab stops of 4, final newline), extension resolution, memoisation, heading identifiers and the East Asian line-break pass |
| `blocks.rs` | Block rules in reference precedence: horizontal rule, heading, list, indented code, quote, `<code>`/`<file>`, `<HTML>`/`<PHP>`, table, paragraph |
| `inlines.rs` | Inline rules in reference order, including smart punctuation |
| `links.rs` | Link/media target parsing kept separate from visible labels: namespace normalisation, relative `.`/`..` paths, interwiki shortcuts, media alignment/size/query parameters |
| `builder.rs` | pandoc-types `Inlines` concatenation (adjacent `Str`/space/emphasis melding), `text`, `stringify`, `trimInlines` |
| `uri.rs`, `entities.rs` | Bare URI, `<e-mail>` and character-reference scanners |

The parser reproduces the reference's backtracking semantics (for example, a
`many1Till` body may not be empty, a nested `>` commits a quote, and a failed
first table cell aborts the document). Constructs are memoised per position
and quote context, so unmatched openers are not rescanned.

`entities.rs` (2,125 HTML named character references) and the 268 URI schemes
in `uri.rs` were checked by giving the pinned reference candidate names. The
names came from the HTML standard and, for the schemes, from the IANA registry
and Pandoc's own list as the author, an AI agent, remembered them. For
the origin of the reader itself see "Code based on Pandoc and related projects"
in `LICENSES.md`.

## Extensions

Defaults match `pandoc --list-extensions=dokuwiki`: only `smart` is enabled.

| Extension | Status | Evidence |
| --- | --- | --- |
| `smart` (on by default) | implemented: ASCII `'`/`"` quotes, apostrophes, `--`, `---`, `...` | `dokuwiki-reader-smart-punctuation`, `dokuwiki-reader-no-smart` |
| `auto_identifiers` | implemented | `dokuwiki-reader-auto-identifiers`, `dokuwiki-reader-heading-identifiers-default` |
| `gfm_auto_identifiers` | implemented (only effective with `auto_identifiers`, as in the reference) | `dokuwiki-reader-gfm-auto-identifiers`; `extension_overrides_match_pinned_reference` checks it alone is a no-op |
| `east_asian_line_breaks` | implemented as a post-read pass (after identifiers) | `dokuwiki-reader-east-asian-line-breaks`, `dokuwiki-reader-east-asian-breaks-default` |
| `raw_html` | accepted; no effect, as in the reference | `dokuwiki-reader-raw-html-extension` |
| `ascii_identifiers`, `tex_math_dollars` | implemented, off by default | `dokuwiki-reader-extensions-*` |

## Differential evidence

Every case is pinned in `compat/3.14/cases/` with the oracle's
complete `-t json` output beside its fixture in
`crates/folio-formats/tests/compat/dokuwiki/reader/`, and is also compared
in-process by `crates/folio-formats/tests/dokuwiki_reader.rs`. DokuWiki has no
metadata block and the reader embeds no media (images are references), so the
reference and candidate both produce empty `meta` and no media store entries.

```sh
cargo run --locked --offline -p xtask -- compat reader dokuwiki --pandoc PANDOC --archive TAR
cargo run --locked --offline -p xtask -- compat reader dokuwiki-smart --pandoc PANDOC --archive TAR
cargo run --locked --offline -p xtask -- compat reader dokuwiki+auto_identifiers --pandoc PANDOC --archive TAR
cargo run --locked --offline -p xtask -- compat reader dokuwiki+auto_identifiers+gfm_auto_identifiers --pandoc PANDOC --archive TAR
cargo run --locked --offline -p xtask -- compat reader dokuwiki+east_asian_line_breaks --pandoc PANDOC --archive TAR
cargo run --locked --offline -p xtask -- compat reader dokuwiki+raw_html --pandoc PANDOC --archive TAR
```

| Feature | Case | Result |
| --- | --- | --- |
| Empty / minimal input | `dokuwiki-reader-empty`, `dokuwiki-reader-minimal` | exact |
| Namespace, relative, root, anchor, interwiki and external links | `dokuwiki-reader-namespace-links` | exact |
| Indented, nested and mixed lists (incl. the three-space indent rule) | `dokuwiki-reader-indented-lists` | exact |
| Header vs body table cells, `^` row headers in the body, column alignment from first-row padding, short rows | `dokuwiki-reader-table-cells` | exact |
| `<nowiki>` and `%%` literals | `dokuwiki-reader-nowiki` | exact |
| Literal markup adjacent to links; labels are not parsed as markup | `dokuwiki-reader-link-adjacent-markup` | exact |
| Empty list items (`Plain [Space]`; a bare `  * ` ends the list) | `dokuwiki-reader-empty-list-item` | exact |
| Combined nested document | `dokuwiki-reader-nested-document` | exact |
| Unterminated markup recovers as literal text | `dokuwiki-reader-unterminated-markup` | exact |
| Truncated table row: reference aborts (exit 64); candidate reports the same position and exits 64 | `dokuwiki-reader-truncated-table` | matching error |
| Independent real-world page | `dokuwiki-reader-independent` | exact |
| `<HTML>`/`<PHP>` blocks, `<html>`/`<php>` inlines | `dokuwiki-reader-raw-blocks` | exact |

During development a further ~100 hand-written probes and several thousand
randomly generated token soups were compared against the oracle; the only
remaining divergence found is listed below.

## Known limitations

- A bare URI containing the exact sequence `%%//%%` followed by more URI
  characters (e.g. `http://x.org/p%%//%%b`) is a link here but plain text in
  the reference; the cause in the reference was not identified.
- Recursive constructs (inline markup, quotes, lists) are bounded at 128
  levels to protect the stack. Deeper input is read as literal text and,
  because results are memoised, can differ from the reference (which has no
  bound, and is exponential on some such inputs).
- Character classes follow Rust's Unicode tables where Pandoc uses GHC's
  (`isAlphaNum`, `isSpace`) and `unicode-width` where Pandoc uses doclayout's
  character widths; rare code points may classify differently.
- Typographic (curly) quotes are not treated as smart-quote delimiters,
  matching the probed reference behaviour.
