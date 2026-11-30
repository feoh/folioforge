# Org writer probe provenance

`writer/independent-probe.json` is an independently authored Pandoc-types JSON fixture (handwritten from the model constructor schema), not captured from a Pandoc conversion. It combines representative writer semantics: headline custom ID and class/key properties, external link, footnote, TODO label text, parameterized source block, and a table cell containing a literal pipe. The `org` cases in the Pandoc 3.14 conformance runner exercise that bounded probe along with empty/minimal/lossy cases.

`writer/ordinary-metadata.json` adds an independently authored ordinary-document and metadata probe. The independently captured Pandoc 3.14 expected output, checksum, invocation and fixture provenance are documented in `writer/README.md`; `org_writer_matches_pandoc_ordinary_document_oracle_and_drops_metadata` checks its bounded supported syntax and explicit metadata omission byte-for-byte. These probes do not claim full Org conformance.
