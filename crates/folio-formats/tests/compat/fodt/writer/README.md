# FODT writer milestone and compatibility boundary

The current bounded milestone verifies Folioforge's already-shared `office:text`
serializer as well-formed flat XML, with namespace declarations, a styled heading,
and recursive bullet-list structure; see
`crates/folio-formats/tests/opendocument_reader.rs::fodt_writer_emits_well_formed_flat_xml_with_shared_content_mapping`.
It does not establish Pandoc 3.14 compatibility.

The pinned reference was checked locally before the probe:

- Pandoc version: `pandoc 3.14`
- Pandoc executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`
- Linux amd64 archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`
- Source probe `crates/folio-formats/tests/compat/native/writer/empty-probe.json` SHA-256: `a79a3343b7cd7b9971d80347c74a07dea94e1d0e380e95ceeaef74b878970de3`
- Oracle empty FODT output SHA-256: `676400a527d16f76a228b478ffce3ceedaa782062d165a4728dd4a9c6035abe3`
- Folioforge empty FODT output SHA-256: `2660c2d22f028a68816427b3d1e48a566669f9816335f3c0792cd01a5b1baec6`

The oracle and candidate outputs differ at the document root: Pandoc emits its full
ODF namespace set and `office:version`, while the current writer emits a smaller
namespace set and omits the version. Therefore no differential writer case is
registered yet. Do not treat the in-process XML validity test as a compatibility
case or as proof of Pandoc-equivalent image embedding. Before registering `fodt`
(or `opendocument`) writer cases, complete and oracle-check the root/document
profile, image bytes/URI behavior, styled text, nested lists, tables, empty
output, and explicit unsupported/lossy-shape behavior. Keep ODT package-writing
work out of this FODT milestone.
