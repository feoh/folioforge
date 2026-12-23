# ipynb writer fixtures

All inputs are Folioforge-authored Pandoc JSON documents, not taken from notebooks or from Pandoc's tests. The `*.expected.ipynb` files are the output of the checksum-pinned Pandoc 3.14 binary recorded in `compat/3.14/manifest.json`, with randomly generated cell ids replaced by `generated`; the comparator applies the same rule and compares every other id.

| Probe | Covers |
| --- | --- |
| `minimal.json`, `independent-probe.json` | A document without cells becomes one Markdown cell |
| `loose-blocks.json` | Code blocks with the class `code` end a Markdown cell and become code cells |
| `cell-divisions.json` | Cell divisions, their identifiers and metadata values, unknown and empty cells |
| `code-cells.json` | Execution counts, code cells without code, blocks that are not outputs |
| `nested-outputs.json` | Output divisions of every type and which contents they accept |
| `raw-cells.json` | Raw formats and their MIME types, joined and mixed raw blocks |
| `metadata.json` | `jupyter` metadata written as plain text |

`notebook-only-lossy-probe.ipynb` and the media test check that a document's stored media are not changed by writing.
