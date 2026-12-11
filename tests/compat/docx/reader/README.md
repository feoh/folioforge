# DOCX part behavior probes

`revision-policy.docx` is a minimal, locally authored OOXML package (not a Pandoc-generated fixture). Its one paragraph contains ordinary `before`/`after` text, a tracked insertion (`inserted`), and a tracked deletion (`deleted`). SHA-256: `7397875ba96ce812eb2f936cee646595284bcb1cb9692cfc0d653491f8842ecf`.

Pinned oracle: `/tmp/pandoc-3.14/bin/pandoc revision-policy.docx -f docx -t json --track-changes=accept` returned a paragraph with `before`, `inserted`, `after`, and no deletion. With `--track-changes=reject`, it returned `before`, `deleted`, `after`, and no insertion. With `--track-changes=all`, it returned `before`, an `insertion`-classed span containing `inserted`, a `deletion`-classed span containing `deleted`, then `after`. These are the observed model-visible results only; the `WordPart` API exposes revision ownership and policy inclusion flags, not Pandoc AST spans or a complete DOCX adapter.

The `read_notes` unit regression separately verifies two note paragraph fragments containing self-closing `w:pPr`, `w:tab`, and `w:br` nodes. It checks fragments do not swallow following blocks and that text entities remain XML-escaped (`&amp;`, `&lt;`, `&gt;`) after parsing and serialization round trips. This API preserves opaque note block fragments; it does not map notes into the document model.
