# MediaWiki reader

`folio_formats::mediawiki::MediaWikiReader` reads Pandoc's `mediawiki` input format into the document model natively. It is registered for input next to the existing MediaWiki writer (`folioforge -f mediawiki -t json page.mediawiki`). It never invokes Pandoc, a shell, or the network.

## Structure

- `src/mediawiki/reader.rs` is the registry adapter. It handles UTF-8 decoding, extension overrides, and source normalization: it drops a BOM and carriage returns, expands tabs to four-column stops, and appends a blank line, as the reference does. It also maps parse failures to `Error at (line L, column C): ...`, and it runs the parser on a dedicated thread with a fixed stack.
- `src/mediawiki/dialect.rs` holds the block and inline rules. The parser follows the backtracking order of the Pandoc 3.14 reader. Each rule restores its position and shared state (external-link counter, categories, header identifiers, behavior switches) when it fails. List items, table cells and caption text are collected as raw text first, then parsed by a sub-parser whose first line is not in column one. That is how markers anchored to column one (headings, `*`/`#`, tables, preformatted text) apply only on later lines.
- `src/mediawiki/inlines.rs` reproduces the pandoc-types builder behavior the output depends on: `Str`/`Space` merging, trimming, `stringify` for titles, and `encode` for preformatted code runs.
- `src/mediawiki/table.rs` builds wikitables. It derives column specs from the first row (alignment and `width` percentages scaled by the table width), converts cell attributes, clips and pads spans, and turns single-paragraph cells into `Plain` when every cell qualifies.
- `src/mediawiki/lexicon.rs` holds the fixed vocabularies, which were probed from the oracle: block-level tags, raw inline tags, behavior switches, image namespaces and options, URI schemes, and named entities.

Link target parsing is separate from the visible label. The page name is normalized on its own: whitespace runs and repeated or trailing `_` collapse to single underscores. The label is parsed as inline content, then extended by an alphabetic link trail. The link title is the label's `stringify`.

## Extensions

| Extension | Default | Behavior | Evidence |
| --- | --- | --- | --- |
| `auto_identifiers` | on | Pandoc-style header identifiers with `_` separators and `_N` duplicate suffixes; `section` for empty text | `headings.expected.json`, `headings-no-identifiers.expected.json` |
| `gfm_auto_identifiers` | off | GitHub-style identifiers (`-` separators, `-N` duplicate suffixes) | `headings-gfm-identifiers.expected.json` |

Pandoc also lists `ascii_identifiers`, `east_asian_line_breaks` and `smart` for this reader. Folioforge does not implement them, and requesting any of them is an error (`unsupported extension`). It does not silently ignore them.

## Behavior covered by pinned probes

All `mediawiki-reader-*` cases in `compat/3.14/cases/` match the oracle's full JSON AST, metadata included. The fixtures and their provenance are described in `crates/folio-formats/tests/compat/mediawiki/reader/README.md`.

| Feature | Probe | Result |
| --- | --- | --- |
| Mixed list prefixes, nesting, empty items, `;term: def`, `::` | `mixed-lists` | match |
| Piped and plain internal links, link trails, namespaces, categories, literal markup next to links, external and bare links, inline image | `piped-links` | match |
| Block, inline, nested and multi-line templates, `{{{params}}}` | `templates` | match |
| Wikitable caption, header and row markers, `||`/`!!`, attributes, spans, widths | `wikitable-rows` | match |
| Combined nested document | `nested` | match |
| Headings and identifier extensions on/off | `headings` (×3) | match |
| Ordinary real-world page, including `__TOC__` metadata | `ordinary` | match |
| Empty and minimal input | `empty`, `minimal` | match |
| Unclosed link, bold, template, ref and bracket (literal recovery) | `unclosed-markup` | match |
| Truncated wikitable | `truncated-table` | both fail with `unexpected end of input` (Pandoc exit 64, Folioforge exit 2) |

The probe set only pins behavior. While developing, the reader was also compared against the oracle on about 400 hand-written edge cases and several thousand randomly generated documents. Those cover emphasis-run disambiguation, HTML tag classes, `<ref>`/`<nowiki>`/`<pre>`/`<code>`/`<math>`, preformatted lines, definition terms, cell-start rules, stray closing tags, and URI trailing punctuation. Differences found that way were fixed, apart from the limitations below.

## Limitations

- Named character references cover HTML 4 and common HTML5 names, including the pinned `&check;` bare-URI case. Other rarer HTML5 names may stay literal where Pandoc decodes them.
- URI schemes are a fixed subset of the IANA registry (the common ones plus every scheme the probes use). A bare `scheme:` that Pandoc accepts but the subset does not list stays plain text.
- Every wikitable nested in a cell is parsed twice, as Pandoc parses it. That doubles side effects the same way (external-link numbers, duplicate header identifiers), but the work grows exponentially with nesting depth. In local measurements Pandoc 3.14 took about 16 s for 18 nested tables and did not finish 20 within 20 s. Folioforge has a work budget proportional to input size; once it is used up, parsing stops with `markup is too complex to parse`.
- Markup nested deeper than the conversion's depth quota (512 by default) fails with `markup is nested more than 512 levels deep` instead of overflowing the stack. Pandoc accepts some such inputs, for example 2,000 nested `<sup>` elements.
- Failed inline rule attempts are memoized, so unclosed nested constructs (`[[a|[[a|…`, `{{a|{{a|…`, `<sup><sup>…`) parse in polynomial time. Pandoc did not finish on 50 levels of these within 30 s, so its output on them is unknown.
- Error messages match Pandoc's position and wording on the probed failures: truncated tables, stray `</ref>`/`</nowiki>`/`</hask>`, and malformed table attributes. Other failure messages may give a different column or use the generic `unexpected …` wording.
- Images are references only. `[[File:…]]` produces an `Image` (or a `Figure` when it is alone in a paragraph), and nothing is loaded into the media store.
