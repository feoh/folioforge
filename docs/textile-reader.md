# Textile reader

`textile` is registered for input and output. The reader lives in `crates/folio-formats/src/textile/` and does not invoke Pandoc or any other process. It follows the structure of Pandoc 3.14's Textile reader so that ambiguous input resolves the same way:

1. **Normalization.** Carriage returns are removed, tabs are expanded to spaces (tab stop 4, as Pandoc does before running any text reader), and two newlines are appended.
2. **First pass.** `fnN.` note bodies and `[name]url` link definitions are collected and replaced by the same number of blank lines, so line numbers in error messages still match the source.
3. **Second pass.** Backtracking block and inline parsers run in Pandoc's order: code blocks (`bc.`, `bc..`, `pre.`, `<pre>`), headings, block quotes, horizontal rules, `###.` comments, lists (bullet, ordered, definition), raw HTML block tags, tables, explicit `p.` paragraphs, then plain paragraphs. Inline parsing covers words and acronyms (`ABC(def)`), spaces, line breaks, `@code@` and `<tt>`, `==…==` and `<notextile>` escapes, `* ** _ __ + - ^ ~ ?? %` markup with attributes and the `[…]` grouped form, raw HTML tags, notes, links (bracketed, `"$"` and reference forms), images and image links, `(c)`/`(r)`/`(tm)`, character references, and smart punctuation.

`src/textile/entities.rs` holds the WHATWG named character references. `src/textile/ascii.rs` (ASCII folding for `ascii_identifiers`) and `src/textile/category.rs` (Haskell-style `isAlpha`/`isAlphaNum`) are generated from Python's `unicodedata` tables; their headers describe how.

## Extensions

| Extension | Default | Status |
| --- | --- | --- |
| `smart` | on | implemented, on/off tested |
| `old_dashes` | on | implemented, on/off tested |
| `auto_identifiers` | on | implemented, on/off tested |
| `gfm_auto_identifiers` | off | implemented, on/off tested |
| `ascii_identifiers` | off | implemented, on/off tested |
| `east_asian_line_breaks` | off | accepted. It has no effect because Textile line ends are `LineBreak`, and the on/off cases confirm Pandoc's output is the same |
| `raw_tex` | off | **rejected** with `the raw_tex extension is not implemented for the textile reader` |

Overrides apply in the order given, and unknown extension names are rejected.

## Evidence

The fixtures, oracle provenance, and per-feature results are in `crates/folio-formats/tests/compat/textile/reader/README.md`. Run the pinned differential cases with:

```sh
cargo run --locked --offline -p xtask -- compat reader textile \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo test --locked --offline -p folio-formats --test textile_reader
```

During development, more than 8,000 hand-written and randomly generated inputs were also compared with the pinned Pandoc 3.14 binary in default and non-default extension states, with no remaining differences. That harness is not checked in. The checked-in cases are the regression contract.

## Errors and robustness

- An opening `<tt>` with no closing tag before the end of the paragraph is a hard error in Pandoc 3.14 (exit 64, `unexpected '\n'`). Folioforge reports `parse error at line L, column C: unexpected end of paragraph inside the <tt> opened here`, and the CLI exits 64.
- Input that is not valid UTF-8 is rejected.
- Pandoc never terminates on a note that references itself (`fn1. see [1]`). Folioforge limits note expansion to 8 levels and leaves the deeper reference as literal text.
- Pandoc's backtracking is exponential on lines with many unclosed, nested delimiters. For example, three repetitions of `*a _b +c -d ^e ~f %g "h ` already take Pandoc more than 50 seconds. Folioforge remembers failed inline attempts per position, which keeps the same results in polynomial time. Inline nesting stops at 256 levels.

## Known limitations

- **`raw_tex`.** Pandoc hands raw TeX recognition to its LaTeX reader. Whether a command becomes a `RawBlock` or a `RawInline`, and how many arguments it takes, depends on per-command signatures in that reader. For example, `\foo{a}` alone on a line is a block, `\emph{x}` is inline, `\AA{x}` takes no argument, and `\href` takes two. Matching this needs the LaTeX reader's command tables, so `+raw_tex` is rejected instead of being approximated.
- **Unicode version.** Rust's character tables (and the generated tables) follow Unicode 16. Pandoc 3.14's GHC runtime uses older tables, so characters first assigned in Unicode 16 (for example U+0897, U+1C89 and U+1C8A) count as letters in Folioforge identifiers but not in Pandoc's. This affects only identifiers generated from those characters.
- **Source positions.** The reader does not yet record `Document.source_spans`.
