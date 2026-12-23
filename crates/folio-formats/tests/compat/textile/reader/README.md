# Textile reader fixtures

All `*.textile` files here were written for Folioforge and are dedicated project test material under the repository's license. None are copied or adapted from the Textile specification, Pandoc's test suite, or another corpus.

Every `*.expected.json` file is the exact stdout of the official Pandoc 3.14 Linux amd64 executable from the archive pinned in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`, binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), run as `pandoc -f <format> -t json <fixture>` from this directory. `<format>` is `textile` unless the file name says otherwise: `extensions.minus-smart.expected.json` came from `-f textile-smart`, `extensions.plus-ascii_identifiers.expected.json` from `-f textile+ascii_identifiers`, and so on.

## Cases

| Fixture | Probe | Conformance case | Result |
| --- | --- | --- | --- |
| `attributed-heading.textile` | Class/id/style/lang/alignment attributes on `hN.`, explicit and generated identifiers with de-duplication, malformed `h4((…)).` and `h2 .` falling back to paragraphs | `textile-reader-attributed-heading` | full JSON match |
| `literal-asterisks.textile` | Asterisks that must stay literal (arithmetic, unclosed runs, closer after a space, inside words, glob patterns), `==…==` and `<notextile>` escapes, `[*…*]` grouping, `**` empty strong, `* * *` rule | `textile-reader-literal-asterisks` | full JSON match |
| `nested-list.textile` | Three-level bullet nesting, ordered list nested in a bullet item, `#3` start number, continuation line, definition lists including a multi-paragraph `:=`/`=:` definition | `textile-reader-nested-list` | full JSON match |
| `image-link.textile` | Images with alt text, `!img!:url` image links, width/height style filtering, class/id attributes, alignment markers, `[name]url` reference keys for links and image links | `textile-reader-image-link` | full JSON match |
| `escaped-table.textile` | Table caption with attributes, header row, `&#124;` and other entities inside cells, `==` and `<notextile>` escapes in cells, trailing backslashes, column alignment, and an `@a\|b@` code span that the cell splitter deliberately breaks | `textile-reader-escaped-table` | full JSON match |
| `empty.textile` | Zero-byte input | `textile-reader-empty` | full JSON match |
| `minimal.textile` | One short paragraph | `textile-reader-minimal` | full JSON match |
| `truncated.textile` | Unclosed strong, a link with no URL, an image missing `!`, a table row missing its final pipe (joined to the next row as one four-cell row), a reference to a missing note (left as text), and an unterminated `bc..` block (runs to the end of input). Pandoc recovers from all of these without an error | `textile-reader-truncated-recovery` | full JSON match |
| `unclosed-tt.textile` | `<tt>` with no closing tag before the paragraph ends | `textile-reader-unclosed-tt` | Pandoc exits 64 with `unexpected '\n'`; Folioforge exits 64 with `parse error at line 1, column 5: unexpected end of paragraph inside the <tt> opened here`. The runner checks both exit codes and the shared `unexpected` text |
| `community-garden.textile` | Ordinary real-world document (see below) | `textile-reader-independent` | full JSON match |
| `extensions.textile` | Default extensions (`smart`, `old_dashes`, `auto_identifiers`) | `textile-reader-extension-defaults` | full JSON match |

`community-garden.textile` is an independently authored, ordinary community newsletter of the kind Textile is commonly used for (CMS and forum posts). Expected outcome: a level-1 heading with an em dash, a `p(intro).` paragraph wrapped in a classed Div with a hard line break and an inline link, a three-column table with a header row and emphasis in a cell, nested numbered and bullet lists, smart quotes and apostrophes, a linked image, a block quote, a definition list, a footnote attached to its reference, a code block, and a `mailto:` link followed by `(c)`.

## Extension on/off cases

`xtask compat reader textile` passes only `--from=textile`, so the extension variants run in `crates/folio-formats/tests/textile_reader.rs` (`extension_on_off_cases_match_pandoc_3_14`). That test compares the reader's full output against the pinned files below, for both the on and off state of each extension:

| Extension | Default | Off/on reference | Result |
| --- | --- | --- | --- |
| `smart` | on | `extensions.minus-smart.expected.json` | match in both states |
| `old_dashes` | on | `extensions.minus-old_dashes.expected.json` | match in both states |
| `auto_identifiers` | on | `extensions.minus-auto_identifiers.expected.json` | match in both states |
| `gfm_auto_identifiers` | off | `extensions.plus-gfm_auto_identifiers.expected.json` | match in both states |
| `ascii_identifiers` | off | `extensions.plus-ascii_identifiers.expected.json` | match in both states |
| `east_asian_line_breaks` | off | `extensions.plus-east_asian_line_breaks.expected.json` | match in both states (Pandoc's output is unchanged, because Textile line ends are `LineBreak`, not `SoftBreak`) |
| `raw_tex` | off | none | **not implemented**: `textile+raw_tex` is rejected with an error. See `docs/textile-reader.md` |

## Metadata and media

Textile has no metadata syntax, so every reference has `"meta": {}`. Images are references to URLs or paths. Neither Pandoc nor Folioforge embeds their bytes, so there is no media to hash. The Rust test asserts that `Document.media` and `media_references` stay empty.
