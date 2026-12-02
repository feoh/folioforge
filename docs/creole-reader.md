# Creole reader

`creole` is an input format (`crates/folio-formats/src/creole/`). It reproduces Pandoc 3.14's `creole` reader. The pinned evidence is in `compat/3.14/conformance-cases.json` (the `creole-reader-*` cases) and `crates/folio-formats/tests/compat/creole/reader/`.

## Layout

- `mod.rs` holds the `Reader` implementation and input normalisation. Like the reference command line, it strips a leading BOM, deletes every carriage return, expands tabs to four-column stops, and makes sure the input ends in a newline.
- `dialect.rs` implements the block and inline rules. It is a backtracking port of the reference grammar. It keeps the difference between "failed without consuming input" and "failed after consuming input", so recovery and hard errors happen in the same places as in the reference. Results that do not depend on the caller (inlines, list items, paragraph-end look-ahead) are memoised by position. The line look-ahead is evaluated from the last line back to the first, so long lists don't recurse deeply.
- `uri.rs` handles bare-URI recognition and target escaping. A URI is recognised only for the 268 schemes the pinned reference accepts, matched case-insensitively. Each scheme was checked against the reference executable. The visible label keeps the source spelling. Only the target is percent-escaped (whitespace and ``<>|"{}[]^` ``). `[[target|label]]` targets are never escaped.
- `inlines.rs` reproduces the reference builder's merge rules: adjacent `Str`s fuse, adjacent `Emph`/`Strong` lists concatenate, and spaces and breaks collapse. It also provides the trim rule (leading and trailing `Space`/`SoftBreak` are removed; `LineBreak` is kept).

## Supported constructs

Headings `=`…`======` (the text is kept as a single `Str`), paragraphs, `**bold**` and `//italic//` (an unclosed one runs to the end of the paragraph), `\\` forced breaks, `*` and `#` lists with nesting (including the reference's level-switching rules), `|`/`|=` tables (padded to the widest row, always with one head row), `{{{ }}}` blocks and inline code, `----` rules, `[[links]]`, `{{images|alt}}`, images used as link labels, bare URIs, `~` escapes, and `<<<placeholders>>>` (dropped, as in the reference).

Hard errors match the reference's exit status, message and position:

- an inline `{{{` with no close on the same line gives `unexpected '\n'`;
- a list that starts with a content-free item gives `unexpected ()`.

## Extensions

The reference lists only `east_asian_line_breaks`, off by default. That pass only removes `SoftBreak`, and this reader never emits one, so the reader accepts `+east_asian_line_breaks` and `-east_asian_line_breaks` and returns the same document either way. `tests/creole_reader.rs` compares both settings with pinned reference output. Any other extension name is rejected.

## Per-feature differential results

`cargo run -p xtask -- compat reader creole` passes all 11 cases: empty, minimal, italics, links, escapes, nested, empty-item-absorbed, empty-item-error, unterminated-nowiki, independent (ordinary), and east-asian-default. During development an unpinned random differential fuzz of about 9,000 generated documents showed identical JSON and exit status.

## Known limitations

- **Error positions after look-ahead.** When a content-free list item is followed directly by a sublist line, the reference reports the error at the furthest position its look-ahead reached (for example `(line 2, column 2): unexpected '*'`). Folioforge reports the item's own position with `unexpected ()`. The exit status and the presence of an `unexpected …` message still agree.
- **Encoding.** Input that is not UTF-8 is rejected. The reference instead falls back to Latin-1 and warns.
- **Nesting limit.** More than 64 nested emphasis attempts or list levels is rejected with an error, so the stack cannot be exhausted. The reference has no such limit.
- **Unicode word characters in bare URIs.** These use Rust's alphanumeric classification. It can differ from the reference's for a few combining marks.
- No media is embedded: images are references only, so the `MediaStore` stays empty, as in the reference JSON.
