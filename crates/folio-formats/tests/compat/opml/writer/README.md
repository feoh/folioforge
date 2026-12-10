# OPML writer fixture

`independent-probe.json` is an independently authored AST describing a community garden work plan (CC0-1.0). The source and metadata were created for this compatibility probe; they are not copied from an OPML export. `independent-probe.expected.opml` and `independent-probe.standalone.expected.opml` were captured using the checksum-pinned Pandoc 3.14 oracle with `pandoc -f json -t opml` and `pandoc -f json -t opml -s`, respectively. It exercises a level-1 outline, a nested level-2 outline, body notes, a sibling outline, and ampersand/quote escaping. The fixture is also registered as `opml-writer-independent-outline` in `compat/3.14/conformance-cases.json`.

The OPML writer treats headings as outline entries and attaches following paragraphs to the current entry's `_note`. A document without headings emits an empty fragment; standalone output still emits its OPML head and body wrapper. This is a bounded Document-to-OPML writer, not an OPML reader.
