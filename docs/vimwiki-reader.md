# Vimwiki reader

Folioforge's `vimwiki` adapter is input-only. It parses vimwiki markup into the shared document model natively in `crates/folio-formats/src/vimwiki/`; it never invokes Pandoc, a shell, or the network. Pandoc 3.14 has no vimwiki writer, so none is registered.

## Layout

- `mod.rs`: the `Reader` implementation, extension resolution, input normalization, metadata assembly, and the `east_asian_line_breaks` pass.
- `dialect.rs`: block and inline rules. It is a backtracking recursive-descent parser that follows the rule order and recovery behavior of Pandoc's vimwiki reader. Each rule restores the cursor and its undo-logged metadata/identifier state when it fails. Where Pandoc depends on a terminator that consumes input and then fails (a partial `]]` or `~~`), the parser aborts the enclosing rule the same way.
- `inlines.rs`: pandoc-types builder semantics: junction melding when inline runs are concatenated, `trimInlines`, and `stringify`.
- `uri.rs`: link-target classification and escaping, kept apart from visible labels. It contains the strict `isURI` check with Pandoc's known-scheme table (used to decide whether a `[[…]]` target is external or a wiki link), the bare-URI and e-mail parsers for running text, `escapeURI`, and entity decoding for bare URIs.

## Behavior matched

- **Input preparation.** UTF-8 input is read as-is. Invalid UTF-8 falls back to Latin-1, as Pandoc does. A BOM and all CR characters are removed, tabs are expanded to a tab stop of 4, and a final newline is added.
- **Metadata.** `%title` and `%date` placeholders become `MetaInlines`, and the first placeholder for each key wins. `%nohtml` and `%template` are dropped. A placeholder or `%%` comment in the middle of a paragraph acts as a space.
- **Headers.** One to six `=` characters with a matching close. The identifier is the stringified header text, and duplicate identifiers are kept verbatim. Empty headers get generated identifiers (`section`, `section-1`, …) while `auto_identifiers` is on. An indented header gets the `justcenter` class.
- **Lists.** `*`, `-`, `#`, decimal `.`/`)`, roman, and letter markers. Nesting and kind come from indentation and the first marker at each level (ordered lists always use `(1, DefaultStyle, DefaultDelim)`). An item's continuation lines, nested `{{{`/`{{$`/table blocks, and empty items are supported. Task markers `[ ] [.] [o] [O] [X] [-]` become empty spans with class `done0`–`done4` or `rejected`. Pandoc recurses once per sibling item; Folioforge runs that recursion on a heap stack, so long flat lists cannot overflow the native stack.
- **Blocks.** `{{{` preformatted blocks (an optional syntax class plus `id`/`class`/`key="value"` attributes); `{{$` display math, with `%env%` tags mapped to `aligned`/`gathered` or kept; tables, with an optional `|---|` header separator and an indented table wrapped in a `center` Div; definition lists; four-space block quotes; `----` rules; paragraphs.
- **Inlines.** `*strong*` (preceded by Pandoc's empty identifier span), `_emph_`, `~~strikeout~~`, `` `code` ``, `$math$`, `^sup^`, `,,sub,,`, `:tag:` spans, `TODO:` spans, bare URIs and e-mail addresses, `[[target|label]]` links (`local:` → `file:`, `diary:` → `diary/`, `wikilink` class unless the target is a known-scheme URI), and `{{image|alt|attrs}}` images.
- **Malformed input.** Unterminated or ambiguous constructs fall back to literal text, matching Pandoc's recovery. No input produced an error or warning from the reference in the probes or in differential fuzzing.

## Extensions

Pandoc 3.14 accepts four extensions for `vimwiki` input. All four are registered, and overrides are applied in order.

| Extension | Default | Folioforge evidence |
| --- | --- | --- |
| `auto_identifiers` | on | Off case: `empty-heading.wiki` against the `vimwiki-auto_identifiers` snapshot. On case: the `heading-ids` conformance case. Both checked in `vimwiki_reader.rs`. |
| `east_asian_line_breaks` | off | On case: `east-asian.wiki` against the `vimwiki+east_asian_line_breaks` snapshot. Off case: the default read keeps the soft break. Both checked in `vimwiki_reader.rs`. |
| `ascii_identifiers` | off | Accepted. Pandoc's output is unchanged because this reader never transliterates identifiers (`identifier-extensions` case, every on/off combination). |
| `gfm_auto_identifiers` | off | Accepted. Output is unchanged for the same reason (same fixture and test). |

The `xtask compat reader vimwiki` route always passes `--from=vimwiki`. The two extension-variant snapshots therefore run as registry-level tests instead of runner cases.

## Media

Images are references only. Targets are kept verbatim (apart from rewriting `local:` to `file:`), and the reader neither reads nor embeds files. The document's `MediaStore` therefore stays empty, which matches Pandoc's JSON output for this reader (there are no media hashes to compare).

## Evidence

- Thirteen pinned differential cases, `vimwiki-reader-*` in `compat/3.14/conformance-cases.json`, with fixtures and provenance in `crates/folio-formats/tests/compat/vimwiki/reader/README.md`.
- `crates/folio-formats/tests/vimwiki_reader.rs`: the same snapshots in-process, the extension on/off cases, input normalization, the first-placeholder-wins rule, a 5,000-item list, a rejected pathological nesting, and a no-panic sweep over truncated prefixes of the fixtures.
- During development, about 7,000 generated and hand-written inputs were compared with the reference and all matched. The generators and their corpus are not checked in.

## Known limitations

- **Nesting limit.** Rule nesting is capped at 400 levels. For example, about 200 directly nested `[[a|[[a|…` links make Folioforge fail with a `nesting exceeds the limit` error, while Pandoc still produces output. This is a deliberate resource bound, not parity.
- **Entity decoding in bare URIs and e-mail addresses.** Numeric references and the names `amp`, `lt`, `gt`, `quot`, `apos`, `nbsp` (plus upper-case `AMP`, `LT`, `GT`, `QUOT`) are decoded. Pandoc consults the full HTML5 entity table, so other named entities inside a bare URL (for example `&lang;`) stay literal in Folioforge.
- **Wide-character table.** `east_asian_line_breaks` uses a built-in table of East Asian wide and fullwidth ranges. Code points whose width classification differs from Pandoc's `doclayout` table may break differently.
