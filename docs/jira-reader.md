# Jira reader

`folioforge -f jira` reads Jira wiki markup into the Pandoc-compatible document model. It is a native Rust implementation in `crates/folio-formats/src/jira/` and never invokes Pandoc, a shell or the network.

## Layout

- `jira/dialect.rs` — the Jira syntax tree and block rules (headings, rules, lists, tables, `bq.`, `{quote}`, `{code}`, `{noformat}`, `{panel}`, `{color}` blocks, paragraphs).
- `jira/inline.rs` — inline rules (styled text and `{*}`-style forced markup, `{{monospace}}`, `??citations??`, links, bare URLs, images, anchors, icons, entities, escapes, line breaks, dashes).
- `jira/entities.rs`, `jira/entity_table.rs` — character references (the HTML5 named-reference list restricted to letter-only names, plus decimal references).
- `jira/reader.rs` — the `Reader` adapter and conversion from the Jira tree to `Document`.
- `jira/mod.rs` — module root and the existing Jira writer.

Link targets are parsed separately from visible labels: a label never becomes a target, unlabeled links show their written target, and `mailto:`, attachment (`^file`), user (`~name`), anchor (`#name`), `|smart-link` and `|smart-card` forms are distinguished by attributes exactly as in Pandoc. Nested lists are preserved with Pandoc's structure, including its loss rule for empty bullet items (the item becomes a literal `*` paragraph that splits the list).

Like Pandoc, the reader never fails on malformed markup. Unclosed delimiters stay literal text, an unterminated `{code}` is read as paragraph text, and a block that cannot be parsed ends the document at that point. Only input that is not UTF-8 is rejected (see limitations).

## Metadata, media and options

Jira markup has no document metadata, so `meta` is always empty, as in Pandoc. Images remain references (`Image` with `title=` as the title, `thumbnail` as a class and other parameters as attributes). An image whose source is a `data:` URI is additionally decoded into `Document.media` under the conversion quotas and recorded in `media_references` by SHA-256 digest, using the same helper as the Markdown readers; the JSON output is unaffected.

The only extension Pandoc 3.14 lists for `jira` is `east_asian_line_breaks` (off by default). It is accepted in both states and has no effect, because Jira newlines inside paragraphs are hard `LineBreak`s rather than `SoftBreak`s; `tests/jira_reader.rs` pins both states against the reference. CLI and direct-reader `tab_stop` options expand tabs before parsing (the default is four columns); `preserve_tabs` keeps literal tabs, including inside code macros. Pinned cases cover 2- and 8-column expansion and preservation. Input and normalized source are bounded to 128 MiB. Unknown extensions are rejected. `.jira` files are not inferred from their suffix, matching Pandoc.

## Differential results

All 18 `jira-reader-*` cases in `compat/3.14/cases/` pass `cargo run -p xtask -- compat reader jira` with full JSON-tree comparison:

| Feature | Case(s) | Result |
| --- | --- | --- |
| `h2.` headings (and `h1.`–`h6.`) | `h2-heading`, `nested`, `incident-ticket` | match |
| `{code}` with language, default `java`, parameters; `{noformat}` | `code-block`, `nested`, `incident-ticket` | match |
| labeled / mail / attachment / user / anchor / unlabeled / bare links | `labeled-link`, `nested` | match |
| `\|\|` table headers, body rows, short-row padding, cell markup | `table-header`, `nested`, `incident-ticket` | match |
| literal markup adjacent to links, escaped brackets | `link-adjacent-markup` | match |
| empty list items (reference loss rule) | `empty-list-item` | match |
| nested lists with code, tables, quotes and panels | `nested`, `incident-ticket` | match |
| `{color}` spans and blocks, `{panel}` titles/attributes, `bq.`, `{quote}`, rules, icons, entities | `incident-ticket`, `nested` | match |
| empty and minimal input | `empty`, `minimal` | match |
| truncated `{code}` recovery, ambiguous/unclosed inline markup | `truncated`, `ambiguous-inline` | match |
| `east_asian_line_breaks` default (off); on/off in Rust tests | `east-asian` | match |
| tab expansion at widths 2/4/8 and literal preservation | `tab-stop` | match |
| image parameters and `data:` media | `embedded-image` | match (plus media digest test) |

Beyond the pinned cases, development compared the reader with the reference on 488 hand-written snippets, 30,000 randomly generated token soups and 4,000 randomly generated line-structured documents, with no remaining differences. Those corpora are not checked in.

## Limitations

- Nesting 256 or more constructs deep (lists, quotes, panels, styled text, links) is read differently from Pandoc so that hostile input stays within a 2 MiB stack and polynomial time: past the limit the deeper construct is read as text, and inline parse results are reused across depths. For example, a list item with 255 markers matches Pandoc; one with 256 does not. Such input still converts without error.
- Input that is not valid UTF-8 is an error. Pandoc's CLI instead falls back to Latin-1 with a warning; that fallback is a CLI-wide behavior not implemented for any Folioforge reader.
- Pandoc's source positions are not reproduced. Carriage returns are removed during source normalization, matching the CLI's text-input handling.
