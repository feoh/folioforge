# HTML writer fixture provenance

`minimal.json`, `inline.json`, `nested-inline.json`, and `code-block.json` are independently authored Pandoc 1.23.1.2 JSON ASTs. They cover a minimal paragraph, emphasis and a titled link, nested emphasis/strong tags, preserved leading spaces/newlines in a code block, and a hard line break. The `html`, `html4`, and `html5` fragment routes are compared against pinned Pandoc 3.14 by `cargo run -p xtask -- compat writer html` and its sibling routes. `field-notes.md` is an independently authored real-world fixture; Pandoc 3.14 produced `field-notes.json` from it and `field-notes.html` as a fragment oracle. The `html`, `html4`, and `html5` real-world cases structurally compare the output with the pinned oracle after the documented flow-whitespace normalization; an additional writer test checks the expected heading, inline markup/link, block quote, table, and footnote backlinks. `rowspan.json` and `raw-tex.json` are independent AST probes for the table rowspan and Pandoc's lossy unsupported-raw-TeX behavior. The in-memory probes additionally cover escaped attributes.

The pinned oracle and archive checksums are recorded in `compat/3.14/manifest.json`. Folioforge's runtime writer is native and never invokes Pandoc.

`elements`, `table-grid`, `nested-sections` and `math` are original
Folioforge-authored documents. Their cases compare output byte for byte.
