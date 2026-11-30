# Man writer fixture

`fixtures/pandoc-3.14-man-basic.json` is an independently authored Pandoc JSON document covering manual-page metadata, section headings, inline emphasis, bullet items, code, and leading request characters. It is the input for the registered `man` writer differential case in `compat/3.14/conformance-cases.json`; the pinned Pandoc 3.14 executable is the byte-exact output reference. The fixture is synthetic and is not copied from Pandoc's source or test corpus.

The local writer test also checks native escaping and formatting directly. Conversion itself only emits text and never invokes Pandoc, a shell, or a troff processor.
