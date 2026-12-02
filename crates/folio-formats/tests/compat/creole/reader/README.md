# Creole reader fixtures

Every `*.creole` file here was written by hand for Folioforge and is released as CC0-1.0. None is copied or adapted from the WikiCreole specification, Pandoc's test suite, or any other corpus. Each `NAME.expected.json` file is the exact `-f creole -t json` output of the checksum-pinned Pandoc 3.14 reference for `NAME.creole`. `east-asian-extension-on.expected.json` was produced with `-f creole+east_asian_line_breaks`.

| Fixture | What it probes | Reference outcome |
| --- | --- | --- |
| `empty.creole` | Empty input | `blocks: []` |
| `minimal.creole` | One plain paragraph | One `Para` |
| `italics.creole` | Closed and unclosed `//` italics on their own, plus adjacent spans | An unclosed span runs to the paragraph end. Adjacent spans merge into one `Emph` whose two `Str`s stay separate |
| `links.creole` | `[[target\|label]]`, `[[target]]`, a bare URI with balanced parentheses and trailing punctuation, an image used as a link label | Targets are kept verbatim and stay separate from the labels. The final `.` falls outside the bare URI |
| `escapes.creole` | `~` before markup, before a bracket link and before a URI. A lone `~` and `~~` | Escaped markup and escaped URIs become literal `Str`s |
| `nested.creole` | All of the above combined: italic and link inside bold, literal markup next to a link, a list three levels deep, a bare `*` marker line, ordered children, forced breaks | The bare `*` line is folded into the previous item's text |
| `empty-item-absorbed.creole` | A content-free `*` marker before a blank line | Folded into the previous item |
| `empty-item-error.creole` | A list that starts with a content-free item | Exit 64, `Error at (line 3, column 2): unexpected ()` |
| `unterminated-nowiki.creole` | Truncated inline `{{{` | Exit 64, `Error at (line 1, column 18): unexpected '\n'` |
| `east-asian.creole` | CJK text across a line break, with `east_asian_line_breaks` off (the default) and on | The same document both ways: the reader produces `Space`, never `SoftBreak` |
| `ordinary.creole` | An ordinary community-garden wiki page: headings, ordered and nested lists, a header-row table, inline and block nowiki, a horizontal rule, an image, wiki links, `mailto:` and `https:` autolinks, a forced break | Exact match |

The two error cases use `empty.expected.json` only as a placeholder `json_document`, because the runner needs a path. No output is compared when the exit status is non-zero.
