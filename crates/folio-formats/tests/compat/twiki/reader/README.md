# TWiki reader fixtures and reference probes

Every `.twiki` file here was written for Folioforge by the TWiki-reader contributor; none is copied or adapted from TWiki.org, the Pandoc test suite, or another wiki corpus. Fixture text, people and addresses are fictional; the files are CC0-1.0.

Each `NAME.expected.json` is the exact stdout of the checksum-pinned Pandoc 3.14 Linux x86-64 reference (`compat/3.14/manifest.json`, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`), captured with:

```sh
pandoc -f twiki -t json NAME.twiki
```

`identifiers-no-auto.expected.json` and `identifiers-gfm.expected.json` were captured from `identifiers.twiki` with `-f twiki-auto_identifiers` and `-f twiki+gfm_auto_identifiers`. The differential runner (`compat reader twiki`) re-runs the reference for the cases in `compat/3.14/conformance-cases.json`; `tests/twiki_reader.rs` compares all snapshots, including the extension variants, offline.

| Fixture | Probe | Reference outcome |
| --- | --- | --- |
| `empty.twiki` | zero-byte input | empty document |
| `minimal.twiki` | one line | one `Para` |
| `headings.twiki` | `---+` … `---++++++`, `!!` unnumbered, inline markup, macros, a duplicate title, an empty heading, seven pluses | levels 1–6 with unique identifiers (`release-overview-1`, `section`); `!!` adds class `unnumbered`; seven pluses stay paragraph text; a line directly after a heading joins the heading text (reference behaviour) |
| `wikiwords.twiki` | WikiWords, non-WikiWords, `Web.Topic`, suffix punctuation, `!`/`<nop>` escapes, `<noautolink>` | `wikilink`-classed links only for upper/lower/upper runs; escapes and `<noautolink>` content stay `Str` |
| `links.twiki` | `[[target]]`, `[[target][label]]`, spaced targets, formatted labels, anchors/macros in targets, literal `=code=` adjacent to a link on both sides, wrapped links, bare URIs and e-mail addresses, escaped URIs, unclosed brackets | targets are kept verbatim (no escaping) and separate from labels; label WikiWords are not relinked; `=code=[[…]]` swallows the link into code while `[[…]]=code=` keeps both; bare URIs drop trailing punctuation and percent-escape `{}|`; unclosed brackets stay text |
| `indentation.twiki` | three-space bullet/ordered/definition lists, continuation lines, mixed nesting, an empty list item | nested lists as in source; an ordered marker of another style continues the previous item's text; the empty item makes the reference fall back to a paragraph for the item before it (reference loss rule) |
| `verbatim.twiki` | `<verbatim>` with markup, tab and blank line, attributes, `<pre>`, `<literal>` with and without `format`, `<code>`, `=…=`, `==…==`, `<b>`, a comment | `CodeBlock` with literal content (tabs expanded to four columns), `RawBlock "html"`/`"latex"`, inline `Code`, comment dropped |
| `nested.twiki` | heading, paragraph, nested bullet/ordered lists with links and literal markup next to a link, an empty list item, a blockquote with heading/verbatim, an aligned table with a header row, line continuation and `%BR%`, a definition list | as in source, with the empty-item paragraph fallback and the header-row cell alignment (`AlignLeft`/`AlignCenter`/`AlignRight`) taken from the padding |
| `truncated.twiki` | source cut mid-element, no final newline: unclosed `*`, `[[`, `[[x][`, `<verbatim>` | recovers: markers stay text and the open `<verbatim>` runs to the end of input |
| `malformed.twiki` | `<b>` element spanning a blank line | reference exits 64 with `unexpected …`; Folioforge exits 2 with an `unexpected input` diagnostic and never panics |
| `ordinary.twiki` | a realistic booking-policy topic: `%META%`/`%TOC%` macros, `!!` title, ordered list with nested bullets, an instrument table, verbatim command, bare URL and e-mail, definition list, comment, signature line | complete AST match |
| `identifiers.twiki` | identifier generation from code, punctuation, non-ASCII text, `%BR%`, digits-only and punctuation-led titles | Pandoc, disabled and GFM identifier styles all match |

Known gaps beyond these probes are listed in `docs/twiki-reader.md`.
