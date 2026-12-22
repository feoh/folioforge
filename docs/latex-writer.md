# LaTeX writer

Folioforge registers `latex` as a **bounded document-model writer**, not as a replacement for every Pandoc LaTeX feature. It renders the supported `Document` subset natively; it never invokes Pandoc, a TeX engine, a shell, or a network service.

## Supported output

The tested subset includes:

- sections and safe heading labels, fragment links, escaped prose, common inline styles, quotes, inline code, and links;
- block quotes, Div contents, line blocks, definition lists, horizontal rules, bounded syntax-highlighted or verbatim code blocks, and lists, including tested ordered-list starts/styles/delimiters and nested counters;
- simple tables rendered as `longtable` with `booktabs`, short/long captions, safe labels, repeated heads, and unspanned cells;
- text-only figure bodies with short/long captions and safe labels;
- plain-text, single-paragraph inline footnotes;
- inline/display math and same-format raw LaTeX passthrough;
- a minimal standalone `article` wrapper with the packages needed by that subset.

The exact-output cases live in [`tests/compat/latex/writer/README.md`](../crates/folio-formats/tests/compat/latex/writer/README.md) and are also registered in `compat/3.14/cases/`. Run the pinned differential suite from the repository root:

```sh
cargo run --locked --offline -p xtask -- compat writer latex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

The archive and executable are checked against the SHA-256 values in `compat/3.14/manifest.json` before the suite runs.

## Explicit boundaries

- Standalone mode emits a minimal native wrapper, not Pandoc's default LaTeX template. Document metadata and custom template/data-directory/variable/include/language inputs are rejected; metadata is not silently omitted from a requested standalone document.
- Non-default wrapping/column settings and PDF-engine options are rejected. The `raw_tex` writer extension is accepted for format-spec compatibility and does not change output, matching Pandoc 3.14.
- Table spans, explicit column widths, row-header columns, per-cell alignment, missing column declarations, row-width mismatches, unsafe header/table/figure labels, citation-bearing nodes, and note shapes other than one plain-text paragraph are rejected.
- Images support relative local paths and plain-text alternative text. A tested Strong wrapper is flattened to its text in alt text, matching Pandoc 3.14. Un-sized images use Pandoc's `\pandocbounded{\includegraphics[...]}` output. A bounded dimension subset accepts percentage widths/heights, the explicit TeX units Pandoc 3.14 preserves (`in`, `cm`, `mm`, `pt`, `pc`, `em`), pixel values (`640px`), and unitless pixel values (`640`). Pixel dimensions are normalized to inches at 96 dpi with Pandoc-compatible precision; unsupported TeX units such as `bp`, `dd`, `cc`, `sp`, and `ex` are ignored like Pandoc 3.14, leaving the image in its bounded fallback form. The writer emits `width`, `height`, and `keepaspectratio` options like Pandoc. Image identifiers and classes are omitted, matching Pandoc 3.14. Unsupported non-text alternative content, invalid dimension values, and remote/absolute/traversing paths remain unsupported and are rejected. Syntax highlighting uses Folioforge's bounded native scope mapping; it is not a claim of complete Skylighting token parity. See [syntax highlighting](syntax-highlighting.md).
- Matching-format raw TeX is copied verbatim; raw TeX is not tokenized, macro-expanded, or sandboxed. A raw `\input{...}` is passed through as text and its target is neither read nor checked. Raw blocks in other formats are omitted, matching the pinned Pandoc writer behavior for those nodes.
- The writer does not resolve citations/bibliographies, parse TeX, implement the full Pandoc template language, or provide complete Pandoc format parity.

Unsupported or unsafe cases should fail explicitly rather than being presented as converted. Raw TeX is an intentional exception: passthrough means the caller's LaTeX source remains executable when the output is later compiled, so only use it with trusted input.
