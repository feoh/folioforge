# DOCX writer parity follow-up

| Case | Pinned reproduction | Classification | Remaining difference | Owner task |
| --- | --- | --- | --- | --- |
| `docx-writer-reference-app-properties` | `cargo run -p xtask -- compat writer docx --pandoc "$HOME/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc" --archive "$HOME/.cache/pandoc-3.14-linux-amd64.tar.gz" --folioforge target/debug/folioforge` | DOCX package serialization | The same Folioforge-authored `reference.docx` is supplied to Pandoc 3.14 and Folioforge. `docProps/app.xml` is passed through exactly. The remaining first exact-package mismatch is Word document XML namespace serialization: Pandoc includes the `xmlns:a` declaration where Folioforge's document XML has `xmlns:r` at the corresponding normalized position. No XML-content/style/media normalization is permitted for this case. | DOCX writer task: reconcile Word document XML namespaces/serialization or prove an existing XML-aware comparison can preserve all semantics while ignoring only serialization details. |

The case's only normalization is the named `docx-core-created-modified-timestamps` exception for Pandoc's per-run core-properties timestamps. App properties, other core properties, XML content/structure, styles, and media remain compared exactly. The reference package is Folioforge-authored; no Pandoc distribution files or reference documents were copied.
