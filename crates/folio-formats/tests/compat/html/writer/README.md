# HTML writer fixture provenance

`minimal.json`, `inline.json`, and `code-block.json` are independently authored Pandoc 1.23.1.2 JSON ASTs. They cover a minimal paragraph, emphasis and a titled link, plus preserved leading spaces/newlines in a code block. The `html`, `html4`, and `html5` fragment routes are compared against pinned Pandoc 3.14 by `cargo run -p xtask -- compat writer html` and its sibling routes. The HTML writer's in-memory tests separately cover nested inline markup, escaping, notes, figures, tables, row/column spans, and lossy raw blocks; those behaviors are not claimed as complete Pandoc parity.

The pinned oracle and archive checksums are recorded in `compat/3.14/manifest.json`. Folioforge's runtime writer is native and never invokes Pandoc.
