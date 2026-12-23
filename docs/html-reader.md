# HTML reader compatibility boundary

Folioforge reads UTF-8 HTML using `scraper`'s HTML5 tree builder and converts the
parsed document into the internal Pandoc-types 1.23.1.2 model. Input is bounded
to 128 MiB, recursive model conversion is bounded to 512 levels, and embedded
image resolution uses the normal conversion resource context. HTML reader
support is registered for `html`; writer-only variants such as `html4` and
`html5` are not registered as readers.

The implemented mapping covers document metadata (`title`, common author/date
and description meta tags, keywords), headings and generated identifiers,
paragraphs, common inline emphasis/code/link/image elements, lists, block
quotes, definition lists, figures/captions, tables (including spans), semantic
containers, and Pandoc's HTML footnote wrapper as ordinary `Div`/list/link
structure. Unknown wrappers preserve their descendants. Empty paragraphs are
omitted unless `+empty_paragraphs` is selected. Attribute character references
are decoded by the HTML parser; `data-*` names are normalized to Pandoc's
attribute convention.

This is a bounded adapter, not a complete browser or Pandoc HTML implementation.
Notable gaps include Pandoc's special recovery of misnested inline tags (the
reference fixture is retained but excluded from conformance), arbitrary CSS,
script execution, HTML entities outside the parser's supported HTML5 behavior,
and full fidelity for complex metadata and embedded media. The tested baseline
and known misnested-tag divergence are documented in
`crates/folio-formats/tests/compat/html/reader/README.md`.
