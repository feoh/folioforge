# CSL JSON reader fixtures

Every `*.csljson` file here was written by hand for Folioforge and is released as CC0-1.0. The records, people, organizations, DOIs, ISBNs and URLs are fictional (DOIs use the `10.5555`/`10.0000` test prefixes, URLs use `example.org`). Nothing is copied from Pandoc's test suite, the CSL schema repository, Zotero exports or any other bibliography. Each `NAME.expected.json` is the exact `-f csljson -t json` stdout of the checksum-pinned Pandoc 3.14 reference (`compat/3.14/manifest.json`, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`) for `NAME.csljson`. `east-asian-extension-on.expected.json` was produced with `-f csljson+east_asian_line_breaks`.

Probe command, run from this directory:

```sh
pandoc -f csljson -t json NAME.csljson > NAME.expected.json
```

| Fixture | What it probes | Reference outcome |
| --- | --- | --- |
| `two-references.csljson` | Two items: typed personal names, a `literal` organization author, an `issued` date-parts range, and a non-ASCII title (French, Danish, Polish, polytonic Greek) | Exact match. The range becomes `2017-09-01/2018-02-28`. The title is `MetaInlines`, and its non-ASCII text and the spaced `:` are kept unchanged |
| `empty-list.csljson` | `[]` | `references: []` plus the `nocite` `[@*]` citation |
| `minimal.csljson` | One item with only `id` | `type` defaults to `""` |
| `duplicate-id.csljson` | Two items that share an `id`, and an item with a repeated JSON key | Both duplicate items are kept in order. For a repeated JSON key the first value wins |
| `items-wrapper.csljson` | Top-level object with an `items` array and an extra `schema` key | Items are read and the other keys are ignored |
| `empty.csljson` | Empty file | Exit 64, `Unexpected end-of-input, expecting JSON value` |
| `truncated.csljson` | File that stops mid-object | Exit 64, `Unexpected end-of-input, expecting , or }` |
| `malformed-shape.csljson` | Object without `items` (items under `references`) | Exit 64, `Error in $: key "items" not found` |
| `item-not-object.csljson` | A string where an item belongs | Exit 64, `Error in $[1]: parsing Map failed, expected Object, but encountered String` |
| `type-error.csljson` | A Boolean `title` | Exit 64, `Error in $[0]: expected String or Number, but encountered Boolean` |
| `rich-text.csljson` | `<i>`, `<b>`, `<u>`, `<sub>`, `<sup>`, `<sc>`, small-caps / `nocase` / `nodecor` spans, straight and curly quotes, apostrophes, French narrow spaces, unclosed tags, unsupported spans, uppercase tags, line breaks and tabs | Exact match, including literal fallback for unclosed or unknown markup and merging of adjacent identical emphasis |
| `dates.csljson` | Date-parts (numeric and string parts, ranges, open ranges), `circa`, `literal`, negative and five-digit years, year 0, EDTF raw strings (ranges, times, `~`, `y`-prefixed years), legacy raw strings (month names, seasons, `m/d/y`, hyphen ranges), unparseable raw strings, and the `raw` > `literal` > `date-parts` precedence | Exact match |
| `names.csljson` | Particles, suffix, `comma-suffix`/`static-ordering` given as Boolean, string and number, apostrophes in name parts, `literal`, ignored keys (`parse-names`, `isInstitution`, `Given`), `null` parts, empty name, a plain-string name, an empty list, and a case-variant role key | Exact match. Name parts are not parsed: `'` becomes `’` and nothing else changes |
| `note-fields.csljson` | `name: value` lines and `{:name: value}` fields at the start of `note`, overriding JSON keys that sort before `note` and yielding to keys after it, repeated authors, a remaining note, `note:` replacement, leading prose, and a blank line that stops parsing | Exact match |
| `variables.csljson` | Case-insensitive keys (first spelling in code-point order wins), numeric values (integer, `2e0`, negative), plain-string variables (DOI/ISBN/PMCID/URL), rich-text variables with spaces, the `journalAbbreviation`/`shortTitle` aliases, unknown string/number variables kept, unknown object/list/bool/null variables dropped, a numeric `id`/`type`, and an empty item | Exact match |
| `whitespace.csljson` | UTF-8 byte-order mark, CRLF line endings, a lone CR and a raw tab inside a string, and an escaped `\t` | The BOM and every CR are removed, and the raw tab expands to the next four-column stop before JSON parsing. The escaped tab is a JSON tab, so it becomes `Space` |
| `east-asian.csljson` | CJK and Hangul text across line breaks, next to emphasis and next to Latin text, with `east_asian_line_breaks` off (the default) and on | Off: `SoftBreak` is kept. On: a break between two wide characters is dropped and the break next to Latin text stays |
| `ordinary.csljson` | An ordinary seven-item reading list for a stream-ecology project: a journal article, a book, a chapter, an organizational report, a thesis with a `PMID` note field, software, and a blog post | Exact match |

The error cases use `empty-list.expected.json` only as a placeholder `json_document`, because the runner needs a path. No output is compared when the exit status is non-zero. Folioforge exits 64 for those cases and its stderr contains the reference's message.

`string-names.csljson` is Folioforge-authored: names given as plain strings, whose lowercase words at the start become a particle, quoted name parts, and dates with unspecified digits.
