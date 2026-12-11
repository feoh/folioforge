# RTF reader

Folioforge's native RTF reader converts bounded RTF text into the document model; it never invokes Pandoc. It handles ordinary paragraph/line breaks, scoped bold/italic/underline/strike/super/sub formatting, RTF Unicode escapes (including surrogate pairs and fallback characters), escaped braces, title/author metadata, simple hyperlink fields, footnotes, PNG/JPEG pictures, bullet-list markers, and basic row/cell tables.

The parser rejects sources above 16 MiB, picture payloads above 8 MiB, and nesting deeper than 256 groups. Unclosed groups return an error. It recognizes `east_asian_line_breaks`; RTF hard paragraphs and line breaks are unchanged by this extension. Other extension overrides are rejected by the registry.

This is intentionally a bounded reader, not a full RTF implementation. It skips standard ignorable destinations and currently does not interpret font tables/styles, color tables, headers/footers, fields other than simple `HYPERLINK`, numbered-list definitions, table layout/merges, or non-PNG/JPEG picture encodings. Unsupported picture types are skipped rather than mislabeled. Rich footnote formatting is not preserved. Use [the compatibility fixture notes](../crates/folio-formats/tests/compat/rtf/reader/README.md) for the tested surface and reference behavior.
