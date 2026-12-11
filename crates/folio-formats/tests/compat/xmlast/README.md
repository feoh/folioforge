# XML AST writer fixtures

`writer/ordinary-note.json` is an independently authored compatibility probe, not generated from Pandoc output. It models an original short community-gardening field note (title/audience metadata, quoted prose, emphasis, a practical checklist, and a closing observation). It was written for this repository to exercise ordinary document constructors and metadata in the XML writer; it is not copied from an external document or from a reference conversion.

`writer/empty-document.json` is a hand-authored minimal document with empty metadata, used to test standalone wrapper behavior. `writer/captioned-table-figure.json` exercises populated short and long captions, table/figure/section/row/cell attributes, and multiple table bodies. Its pinned fragment output is `writer/captioned-table-figure.xml`, captured with this command from the repository root:

```sh
/tmp/pandoc-3.14/bin/pandoc -f json -t xml < crates/folio-formats/tests/compat/xmlast/writer/captioned-table-figure.json > crates/folio-formats/tests/compat/xmlast/writer/captioned-table-figure.xml
```

The `captioned_multi_body_table_and_figure_match_pinned_pandoc_xml` unit test compares fragment writer output structurally against that checked-in XML. The `xml-writer-captioned-multi-body-table-and-figure` compatibility case loads the same JSON fixture and checks the standalone route against the live pinned oracle. Pandoc executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. JSON fixture SHA-256: `0e063612fde429f195e0ab233f8df06ee81660787bb622f14db7b689f310e95e`. Expected XML SHA-256: `44972ca77557f21fc8d8dd88890edba69352fe024a19105c49ac4c45c0baac07`.

`tests/fixtures/xmlast/all-constructors.xml` is the pinned oracle output for `tests/fixtures/pandoc-1.23.1.2-all-constructors.json`, generated with Pandoc 3.14.

## Pinned XML→JSON identity probe

The complete all-constructors document (including metadata, quoted text, table spans and nested inline notes) was serialized by the candidate and read back by the pinned oracle. The resulting JSON compared equal as parsed JSON (`identity True`). Reproduce from the repository root with:

```sh
set -o pipefail
/home/feoh/.cache/folioforge-target-xml-writer/debug/folioforge -s -f json -t xml crates/folio-formats/tests/fixtures/pandoc-1.23.1.2-all-constructors.json | /tmp/pandoc-3.14/bin/pandoc -f xml -t json > /tmp/xml-roundtrip.json
python3 -c 'import json; a=json.load(open("crates/folio-formats/tests/fixtures/pandoc-1.23.1.2-all-constructors.json")); b=json.load(open("/tmp/xml-roundtrip.json")); print("identity", a==b)'
```

Pinned/reference hashes used for the probe:

- Folioforge candidate executable: `82da183631ca9082c0af96aa50b92fef24784a82edf767d09a151355a2416596`
- Pandoc 3.14 executable: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`
- Official Linux amd64 archive: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`
- All-constructors JSON fixture: `62d446923464645e1c821b7d3436550208a51a424694a7b6bf293e11daebf625`

A separate Pandoc 3.14 probe of a key-value name containing spaces showed Pandoc escaping the name to `_x0020_`; a key/value or text containing U+0001 was emitted as a literal control character, making the result not well-formed XML 1.0. Folioforge instead rejects invalid attribute names and forbidden XML 1.0 code points before output so malformed XML cannot be produced.
