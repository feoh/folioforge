# FODT writer milestone and compatibility boundary

The current bounded milestone verifies Folioforge's already-shared `office:text`
serializer as well-formed flat XML, with namespace declarations, a styled heading,
and recursive bullet-list structure; see
`crates/folio-formats/tests/opendocument_reader.rs::fodt_writer_emits_well_formed_flat_xml_with_shared_content_mapping`.
The FODT document root matches the pinned oracle byte-for-byte for empty,
minimal (`paragraph-inlines-probe.json`), and ordinary (`release-notes.json`) JSON
probes, including `office:version="1.3"` and the full root namespace set. The
exact opening tag is checked in `pandoc-3.14-opening-tag.txt` and enforced by
`fodt_writer_matches_pinned_pandoc_314_opening_tag` in
`crates/folio-formats/tests/opendocument_reader.rs`. This is only root/profile
parity, not general Pandoc 3.14 compatibility.

The pinned reference was checked locally before the probe:

- Pandoc version: `pandoc 3.14`
- Pandoc executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`
- Linux amd64 archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`
- Source probe `crates/folio-formats/tests/compat/native/writer/empty-probe.json` SHA-256: `a79a3343b7cd7b9971d80347c74a07dea94e1d0e380e95ceeaef74b878970de3`
- Empty input: `empty-probe.json` SHA-256 `a79a3343b7cd7b9971d80347c74a07dea94e1d0e380e95ceeaef74b878970de3`
- Minimal input: `paragraph-inlines-probe.json` SHA-256 `94e2f5c9d32009a2975f7cc9496b70730b71b6267d691d89b3c2c3171b69f8c1`
- Ordinary input: `release-notes.json` SHA-256 `fe8f703b27ab312f17efd540a9a426ed43ff2ce64c959d6016442c0a85ec747b`

The exact tag expectation was established from all three oracle outputs, each
invoked as `/tmp/pandoc-3.14/bin/pandoc --from=json --to=fodt <input.json>`;
the three extracted tags were byte-identical. Extraction takes the bytes from
the first `<office:document ` through (and including) its first `>` without
normalization. The checked-in Rust test extracts the same byte range from
Folioforge's empty-document FODT output and asserts exact string equality with
the saved oracle tag (excluding only the fixture's final newline). This test is
root-only and does not compare whole documents. No whole-document differential
case is registered: the empty output still diverges immediately after the root.
Pandoc emits `office:meta` (including run-dependent creation timestamps),
font-face declarations, a large default style
profile, and an empty body; Folioforge emits the shared writer's small custom
`office:styles`/`office:automatic-styles` profile and empty body. These styles are
intentionally not copied or inferred from this root-only evidence. Do not treat
the in-process XML validity test as a compatibility case or as proof of full
Pandoc compatibility. One bounded image-mapping increment is grounded in the
pinned Pandoc 3.14 oracle probe captured at `/tmp/folioforge-fodt-frame-probe.json`
(SHA-256 `01088f42ff0d20e99cf6b18a63d788151dc986e79c01a9efd93f155fa3eb1cc9`)
and output `/tmp/folioforge-fodt-frame-probe.fodt` (SHA-256
`4e4e607413a4875ee15917ceba87c06b65efe03dd89c25d1389ff778d2146c12`). With
three repeated valid 1x1 PNG data-URI images, Pandoc emitted sequential frame
names `img1`–`img3`, `text:anchor-type="as-char"`, default `1.0pt` dimensions,
explicit `2in`/`3in` dimensions from image Attr keyvals, `image/png`, and Base64
wrapped at 76 characters. Alt and title are absent in these probe frame snippets.
Folioforge implements these observed frame and payload mappings and resolves data
URIs through `ConversionContext` quotas; it does not fetch remote resources.
Non-data sources remain external `xlink:href` references. This is one image
probe only—not whole-document or full-FODT parity. Remaining unverified areas
include the style profile, metadata, broader image URI/MIME/format handling,
text, lists, tables, and unsupported/lossy shapes. Do not copy opaque styles,
normalize runtime metadata, claim full parity, or change ODT as part of this
increment.
