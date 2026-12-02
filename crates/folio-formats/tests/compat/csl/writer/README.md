# CSL JSON writer fixtures

`field-notes.md` is an independently authored fixture containing two fictional bibliography records. It covers a typed personal name, a literal organization name, a non-ASCII title, and a CSL `issued.date-parts` range. The file is not copied from Pandoc's test corpus and is licensed under the repository's MIT OR Apache-2.0 terms. Its `field-notes.json` is the AST emitted by the checksum-pinned Pandoc 3.14 executable named in `compat/3.14/manifest.json`; `field-notes.csljson` is that executable's `-f json -t csljson` output. Both outputs are kept as fixtures so the adapter compares against the reference rather than only round-tripping.

The smaller JSON probes are independently authored ASTs. Their `.csljson` companions were captured from the same pinned Pandoc binary. The cases cover an empty references list, a malformed non-list `references` value, duplicate IDs (both records and their order are preserved), and document body content that CSL JSON output ignores.

Observed behavior and limits:

- CSL items are read from document metadata key `references`, represented as a list of typed metadata maps. A missing or malformed top-level value produces `[]` without a warning; non-map list entries are not claimed as compatible.
- Metadata maps/lists, booleans, textual fields, name maps, and date-parts are preserved as JSON objects/arrays/scalars. Numeric date-parts are encoded as JSON numbers, including multiple date-part arrays for a range.
- Duplicate identifiers are preserved; no deduplication or citation rendering occurs. The document body is ignored by this bibliography writer, matching the reference.
- `--standalone` has no effect on the CSL JSON array output. The csljson reader is documented separately in `docs/csljson-reader.md`.
- Complex metadata values such as `MetaBlocks` are flattened to text by this partial writer. Other CSL schema validation, normalization, and BibTeX/BibLaTeX conversions are not implemented.
