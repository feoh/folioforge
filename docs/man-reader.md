# Man reader

`folio_formats::roff::ManReader` reads roff manual pages written with the man(7) macros into the Pandoc 3.14 document model. It is registered as the `man` input format (the `man` writer lives in `folio_formats::man`). The implementation is in `crates/folio-formats/src/roff/`:

- `lexer.rs` turns source text into text lines, empty lines and control lines. It expands inline escapes, `.ds` strings, `.de` macros (with `\$N` arguments) and constant `.if`/`.ie`/`.el` conditions, and tracks the current and previous font.
- `man.rs` interprets the man macros as blocks and inlines.
- `inlines.rs` builds inline sequences with the same normalization as Pandoc's builder (merging adjacent text, spaces and like emphasis) and groups font changes into `Strong`/`Emph`/`Code` spans the way the reference does.
- `glyphs.rs` and `compose.rs` hold the named-glyph table and the NFC composition used by composite glyphs.

Reading never opens `.so` include files, runs programs, or touches the network, and it evaluates no troff request other than the definitions and constant conditions listed above. Every other request is skipped, as the reference skips it.

## Supported input

| Area | Behavior |
| --- | --- |
| Title | `.TH title section date footer header` becomes the `title`, `section`, `date`, `footer` and `header` metadata (`MetaInlines`), in that order. Missing arguments are left out; a trailing `\"` comment adds an empty value, as in the reference. |
| Sections | `.SH`/`.SS` become level 1/2 headers. With no arguments the heading text is the next text line. |
| Identifiers | `auto_identifiers` (on by default) gives headers Pandoc's default identifiers, made unique across the document (`options`, `options-1`, …). `-f man-auto_identifiers` turns it off. |
| Paragraphs | Text lines are joined with `Space`. `.PP`, `.P`, `.LP`, `.HP`, empty lines and unknown requests end a paragraph. `.br` is a `LineBreak`. `.sp` acts as an empty line. |
| Fonts | `\fB`, `\fI`, `\fR`, `\fP`, `\f(XX`, `\f[...]` (B, I, C letters combine), and fonts whose name comes from a string (`\f\*[name]`). Fonts reset at each line. The macros `.B`, `.I`, `.BI`, `.IB`, `.BR`, `.RB`, `.IR` and `.RI` are supported; `.B` and `.I` without arguments apply to the next text line. `.SM` and `.SB` are skipped with their arguments, as in the reference. |
| Lists | `.TP` (with `.TQ` extra terms), `.IP` with bullet (`\(bu`, `*`, `-`, `+`), ordered (decimal, `#`, letters, roman numerals, `@` example markers, with `.`, `)` or `(…)` delimiters) or tag markers. A bare `.IP`, `.RS`/`.RE`, no-fill blocks and later paragraphs continue an item. |
| Indents | `.RS`/`.RE` become `BlockQuote`; a bare `.IP` paragraph becomes a block quote. |
| Code | `.nf`/`.fi` and `.EX`/`.EE` become `CodeBlock`s with formatting removed and blank lines kept. |
| Links | `.UR`/`.UE` and `.MT`/`.ME` (with a `mailto:` prefix); text after the closing macro follows the link. |
| Synopsis | `.SY`, `.OP` and `.YS`. |
| Escapes | `\-` and `-` are both U+002D; `\(hy`, `\(mi`, `\(en`, `\(em` and the other groff glyph names map to their code points; `\[uXXXX]`; composite glyphs such as `\[e aa]`; `\e`, `\\`, `\&`, `\%`, `\c`, `\~`, `\ `, `\0`, `\|`, `\^`, comments (`\"`, `\#`, `.\"`), and the ignored motion, size and register escapes. Unknown glyph names become U+FFFD. |
| Encoding | UTF-8, with a Latin-1 fallback for input that is not valid UTF-8. A byte-order mark and carriage returns are dropped. |

`east_asian_line_breaks` is accepted but changes nothing: the man reader never produces `SoftBreak`, so the extension has nothing to act on (pinned by a test against the reference's output with `+east_asian_line_breaks`).

## Errors and recovery

Where the reference reports a parse error, Folioforge reports one at the same line and column: an unterminated `.de` (`unexpected end of input`), an unterminated `\{` group, a malformed `\f[`, `\(` or `\[` escape, a condition with no expression, and a stray `\}` inside a macro body. The CLI exits with status 2 (Pandoc uses 64). A stray `\}` elsewhere ends the document, as in the reference. Unclosed `.RS`, `.nf` and `.UR` blocks, stray `.RE`/`.fi`, and unknown requests are recovered the same way the reference recovers them. Nesting deeper than 200 `.RS`/list levels and macro or string expansion past one million parts are rejected with an error instead of exhausting memory or the stack.

## Evidence

The differential cases `man-reader-*` in `compat/3.14/conformance-cases.json` compare `-f man -t json` against the pinned reference; fixtures and provenance are in `crates/folio-formats/tests/compat/roff/reader/`. Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader man \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

`crates/folio-formats/tests/man_reader.rs` checks the same fixtures offline against the pinned snapshots, plus the `auto_identifiers` on/off and `east_asian_line_breaks` cases, the malformed inputs, inputs that must not panic, and the `.so` case.

During development the reader was also compared with the reference on about 3,000 manual pages installed on the development machine (excluding `.so` redirect stubs). Every page without a `tbl` table produced identical JSON. These pages are third-party material, so they are not committed and are not part of the pinned evidence.

## Limitations

- `tbl` tables (`.TS`/`.TE`) are rejected with an error. The reference converts them to `Table` blocks.
- `.so` includes are never read. The reference tries to load the file and warns when it cannot; Folioforge skips the request without a warning.
- Invalid UTF-8 is decoded as Latin-1 like the reference, but without its warning.
- Composite glyphs are normalized exactly for the thirteen combining marks that roff accent names denote. Other combining characters given as `uXXXX` accents are appended without NFC reordering or composition.
- Condition expressions other than the constants `1`, `n` and `t` (and their parenthesized forms) are treated as unknown, so the body is skipped, as the reference does. Registers (`.nr`, `\n`) are not evaluated.
- Media: the man reader produces no images, so the document never carries media.
