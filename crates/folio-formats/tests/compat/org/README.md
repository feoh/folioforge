# Org writer probe provenance

`writer/independent-probe.json` is an independently authored Pandoc-types JSON fixture (handwritten from the model constructor schema), not captured from a Pandoc conversion. It combines representative writer semantics: headline custom ID and class/key properties, external link, footnote, TODO label text, parameterized source block, and a table cell containing a literal pipe. Oracle output for this fixed document is checked by the Pandoc 3.14 conformance runner.
