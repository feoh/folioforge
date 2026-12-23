# Jupyter notebook reader fixtures

`field-notes.ipynb` is an independently authored synthetic field log; the station, people, and measurements are fictional and contain no personal or operational data. Its Markdown, code, and raw cells probe cell order/IDs and metadata, list-valued source fields, execution counts, stdout streams, an `image/png` + `text/plain` MIME bundle, and an attached chart referenced from Markdown. Pandoc 3.14 chooses the PNG representation from the output MIME bundle. Attachment and output image bytes are separately represented in the document's media references; the reader test verifies their SHA-256 content digest. `minimal.ipynb` and `empty.ipynb` cover minimal/empty notebooks. `truncated.ipynb` is a deliberately cut-off JSON document. `extensions.ipynb` checks the Markdown `hard_line_breaks` profile both off and on inside a Markdown cell. `image-mime-order.ipynb` is an independently authored, synthetic MIME-priority probe with AVIF, BMP, GIF, JPEG, PNG, SVG, TIFF, WebP, Microsoft and X- image aliases, and plain-text entries in deliberately non-priority JSON order. It also includes unrecognized image MIME values, which Pandoc retains as digest-only paths; tiny payloads test MIME selection/order, not image decoding.

`attachments.ipynb`, `metadata.ipynb`, `outputs.ipynb`, `raw-formats.ipynb` and `format-3.ipynb` are Folioforge-authored probes for cell attachments (odd names, missing files, links that are not images), metadata values of every JSON type, every output type with MIME bundles in many combinations and ANSI escapes, the raw cell formats, and a nbformat 3 worksheet notebook.

All `*.expected.json` files are exact JSON-AST results from the checksum-pinned Pandoc 3.14 Linux amd64 binary recorded in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader ipynb \
  --pandoc /tmp/pandoc-3.14/bin/pandoc \
  --archive /tmp/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat reader ipynb+hard_line_breaks \
  --pandoc /tmp/pandoc-3.14/bin/pandoc \
  --archive /tmp/pandoc-3.14-linux-amd64.tar.gz
```

| Probe | Pandoc 3.14 outcome |
| --- | --- |
| Empty notebook | Empty blocks; `jupyter` metadata contains nbformat 4 and minor 5 |
| Minimal Markdown notebook | One `Div.cell.markdown` wrapping one paragraph |
| Field notes | Source cell order, IDs, tags, language, execution count, output nesting, and notebook metadata match exactly |
| Stream output | `Div.output.stream.stdout` with a `CodeBlock` retaining newlines |
| Output MIME bundle | PNG selected over `text/plain`; image target uses Pandoc's SHA-1-derived path |
| `--ipynb-output=all` with image and text | PNG precedes `text/plain`; the text-only bundle separately pins HTML → LaTeX → Markdown → plain order |
| `--ipynb-output=all` with mixed image MIME types and text | Images are emitted in lexical MIME order before text; known types receive their Pandoc extensions and unmapped image types use digest-only paths |
| `--ipynb-output=best` with multiple image and text representations | AVIF wins over lower-priority images and plain text |
| Markdown attachment | `attachment:chart.png` becomes `field-notes-chart.png`; asset bytes are retained |
| `hard_line_breaks` | Off produces a soft break; on produces a hard line break |
| Truncated JSON | Pandoc exits 93 with an input error; Folioforge returns a parse error without panicking |

The reader is deliberately bounded. It does not execute kernels. Rich output preserves image representations (known types receive Pandoc's extension and other `image/*` types use digest-only paths), plus HTML, Markdown, LaTeX, and plain text; JSON representations become `json` code blocks; other MIME entries are omitted. With `best`, one representation is chosen by the target format, and escape sequences are removed from it. Notebook-only metadata is preserved under `jupyter`, while cell-only structure is represented with nested `Div`s as in Pandoc's projection. Markdown extension semantics are delegated to the existing Markdown reader profile, and only extensions implemented by that parser are accepted.
