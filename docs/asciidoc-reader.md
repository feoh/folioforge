# AsciiDoc reader

Folioforge reads AsciiDoc with its own parser
(`crates/folio-formats/src/asciidoc/reader/`). The target is what Pandoc 3.14
produces, which often differs from Asciidoctor: the behavior below was
observed from the pinned Pandoc binary.

## Grammar notes

- Malformed markup is text. A delimited block without a closing line, a table
  whose last row is short, or attributes that cannot be read all become
  paragraphs. Text that cannot be any block, such as a second `= Title` or
  block attributes with nothing after them, is an error (exit status 64).
- A closing line has to follow a block directly. After a blank line the same
  delimiter opens a nested block.
- Phrases are recognized left to right. A single mark opens after white space,
  punctuation or other markup, and closes before white space, punctuation or
  `+`. A backslash keeps the mark in the text.
- Document attributes take effect in reading order and their values are not
  parsed again. `include::` and `ifdef::` do not expand attributes;
  `ifdef::`, `ifndef::` and `ifeval::` are ordinary text.
- Heading levels are the enclosing section's written level plus one.
- Passthroughs are read as HTML.
- Cell style, spans and repeats follow the specification before the separator.
  Nested `!===` tables are text.

## Files and limits

Includes are read only through `ConversionContext::read_source_file` and need
a granted root. A missing, denied or cyclic include is an error, as in Pandoc.
Inside listings only `include::path[]` is expanded. Local images that can be
read are kept with the document; others stay references.

The source may hold 1 MiB; included text, attribute expansion and repeated
cells may each add 16 MiB. Includes nest 16 deep and blocks and phrases 64.
Reading ambiguous markup is charged against a budget proportional to the size
of the source, and the reader stops with an error when it runs out.

Run the oracle cases with:

```sh
cargo run --locked --offline -p xtask -- compat reader asciidoc \
  --pandoc /path/to/pinned/pandoc --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```
