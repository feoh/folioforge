# MediaWiki reader fixtures and reference probes

Every `.mediawiki` file here was written for Folioforge by the MediaWiki-reader contributor (CC0-1.0). The places, organisations and people in them are invented, and none of the text comes from Wikipedia, another wiki, or the Pandoc test corpus. Each `NAME.expected.json` is the unmodified stdout of the checksum-pinned Pandoc 3.14 executable (`compat/3.14/manifest.json`), recorded with:

```sh
pandoc -f mediawiki -t json NAME.mediawiki > NAME.expected.json
pandoc -f mediawiki-auto_identifiers -t json headings.mediawiki > headings-no-identifiers.expected.json
pandoc -f mediawiki+gfm_auto_identifiers -t json headings.mediawiki > headings-gfm-identifiers.expected.json
```

The differential cases in `compat/3.14/cases/` (`mediawiki-reader-*`) compare the full AST, including metadata. `tests/mediawiki_reader.rs` checks the same snapshots in-process, together with the extension on/off variants.

| Fixture | What it isolates | Expected outcome |
| --- | --- | --- |
| `mixed-lists` | `*`, `#`, `:` and `;` prefixes mixed at several depths, empty `*` and `#` items, inline `;term: def`, `::` indentation | Nested `BulletList`/`OrderedList`/`DefinitionList`; empty items are `[]` |
| `piped-links` | Piped and unpiped internal links, link trails, `[[Help:X\|]]` namespace hiding, literal bold/italic markup and `<nowiki>` next to links, page-name whitespace and underscore collapsing, bracketed/bare external links with an entity in the URL, an inline image, a category | Targets are underscore-escaped page names and labels stay inline content; categories move to a trailing paragraph |
| `templates` | Block and inline templates, nested templates, `{{{param}}}`, templates that are not recognised (`{{ space}}`, `{{#if:}}`), a multi-line template inside a list item | `RawBlock`/`RawInline` `mediawiki`; unrecognised ones stay literal text |
| `wikitable-rows` | `{|`, `|+`, `!`/`!!`, `|-` with attributes, `||`, `colspan`/`rowspan`/`align`, percentage widths | `Table` with column widths, a header row, spans and cell attributes |
| `nested` | The constructs above combined: a heading, a template, a list holding a ref and a nested ordered/definition list, a wikitable with a list in one cell, and a definition list with nested indentation | Exact AST match |
| `headings` | Levels 1–6, duplicate and empty headings, non-ASCII headings, emphasis in a heading | Pandoc identifiers (`_` separators, `_1` suffixes, `section`); GFM and disabled variants |
| `ordinary` | Ordinary real-world shape: an infobox, prose with refs, `__TOC__`, sections, lists, a definition list, an hours table, external/mailto links, `<references />`, categories | Exact AST match, including `toc: true` metadata |
| `minimal` / `empty` | One line of text / zero bytes | One `Para` / no blocks |
| `unclosed-markup` | An unclosed link, unclosed bold, an unterminated template and `<ref>`, an unclosed external-link bracket | Pandoc recovers each one as literal text (exit 0) |
| `truncated-table` | A wikitable that ends before `|}` | Pandoc exits 64 with `unexpected end of input`; Folioforge exits 64 with the same diagnostic text, and it never panics |
| `bare-uri-html5-entity` | A bare URL containing `&check;` | The full AST has the named entity decoded to `✓` in both the link label and target |

The reader has no media of its own: `[[File:...]]` becomes an `Image` reference (or a `Figure` when it stands alone in a paragraph), and nothing is embedded in the media store.
