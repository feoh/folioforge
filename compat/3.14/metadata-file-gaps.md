# Metadata-file YAML parity gap

The pinned Pandoc 3.14 executable and archive were verified against `conformance-cases.json` before probing.

| Route and input | Pandoc 3.14 | Folioforge | Owner follow-up |
| --- | --- | --- | --- |
| `-f json -t json --metadata-file=complex-map-key.yaml`, where the file contains `? [a, b]\n: value\n` | Exit 64; `expected a scalar key, but got a list` at line 1, column 1 | Exit 64; `expected a scalar key, but got a list` at line 1, column 1, without usage text | Matched by `conversion-option-metadata-file-complex-key-diagnostic` in `json.writer.json` |

Scalar YAML keys (string, number, boolean, and null), ordinary map/list/scalar values, and scalar newline semantics are separately pinned in `json.writer.json`. Executable/tagged values remain rejected by design.
