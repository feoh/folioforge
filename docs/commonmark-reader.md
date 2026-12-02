# CommonMark-family readers

`commonmark`, `commonmark_x` and `gfm` input is read by a native CommonMark parser in `crates/folio-formats/src/common/` (`blocks.rs`, `inlines.rs`, `scan.rs`, `yaml.rs`, `reader.rs`). It follows the CommonMark 0.31 two-phase algorithm: block structure first (containers, leaves, lazy continuation, list tightness, link reference definitions), then inline parsing with the delimiter-run and bracket algorithms. It does not reuse the Pandoc-Markdown reader in `markdown.rs`, whose block rules differ from CommonMark. No Pandoc process, shell or network access is involved.

Each profile starts from the extension defaults recorded for its name in `compat/3.14/manifest.json`; ordered `+ext`/`-ext` overrides are then applied. Every extension Pandoc lists for these readers is accepted for disabling. Enabling an extension that is not implemented (see below) is an error rather than a silent no-op.

## Behavior matched against Pandoc 3.14

- Core CommonMark: ATX/setext headings, thematic breaks, indented and fenced code (info string → first class), HTML blocks (all seven start conditions), block quotes, bullet/ordered lists with tight/loose detection, link reference definitions, backslash escapes, HTML5 named and numeric entities, code spans, emphasis/strong (rule of 3, intraword `_`), inline and reference links/images, autolinks, raw inline HTML, soft and hard breaks. Input preparation mirrors Pandoc: CR is dropped and tabs are expanded to 4-column stops before parsing; an unclosed fence or HTML block keeps a trailing newline.
- `raw_html`: Pandoc 3.14's CommonMark reader always parses raw HTML; disabling it does not change the AST, and Folioforge matches that.
- `pipe_tables` (GFM rules: one-line header, delimiter row with matching cell count, `\|` as a literal pipe even inside code), `task_lists` (☒/☐ prefix, task and non-task items split into separate lists as Pandoc does), `strikeout`, `subscript`, `superscript`, `autolink_bare_uris` (GFM extended `www.`/`http(s)://`/`ftp://`/email autolinks with trailing-punctuation trimming), `footnotes`, `tex_math_dollars`, `tex_math_gfm` (``$`…`$`` and ```` ```math ```` blocks), `smart` (quotes, dashes, ellipses), `alerts` (`> [!NOTE]` etc. → `Div` with a title `Div`), `gfm_auto_identifiers` (GitHub-style IDs; emoji spell their alias), `emoji` (1,913 gemoji aliases, exactly those Pandoc 3.14 recognizes), and `yaml_metadata_block` (a YAML subset: block/flow mappings and sequences, plain/quoted scalars, literal/folded block scalars; strings are parsed as CommonMark, multi-line ones as blocks).
- Embedded `data:` images are decoded into the document media store through the shared Markdown media helper, so writers that package media see the same bytes.
- Malformed input never panics. A truncated link stays literal text; malformed YAML front matter is an error (exit 2 vs. Pandoc's 64, with the same `unterminated flow sequence` message) where `yaml_metadata_block` is on, and ordinary text for `commonmark`.

## Limitations

- Not implemented (default-on for `commonmark_x`): `attributes`, `bracketed_spans`, `definition_lists`, `fancy_lists`, `fenced_divs`, `implicit_header_references`, `raw_attribute`. Not implemented for any profile: `ascii_identifiers`, `east_asian_line_breaks`, `hard_line_breaks`, `implicit_figures`, `rebase_relative_paths`, `sourcepos`, `wikilinks_title_after_pipe`, `wikilinks_title_before_pipe`. `commonmark_x` documents that use these constructs read them as ordinary CommonMark.
- Block nesting deeper than 512 and inline wrapper nesting deeper than 512 are rejected with a `nesting limit` error; Pandoc accepts such input. This bounds stack use.
- Unicode punctuation for emphasis flanking is approximated (non-alphanumeric, non-space, non-control) instead of using general-category tables.
- YAML anchors, aliases and tags are rejected rather than resolved.

## Evidence

Pinned differential cases live in `crates/folio-formats/tests/compat/common/reader/` (see its README) and are registered in `compat/3.14/conformance-cases.json`; `crates/folio-formats/tests/commonmark_reader.rs` runs the same snapshots plus extension-override, media, nesting and performance checks. Run `cargo run --locked --offline -p xtask -- compat reader <name> --pandoc … --archive …` for each of `commonmark`, `commonmark_x` and `gfm`.
