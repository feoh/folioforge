# LaTeX writer

`folioforge -t latex` writes the document model as LaTeX. It never starts Pandoc, a TeX engine, a shell or a network service.

Standalone output (`-s`) uses Pandoc 3.14's default LaTeX template, which is built in; see [`templates/README.md`](../crates/folio-formats/templates/README.md). Metadata, variables, `--template`, `--include-in-header`, `--columns`, `--wrap` and `--shift-heading-level-by` are supported.

The exact-output cases live in [`tests/compat/latex/writer/README.md`](../crates/folio-formats/tests/compat/latex/writer/README.md) and are also registered in `compat/3.14/cases/`. Run the pinned differential suite from the repository root:

```sh
cargo run --locked --offline -p xtask -- compat writer latex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

The archive and executable are checked against the SHA-256 values in `compat/3.14/manifest.json` before the suite runs.

## Limits

- Raw LaTeX in a document is copied as it is. It is not checked, expanded or sandboxed, and the target of a raw `\input{...}` is not read. Raw blocks in other formats are left out, as in Pandoc.
- Highlighting uses Folioforge's own reader of syntax definitions; see [syntax highlighting](syntax-highlighting.md).
- The writer does not run TeX, so it does not show whether the output compiles. For PDF output see [PDF writer routes and limits](pdf-writer.md).
- The known differences from Pandoc are the cases with a `known_gap` in `compat/3.14/cases/`.
