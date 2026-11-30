# reStructuredText output

Folioforge supports native document-to-reStructuredText conversion with `--to rst`; normal conversions do not invoke Pandoc. The writer emits section headings, inline emphasis/code, hyperlinks, image substitutions, notes, lists, and nested class-based directives. Wide-character heading adornments and list continuation indentation use display-aware layout.

Raw blocks are emitted as `raw` directives. Tables are currently omitted because the document table model does not yet have a reStructuredText table renderer; unsupported inline constructs are rendered as plain content or omitted. Writer behavior is differentially tested against the pinned Pandoc 3.14 executable using the independently authored probe in `crates/folio-formats/tests/compat/rst/writer/`.
