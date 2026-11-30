# Man writer fixtures

`fixtures/pandoc-3.14-man-basic.json` is an independently authored Pandoc JSON document covering manual-page metadata, section headings, inline emphasis, bullet items, code, and leading request characters. It is the input for the basic `man` writer differential case; the pinned Pandoc 3.14 executable is the byte-exact output reference. The fixture is synthetic and is not copied from Pandoc's source or test corpus.

`writer/field-notes.md` is an independently authored, realistic command-line manual excerpt. Its adjacent `field-notes.json` is the Pandoc 3.14 JSON encoding of that source and is used as the exact same input to both the candidate and reference writers. It covers `.SH`/`.SS`, `.TP`, font escapes, minus/hyphen, image-link fallback, and literal leading-dot escaping. `writer/templates/manual.template` is independently authored and adds a custom-standalone `.TH` probe; man currently has no bundled default template. The source, AST, and template are tracked together so fixture provenance and input are reviewable. `writer/empty.json` separately compares the empty-document output byte-for-byte.

The local writer test also checks native escaping and formatting directly. Conversion itself only emits text and never invokes Pandoc, a shell, or a troff processor.
