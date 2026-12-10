# DocBook writer fixture

`minimal.json` is independently authored Pandoc JSON 1.23.1.2 (not captured from the oracle), containing two nested headings, internal and external links, an image target, a one-cell CALS table, and a programlisting. The writer tests additionally test empty fragments and unsupported raw HTML.

Implemented feature results: output-only registrations for `docbook` (DocBook 5 default), `docbook4`, and `docbook5`; standalone/fragment modes; DocBook 4 unnamespaced root, `sectN` hierarchy and `id`, DocBook 5 namespace/version and `xml:id`; basic nested sections, paragraphs, inline emphasis/code, internal/external links, images, programlisting, lists, definitions, and simple CALS rows/cells. Unsupported raw formats are omitted. The fixture has a matching pinned Pandoc 3.14 xtask case for each profile.

Known limits: the basic AST projection is deliberately lossy for notes, citations, unsupported raw formats, rich table spans/row headers/captions, and metadata other than title. Custom templates are not supported. The three pinned standalone comparison cases pass for the fixture.
