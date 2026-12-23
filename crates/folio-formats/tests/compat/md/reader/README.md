# Markdown reader compatibility fixtures

This directory also carries the pinned fixtures for the shared document passes: `heading-ids.md` repeats one heading text three times so the collision allocator must hand out the base identifier plus its `-1`/`-2` suffixed forms, and mixes a non-ASCII heading, apostrophe/parenthesis punctuation and digits-and-symbols text (including a leading-digits heading, whose identifier drops everything before the first letter the way Pandoc 3.14 does) to pin slug generation. `toc-nested-sections.md` nests sections four levels deep and then skips from level one straight to level four, so the shared ID assignment is pinned for nested and skipped levels together. Their adjacent `*-markdown.json` files are the same pinned-Pandoc 3.14 reference ASTs as the profile outcomes below. The standalone HTML table-of-contents projection is covered by unit tests in `tests/html_writer.rs`. A differential `--toc` case has not yet been added: Pandoc's default standalone template differs substantially, including a bundled stylesheet. An independently authored shared template or another precise comparison should be investigated without copying Pandoc's assets.

`release-checklist.md` is an independently authored synthetic operations checklist, written for this repository. It is not copied from third-party content. It combines ordinary prose with YAML metadata, a pipe table nested in a list, a citation, a footnote, a fenced Div, raw HTML, and an embedded data-URI image to expose the reader-profile differences without relying on a permissive shared profile.

The adjacent `release-checklist-<format>.json` files are reference outcomes captured with the official Pandoc 3.14 Linux amd64 executable from the archive pinned in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). Each was produced with `-f <format> -t json`. The source, all five outcomes, and the pinned-reference runner are checked in so the comparisons are reproducible. `malformed-yaml.md` is a deliberate truncated-flow-sequence probe: Pandoc 3.14 reports a parse error (exit 64); Folioforge returns its CLI's generic error exit (2) and the same diagnostic class. The runner compares both exit expectations and the shared diagnostic text.

`smart-quotes.md` pins smart punctuation in heading text and prose, including contractions, unmatched double quotes, nested pairs, escapes, literal code, and the difference between abbreviations with nonbreaking spaces and ordinary sentence endings. Its adjacent JSON files were captured with `-f markdown -t json` (default smart punctuation) and `-f markdown-smart -t json` (disabled).

`fence-markers.md` distinguishes backtick and tilde fences with `markdown_phpextra` and `markdown_phpextra+backtick_code_blocks`. Its adjacent JSON files pin whether the backtick sample is inline or block code while the tilde sample remains a code block in both modes.

`setext-priority.md` pins Pandoc's interpretation when a setext underline follows a line with an ATX or quote marker. Blank-separated rules still form separate blocks. `tab-indentation.md` covers a tabbed list continuation, indented code content containing a literal tab, and tabs that do or do not create code indentation at widths 2/4/8. Its default, width-2, width-8, preserve, and explicit-false snapshots come from the checksum-pinned Pandoc 3.14 executable and are registered as reader cases. The direct-reader test also checks a UTF-8 BOM, CRLF, and a non-ASCII column boundary.

## Recorded profile results

| Reader | YAML metadata | Nested pipe table | Citation | Footnote | Fenced Div | Raw HTML | Data-URI media |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `markdown` | yes | yes | yes | yes | yes | yes | embedded and hashed |
| `markdown_strict` | no | no | no | no | no | yes | embedded and hashed |
| `markdown_mmd` | no | yes | no | yes | no | yes | embedded and hashed |
| `markdown_phpextra` | no | yes | no | yes | no | yes | embedded and hashed |
| `markdown_github` | no | yes | no | yes | no | yes | embedded and hashed |

All five rows are full JSON-tree comparisons in `markdown_profiles.rs` and through the `xtask` reader route. The test also checks that the embedded image is retained in `Document.media` with a matching `media_reference`; JSON tree comparison itself intentionally only covers the Pandoc interchange AST. Markdown's default-profile extension on/off cases live in `tests/markdown_reference.rs` (`block_extension_on_off_matrix_matches_pandoc_3_14`, `inline_extension_on_off_matrix_matches_pandoc_3_14`, and `block_extension_full_trees_match_pandoc_3_14`). Together, the full-tree fixtures cover both states for all 50 extension names accepted by the reader; extensions enabled by a variant's defaults but not implemented are listed below.

## Known reference limitations

The enabled defaults below are present in Pandoc 3.14's signed inventory but are not yet implemented by this reader: `markdown`: `implicit_header_references`, `latex_macros`, `raw_attribute`; `markdown_github`: `alerts`, `autolink_bare_uris`, `emoji`, `gfm_auto_identifiers`; `markdown_mmd`: `implicit_header_references`, `markdown_attribute`, `mmd_header_identifiers`, `mmd_link_attributes`, `mmd_title_block`, `raw_attribute`, `short_subsuperscripts`, `spaced_reference_links`; `markdown_phpextra`: `abbreviations`, `markdown_attribute`, `spaced_reference_links`; `markdown_strict`: `spaced_reference_links`. Extension overrides for unimplemented features are rejected rather than silently accepted. The default profile still mirrors the inventory, so these syntax differences remain known non-parity limitations and should get focused reference cases before claiming compatibility. In particular, deprecated `markdown_github` is its own profile and is not an alias for `gfm`.

## Probe documents

`probe-*.md` are original Folioforge documents that combine nesting, alignment,
spans, escapes, empty constructs and unclosed delimiters. The matching
`probe-*-FORMAT.json` trees were generated with the pinned Pandoc 3.14
executable (`pandoc -f FORMAT -t json`). The `markdown` trees are also the
inputs of the `*-writer-probe-*` cases, whose expected text is produced by the
pinned executable when the cases run.

`definition-boundaries.md`, `list-numbers.md`, `tex-arguments.md`, `wikilink-images.md`, `literate-headings.md` and `loose-definitions.md` were written for Folioforge. Their expected JSON is the output of the pinned Pandoc 3.14 with the extensions that the case names. They cover where a definition ends, numbers of example and automatic lists, the arguments of TeX commands, and images as wikilinks.
