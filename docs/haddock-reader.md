# Haddock reader

`folioforge -f haddock` reads Haddock documentation markup into the Pandoc-compatible document model, targeting the observed behaviour of Pandoc 3.14's `haddock` reader. That reader parses with haddock-library 1.11 and converts the resulting `DocH` tree; Folioforge ports both steps natively in `crates/folio-formats/src/haddock/reader/` and never invokes Pandoc or a Haskell library. The writer in `haddock.rs` shares the module.

## Layout

- `reader.rs`: the `Reader` adapter. It does input preparation as the reference CLI does (UTF-8 with Latin-1 fallback, byte-order mark and carriage returns removed, tabs expanded to four-column stops, a final newline ensured), handles extensions and failures, and holds Haskell's `isSpace`/`isSymbol` character classes.
- `reader/block.rs`: paragraph-level grammar (`parseParas`). Bird tracks, `@` code blocks, `>>>` examples, `prop>` properties, `@since`, headers (which absorb the following paragraph), bullet/ordered/definition lists with continuation lines and four-space indented nested paragraphs, and text paragraphs. Every alternative backtracks, as in haddock-library.
- `reader/inline.rs`: inline grammar (`parseParagraph`). Monospace, anchors, identifiers (qualified, `v'`/`t'` namespaced, operators, backticks, primes, magic hash), module names, pictures, display/inline math, Markdown images and links, angle-bracket links, bare `http`/`https`/`ftp` URLs, bold, emphasis, numeric character references, backslash escapes.
- `reader/table.rs`: grid tables, with the same corner-walking cell scan and header split.
- `reader/markup.rs`: the `DocH` tree and `docAppend`. Output depends on how the tree was assembled (adjacent strings and lists merge; a paragraph that is only monospace becomes a code block), so this is ported exactly.
- `reader/pandoc.rs`: Pandoc's `docHToBlocks`/`docHToInlines`. Identifiers become `Code` with classes `haskell identifier` and module names become `Code` with `haskell module`. Neither becomes a `Link`; only URLs do, with the URL also used as the title. Anchors become empty `Span`s with class `anchor`, examples become `Code` runs with `prompt`/`expr`/`result` classes, and code blocks that contain markup become a `Para` of `Code` pieces separated by `LineBreak`.

Haddock has no metadata block and no embedded media, so documents have empty metadata and pictures stay `Image` references (nothing is fetched).

## Extensions

Pandoc 3.14 lists only `east_asian_line_breaks` (off by default) for `haddock` input.

| Extension | Folioforge | Evidence |
| --- | --- | --- |
| `east_asian_line_breaks` | off by default; `+east_asian_line_breaks` drops soft breaks between two wide characters | `east-asian.expected.json` (runner case `haddock-reader-east-asian-default`), `east-asian-on.expected.json` (`tests/haddock_reader.rs`) |

Any other extension is rejected, as the reference rejects it.

## Probes

The pinned differential cases and their expected outcomes are listed in `crates/folio-formats/tests/compat/haddock/reader/README.md`. Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader haddock \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

All fourteen cases match the reference. The twelve successful cases match the AST exactly. The two failure cases match the reference's failure message; Folioforge exits 2 where the reference exits 1. During development, about 3,000 randomized token-soup inputs were also compared against the reference with no differences.

## Known limitations

- Indentation-nested paragraphs (lists inside lists) are limited to 128 levels so the native stack stays bounded (about 11 KiB per level in debug builds). Deeper input fails with a clear error. The reference has no fixed limit, but needs gigabytes of memory at a few hundred levels.
- Like the reference, delimiter scans (`<…>`, `[…]`, `\[…\]`) are quadratic on long runs of unclosed openers. Memory for pathological nesting is proportional to nesting depth × input size.
- Invalid UTF-8 is decoded as Latin-1, as the reference does, but without the reference's `not UTF-8 encoded` warning.
- Out-of-range character references (`&#1114112;`) and grid-table rows shorter than the border are read errors, matching the reference's `Prelude.chr` and `Data.Text.index` failures. A failure is reported only when the affected text reaches the output, which mirrors the reference's lazy evaluation in the cases checked during development: cell contents, link labels, image alt text and clipped header cells fail, while dropped module-link labels and literal picture titles do not.
- Only the probes above are claimed as parity. Other Haddock constructs follow the ported grammar but are not separately pinned.
