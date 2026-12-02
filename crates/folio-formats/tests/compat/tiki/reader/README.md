# TikiWiki reader probes

Every `*.tiki` file here was written for Folioforge and is released under CC0-1.0; none is copied or adapted from TikiWiki, Pandoc, or another test corpus. Each `<name>.expected.json` is the unmodified `pandoc -f tikiwiki -t json <name>.tiki` output of the official Pandoc 3.14 binary from the checksum-pinned archive in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). `extensions.<extension>.expected.json` files are the same command with `-f tikiwiki+<extension>` (or `-f tikiwiki-auto_identifiers` for `no_auto_identifiers`).

The cases are pinned in `compat/3.14/conformance-cases.json` (run with `xtask compat reader tikiwiki`) and in `crates/folio-formats/tests/tikiwiki_reader.rs`.

| Fixture | What it isolates | Expected outcome |
| --- | --- | --- |
| `empty.tiki` | zero-byte input | no blocks, empty metadata |
| `minimal.tiki` | one line of text | one `Para` |
| `headings.tiki` | `!`…`!!!!!!` headings, no space after the bangs, a seven-bang line, a repeated title, an empty heading, inline markup and punctuation in titles | `Header` levels 1–6 with Pandoc identifiers (`-1` for the repeat, `section` for the empty heading); seven bangs stay a paragraph |
| `wiki-links.tiki` | `((Page))`, `((Page\|label))`, `((Page\|#anchor\|label))`, `[url\|label]`, bare `[url]`, a query URL, formatted labels, `__bold__` and `''emph''` directly before a link, `[[`, `~np~`, an empty label | link targets keep the raw URL plus anchor, labels are parsed as inlines; markup glued to a following `[`/`((` stays literal; `[[…]`, no-parse text and an empty label stay text |
| `numbered-lists.tiki` | `#`/`##`/`###` nesting, a `++` continuation, an empty `#` item, a two-level jump | nested `OrderedList`s; the empty item is `[]`; the jump becomes a directly nested list |
| `table-delimiters.tiki` | `\|\|` row separators, newline row separators, a short row, inline markup in cells, a link split by a cell pipe, an unterminated table | `Table` with an empty header row sized to the first row, short rows padded with empty cells; the unterminated table is a paragraph |
| `nested-document.tiki` | headings, links, mixed `#`/`*` nesting with an empty item, a one-line table, a definition list, a rule and a `{CODE(colors=…)}` block together | the combined AST, including the reference's merging of adjacent lists into the preceding item |
| `truncated.tiki` | unclosed strong, external link, wiki link, `{CODE()}`, table, emphasis and code, plus a continuation line | no error: every unterminated construct is read back as literal text |
| `invalid-escape.tiki` | `~1114112~`, a decimal escape past U+10FFFF | Pandoc aborts (`Prelude.chr: bad argument: 1114112`, exit 1); Folioforge reports a reader error containing the same `bad argument` text (exit 2) |
| `extensions.tiki` | accented, repeated, numeric-leading, Devanagari and link/code headings; CJK and Latin soft breaks inside `{SUP()}`/`{SUB()}` | default identifiers plus the four extension variants |
| `ordinary.tiki` | an ordinary volunteer-onboarding wiki page | headings, paragraphs, numbered and bullet lists, a contact table, a definition list, a code macro, an image reference, no-parse text, `%%%` line break and links |

`ordinary.tiki` is the independently authored real-world fixture: a plausible co-op volunteer page written from scratch for this project, using the TikiWiki syntax an editor would type by hand. Its image is a reference only (`images/cooler-latch.jpg` is not shipped); like Pandoc, the reader records the source, title and attributes and stores no media.
