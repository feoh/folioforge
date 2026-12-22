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
root-only; the registered whole-document differential case in
`compat/3.14/cases/fodt.writer.json` remains partial because Pandoc's generated
metadata and default style profile are not reproduced. Pandoc emits
`office:meta` (including a generator and run-dependent creation timestamps),
font-face declarations, a large default style profile, and an empty body;
Folioforge emits the shared writer's small custom
`office:styles`/`office:automatic-styles` profile and empty body. These styles
are intentionally not copied or inferred from root-only evidence. Do not treat
the in-process XML validity test as proof of full Pandoc compatibility.

The bounded FODT image sizing increment is grounded in pinned Pandoc 3.14
probes. The existing frame probe at `/tmp/folioforge-fodt-frame-probe.json`
(SHA-256 `01088f42ff0d20e99cf6b18a63d788151dc986e79c01a9efd93f155fa3eb1cc9`)
shows sequential frame names, `text:anchor-type="as-char"`, explicit `2in`/`3in`
Attr dimensions, PNG MIME type, and Base64 wrapped at 76 characters. The
non-square size probe `/tmp/folioforge-fodt-size-probe.json` (SHA-256
`3582b0e5964c005b5cdb8b920d876e900ab2b880467f6a4f6610d754ff6d1910`) uses a
73-byte 2x3 RGBA PNG (SHA-256
`fbfdf857e4bc30a0f1548ec6135a84595828423fc82765975be476d7504e0230`) and
produces default `2.0pt` by `3.0pt`. One-sided 10pt probes also showed Pandoc
converting the provided edge to inches and preserving the PNG aspect ratio.
Folioforge derives intrinsic defaults and proportional one-sided dimensions
only for valid PNG bytes resolved as embedded data images through
`ConversionContext`; its existing resource quotas still apply. Explicit paired
Attr dimensions are preserved. One-sided dimensional arithmetic recognizes
`pt`, `in`, `cm`, `mm`, and `px`; unrecognized units retain the legacy fallback
for the missing dimension. It does not fetch remote resources. GIF, JPEG, SVG,
other image formats, malformed PNG data, and PNG dimensions requiring metadata
beyond the IHDR are not covered by this bounded implementation; those retain
the legacy fallback where no explicit dimension was supplied. Non-data
sources remain external `xlink:href` references. This is not whole-document or
full-FODT parity. Metadata now has a bounded static projection for title,
description, subject, keywords, authors, and the document date; the unit test
pins those document-provided `office:meta` children against Pandoc 3.14. Runtime
generator and creation-date fields remain out of scope. Remaining unverified
areas include the style profile, broader image URI/MIME/format handling, text,
lists, tables, and unsupported or lossy shapes. Do not copy opaque styles,
normalize runtime metadata, claim full parity, or change ODT as part of this
increment.
