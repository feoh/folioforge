# Org writer oracle probe provenance

`ordinary-metadata.json` is an independently authored, hand-written Pandoc-types 1.23.1.2 document AST (not emitted by Folioforge, a reader, or another converter). It contains ordinary Org-representable content—an attributed heading, emphasis, strong text, and a link—and title, author, date, and keyword metadata. Its source content is original fictional test material licensed under this repository's MIT OR Apache-2.0 terms.

`ordinary-metadata.org` is the byte-for-byte stdout from the checksum-pinned official Pandoc 3.14 Linux amd64 archive in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; executable SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). It was recorded with:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=json --to=org \
  crates/folio-formats/tests/compat/org/writer/ordinary-metadata.json \
  --output=crates/folio-formats/tests/compat/org/writer/ordinary-metadata.org
```

The expected file is exclusively Pandoc output; it was not generated from Folioforge. `org_writer_matches_pandoc_ordinary_document_oracle_and_drops_metadata` compares the native result byte-for-byte with this stored oracle. In this fragment-writing route, Pandoc itself does not render the title/author/date/keyword metadata, and Folioforge likewise drops metadata. This probe establishes agreement only for the listed content, not general Org parity.
