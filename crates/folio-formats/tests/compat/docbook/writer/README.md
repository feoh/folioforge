# DocBook writer fixture

`minimal.json` is independently authored Pandoc JSON 1.23.1.2 (not captured from the oracle), containing two nested headings, an internal link, an image target, and a programlisting. The writer tests additionally construct a CALS table and test empty fragments and unsupported raw HTML.

Implemented feature results: output-only registrations for `docbook` (DocBook 4 default), `docbook4`, and `docbook5`; standalone/fragment modes; DocBook 4 unnamespaced root and `id`, DocBook 5 namespace/version and `xml:id`; basic nested sections, paragraphs, inline emphasis/code, internal/external links, images, programlisting, lists, definitions, and simple CALS rows/cells. Unsupported raw formats are omitted. The fixture has a matching pinned Pandoc 3.14 xtask case for each profile.

Known limits from the reference probes: the current standalone serialization is not byte-structure equivalent to Pandoc 3.14's pretty-printed output (whitespace/text nodes differ); V4 DTD details are not fully equivalent. The basic AST projection is deliberately lossy for notes, citations, unsupported raw formats, rich table spans/headers/captions, and metadata other than title. Custom templates are not supported. The comparison cases expose these residual differences rather than claiming parity.
