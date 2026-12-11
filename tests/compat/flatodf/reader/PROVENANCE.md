# Flat OpenDocument reader probes

`field-notes.fodt` is an independently authored, ordinary field-notes document expressed as a flat OpenDocument text document. It uses the OpenDocument XML namespaces and element structure, and exercises Dublin Core metadata, named character styles, nested bullet lists, a header-bearing table, an external image reference, and significant repeated whitespace. The sample is original test content, not a converted or copied document. Its structure follows the OpenDocument 1.2 flat XML vocabulary. `metadata-probe.fodt` independently probes the Dublin Core title, creator, and subject values.

`minimal.fodt` contains the smallest valid document/body/text path with no blocks. `truncated.fodt` ends inside a paragraph and probes malformed XML handling; both are compared to pinned Pandoc 3.14 behavior rather than assumed success. `embedded-image.fodt` is independently authored with one 1×1 PNG encoded in the flat-ODF `office:binary-data` child of `draw:image`; the decoded bytes have SHA-256 `9fa1e2e06c89da2a74e1ade84d8cf583d642351086b0d06f644d879a985b5bd1`. Pandoc 3.14 emits the image target `Pictures/image1.png`; `--extract-media` writes that same payload and confirms the hash. The expected JSON compares the target strictly; native reader coverage additionally checks registered media bytes and their hash.

Reference: official Pandoc 3.14 Linux amd64 release archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`, executable SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`, `/tmp/pandoc-3.14/bin/pandoc`.

Pinned expected JSON was obtained with:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=fodt --to=json tests/compat/flatodf/reader/field-notes.fodt -o tests/compat/flatodf/reader/field-notes.expected.json
/tmp/pandoc-3.14/bin/pandoc --from=fodt --to=json tests/compat/flatodf/reader/minimal.fodt -o tests/compat/flatodf/reader/minimal.expected.json
/tmp/pandoc-3.14/bin/pandoc --from=fodt --to=json tests/compat/flatodf/reader/embedded-image.fodt -o tests/compat/flatodf/reader/embedded-image.expected.json
/tmp/pandoc-3.14/bin/pandoc --from=fodt --extract-media=/tmp/flatodf-extracted --to=json tests/compat/flatodf/reader/embedded-image.fodt -o /tmp/embedded-extracted.json
sha256sum /tmp/flatodf-extracted/Pictures/image1.png # 9fa1e2e06c89da2a74e1ade84d8cf583d642351086b0d06f644d879a985b5bd1
```

Pinned Pandoc 3.14 accepts both metadata probes but emits an empty JSON `meta` object for the `office:meta` Dublin Core title, creator, and subject values. The field-notes expected document therefore records empty metadata, and the native reader does not invent fields that the reference drops. This is an evidenced reference limitation, not a claim that the source has no metadata.
