# Jira reader fixtures

Every `*.jira` file here is independently authored for Folioforge (CC0-1.0); none is copied or adapted from Pandoc, `jira-wiki-markup`, Atlassian documentation or any test corpus. Each `NAME.expected.json` is the exact `pandoc -f jira -t json NAME.jira` output of the checksum-pinned Pandoc 3.14 binary named in `compat/3.14/manifest.json`, run from this directory. `east-asian.on.expected.json` is the same for `-f jira+east_asian_line_breaks`. The reader never invokes Pandoc; the files are compared by `tests/jira_reader.rs` and by `xtask compat reader jira` (cases `jira-reader-*` in `compat/3.14/cases/`).

| Fixture | Probe | Expected outcome |
| --- | --- | --- |
| `h2-heading.jira` | isolated `h2.` heading with emphasis | `Header 2` with empty attributes |
| `code-block.jira` | `{code:lang\|key=value}`, bare `{code}`, `{noformat}` | language class (default `java`), ordered parameters as attributes, literal markup inside |
| `labeled-link.jira` | labeled, `mailto:`, attachment, user, anchor, unlabeled and bare links | targets never derived from labels; `attachment`/`user-account` classes |
| `table-header.jira` | `\|\|` header row, body rows, short row | `TableHead` row, rows padded with empty cells to the widest row |
| `link-adjacent-markup.jira` | `*`, `_`, `{{`, `\[` and punctuation touching links | reference rules for when adjacent delimiters are markup or literal text |
| `empty-list-item.jira` | empty `*` and `#` items | reference loss rule: an empty bullet item splits the list and becomes a literal `*` paragraph; an empty `#` line continues the previous item |
| `nested.jira` | heading, nested ordered/bullet lists holding code and a table, `{quote}` and titled `{panel}` | nesting preserved as in the reference |
| `incident-ticket.jira` | ordinary real-world issue description (see below) | full tree |
| `minimal.jira` / `empty.jira` | one paragraph / zero bytes | one `Para` / no blocks |
| `truncated.jira` | `{code:bash}` without a closing tag at end of input | reference recovery: the unterminated macro is read as paragraph text; exit 0 |
| `ambiguous-inline.jira` | unclosed delimiters, nested strong, dashes, relative link | literal text where the reference does not form markup |
| `east-asian.jira` | CJK lines, extension on and off | identical trees: Jira newlines are hard breaks, so `east_asian_line_breaks` has nothing to drop |
| `embedded-image.jira` | `data:` image with parameters and a remote thumbnail | images stay references in the AST; the `data:` payload is also stored in `Document.media` by SHA-256 digest |
| `tab-stop.jira` | code macro containing an indented tab; default, 2/8-column stops and preservation | code text expands to the selected columns or retains the literal tab |

`incident-ticket.jira` imitates an ordinary operations ticket (summary, reproduction steps, environment table, log excerpt, quoted analysis, proposed-fix panel, mentions, attachments and icons). Its names, URLs and identifiers are fictional (`example.test`).

Malformed input never fails or panics, matching the reference, which also recovers rather than erroring: a block that cannot be parsed ends the document at that point, as Pandoc does. `tests/jira_reader.rs` also runs hostile inputs (deep nesting, thousands of unclosed delimiters) on a 2 MiB stack.
