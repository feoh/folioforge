# TikiWiki input

Folioforge reads TikiWiki markup natively with `--from tikiwiki` (for example `folioforge -f tikiwiki -t json page.tiki`); conversions never invoke Pandoc. The target is the observable behavior of Pandoc 3.14's `tikiwiki` reader, including its recovery from malformed markup. The reader lives in `crates/folio-formats/src/tiki/`: `dialect.rs` holds the block and inline rules, `mod.rs` the input normalization, extensions and document passes.

## Coverage

- **Blocks:** `!`–`!!!!!!` headings (more than six bangs is a paragraph), `----` rules, `||`-delimited tables (rows split by `||` or a newline, an empty header row sized to the first row, short rows padded), `*`/`#` lists with the reference's nesting and adjacent-list merging, `+` continuation lines, `;term:definition` lists, `{CODE(…)}…{CODE}` blocks (`colors=` becomes a class; `numberLines` unless `ln=0`) and paragraphs. A list or definition item with no text is an empty item.
- **Inlines:** `__strong__`, `''emphasis''`, `--strikeout--`, `===underline===`, `-+code+-`, `((Page|anchor|label))` wiki links and `[url|label]` external links (target text is kept verbatim and never re-parsed; labels are parsed as inlines, without nested links), `[[` literal brackets, `{img …}` images, `{SUP()}`/`{SUB()}` and `{TAG(tag=>sup|sub)}` scripts, `%%%` line breaks, `~np~…~/np~` no-parse text, `~NNN~` decimal character escapes, HTML character references, and Pandoc's literal `NOT SUPPORTED` text for `~hs~`, `~hc~`, `~~colored~~`, `::centered::` and `^boxed^`.
- **Delimiter rules:** emphasis-style closers must be followed by whitespace, end of input, or one of `.,!?:)|'_`; otherwise the opener is literal text. Markup that never closes is read back as literal text; there is no reader warning, matching the reference.
- **Input:** a UTF-8 byte-order mark and all carriage returns are removed and tabs expand to 4-column stops, as Pandoc does before reading.
- **Metadata and media:** TikiWiki has no metadata syntax, so `meta` is always empty. Images are references; no media is fetched or stored, so the document carries no media digests.

## Extensions

`tikiwiki` accepts exactly Pandoc's four reader extensions; any other name is rejected.

| Extension | Default | Behavior |
| --- | --- | --- |
| `auto_identifiers` | on | heading identifiers from the heading text, `-1`, `-2`… for repeats, `section` when empty |
| `gfm_auto_identifiers` | off | GitHub-style identifiers (spaces become `-`, leading digits and combining marks kept, `.` dropped) |
| `ascii_identifiers` | off | identifiers reduced to the ASCII part of each character's canonical decomposition |
| `east_asian_line_breaks` | off | drops soft breaks between two wide characters (soft breaks only arise inside `{SUP()}`/`{SUB()}` and `{TAG(tag=>sup|sub)}` macros) |

Each extension has an on/off probe in `crates/folio-formats/tests/tikiwiki_reader.rs` against Pandoc snapshots.

## Evidence

The pinned differential cases (`cargo run -p xtask -- compat reader tikiwiki …`) and their fixtures are listed in [`crates/folio-formats/tests/compat/tiki/reader/README.md`](../crates/folio-formats/tests/compat/tiki/reader/README.md). During development the reader was also compared against Pandoc 3.14 on several thousand randomly generated documents, with and without each extension, and all of them matched; those generated inputs are not kept in the repository.

## Known limitations

- **Deep nesting:** inline constructs may nest, or while backtracking attempt to nest, at most 400 levels (for example 400 unclosed `''` openers in one paragraph). Deeper input is rejected with a reader error instead of risking the stack; Pandoc reads it (exponentially slowly when the openers never close, while Folioforge memoizes inline parses and stays fast).
- **Out-of-range escapes:** `~NNN~` above U+10FFFF makes Pandoc abort (`Prelude.chr: bad argument`, exit 1). Folioforge fails with a reader error that includes the same text (exit 2). The error is raised whenever the parser reads such an escape, even inside a construct that later backtracks; Pandoc aborts only when the character reaches the output, and the two can differ only in contrived inputs.
- **Unicode tables:** identifier rules use Unicode 16.0 general categories and canonical decompositions, generated from Python's `unicodedata`. Pandoc 3.14 is built against the Unicode version of its GHC base library, so characters assigned after that version may be classified differently. East Asian width comes from the `unicode-width` crate rather than Pandoc's `doclayout`.
