# Org reader

Folioforge's `org` input adapter is a bounded, native reader. It decodes UTF-8 Org text into the shared Pandoc-types 1.23 document model; it does not invoke Pandoc, Emacs, a shell, or a network service. Inputs over 8 MiB or 100,000 lines are rejected. The reader supports metadata keywords (`title`, `author`, `date`, `keywords`), six-level headlines, TODO/DONE markers, headline tags and property drawers, paragraphs, Org links and file images, source blocks, quote blocks, simple pipe tables, basic ordered and unordered lists, horizontal rules, task checkboxes, and named footnote references/definitions.

The Org writer remains a separate output adapter. Reader support is intentionally limited to tested constructs: unknown `#+` keywords are skipped as directives, unsupported inline Org features remain plain text where possible, and nested list structure/property inheritance and the full Org grammar are not implemented. Local file images are loaded only when the caller grants their directory through `ConversionContext`; otherwise their AST references are preserved without reading outside the capability roots. An unterminated source block follows Pandoc 3.14's observed recovery: the begin line is retained as a raw Org block and following lines are parsed normally. The reader rejects explicitly requested extensions it does not implement rather than accepting them as no-ops.

Supported conversion extension overrides are `auto_identifiers`, `fancy_lists`, `smart`, `smart_quotes`, `special_strings`, and `task_lists`. The pinned defaults are `auto_identifiers`, `special_strings`, and `task_lists` enabled; `smart`, `smart_quotes`, and `fancy_lists` disabled. The other Pandoc Org extensions (including `citations`, `ascii_identifiers`, `east_asian_line_breaks`, and `gfm_auto_identifiers`) are not advertised as implemented. `smart_quotes` produces native `Quoted` inlines; `smart` enables both smart quotes and special strings.

See [`crates/folio-formats/tests/compat/org/reader/README.md`](../crates/folio-formats/tests/compat/org/reader/README.md) for fixture provenance, per-feature compatibility results, and documented scope boundaries. Run the pinned differential cases with:

```sh
cargo run -p xtask -- compat reader org \
  --pandoc /tmp/pandoc-3.14/bin/pandoc \
  --archive /tmp/pandoc-3.14-linux-amd64.tar.gz
cargo run -p xtask -- compat reader org+smart_quotes \
  --pandoc /tmp/pandoc-3.14/bin/pandoc \
  --archive /tmp/pandoc-3.14-linux-amd64.tar.gz
```

`#+include: "file"` reads the file below a granted root, relative to the file that names it, as Org text, or as a block with `src LANG`, `example` or `export FORMAT`. `:lines "a-b"` leaves out line `b`, and `:minlevel N` shifts the headings, as in Pandoc. A file that cannot be read is a warning; a file that includes itself is an error. Includes nest up to 16 levels and hold up to 8 MiB in all. Their tabs are not expanded. An include inside an included file is found beside that file; Pandoc looks for it from the working directory and finds it only when the main document is there too.
