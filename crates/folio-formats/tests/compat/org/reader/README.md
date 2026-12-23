# Org reader compatibility fixtures

These sources are independently authored probes, not generated from the expected ASTs. The `.expected.json` files were captured from the checksum-pinned Pandoc 3.14 binary (`c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`) and are compared by the shared loss-sensitive reader conformance runner.

| Fixture | Coverage and observed Pandoc 3.14 behavior | Folioforge status |
| --- | --- | --- |
| `field-guide.org` | Metadata keywords; TODO/DONE headlines; tags; `CUSTOM_ID` and other properties; links and a file image; source block parameters; table separator and escaped pipe; named footnote. | Passes `org-reader-field-guide` against the pinned AST; the local GIF asset is also resolved through `ConversionContext` into the SHA-256 media store. |
| `extensions.org` | Org special strings, checkbox task lists, and default straight-quote behavior. | Passes the default extension case. |
| `extensions.org` with `+smart_quotes` | Straight quotes become Pandoc `Quoted` nodes. | Passes `org-reader-smart-quotes-enabled`. |
| `minimal.org` | A single plain paragraph. | Passes. |
| `empty.org` | Empty source becomes an empty document. | Passes. |
| `truncated.org` | An unterminated source block opener is emitted as raw Org; the following line is parsed as a paragraph. | Passes the observed recovery behavior. |

The fixtures deliberately constrain the supported surface. Complex nested Org list continuation, affiliated keywords, citation syntaxes, macros, Babel execution, and the full table/inline grammar remain out of scope. No fixture executes source blocks. Additional unsupported feature claims are not inferred from the Pandoc manual; unsupported extension overrides are rejected by the reader.

`environments-and-blocks.org` was written for Folioforge; its expected JSON is the output of the pinned Pandoc 3.14. It covers LaTeX environments as blocks and in lines, and the case of block names.
