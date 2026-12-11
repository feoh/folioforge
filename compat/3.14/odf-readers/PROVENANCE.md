# OpenDocument reader compatibility fixtures

The rich flat and package fixtures share the same `office:text` subtree. The flat form is `rich.fodt`; the package form is `rich.odt`, with that subtree in `content.xml`, the package's `META-INF/manifest.xml`, and `styles.xml`. The subtree exercises a heading, paragraph, two differently formatted spans, a missing-style fallback, a roman-numbered list, a table header and a column-spanned cell, a note, and an image reference. `rich.odt` stores `mimetype` as its first ZIP member without compression.

Reference provenance: official Pandoc 3.14 Linux amd64 archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; executable SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. Executable used: `/tmp/pandoc-3.14/bin/pandoc`.

Pinned commands:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=fodt --to=json compat/3.14/odf-readers/rich.fodt -o compat/3.14/odf-readers/rich.expected.json
/tmp/pandoc-3.14/bin/pandoc --from=odt --to=json compat/3.14/odf-readers/rich.odt -o /tmp/odf-rich-odt-reference.json
cmp compat/3.14/odf-readers/rich.expected.json /tmp/odf-rich-odt-reference.json
```

Verified fixture/output hashes:

- `rich.fodt`: `bf38526856fa5ebbf17d0ad750de156f24baeeb60685f0b06508028897013e1f`
- `rich.odt`: `c7786af78db5ed9abd3bb3d313087dad06efcce96ae93cd07daea4ee272634fa`
- Both Pandoc JSON outputs: `9be6060045cdc9ff32ff8d77721d50839b90067b9a032957338d9be89d08fe44`

The xtask `reader fodt` and `reader odt` cases compare Folioforge's normalized Pandoc JSON against the pinned output; JSON object member order is ignored, while values and array order are retained.
