# Native writer fixtures

The `*.json` and `*.expected` files in this directory are independently authored CC0-1.0 test inputs and outcomes. They contain no Pandoc source code or upstream fixture content. Except for `release-notes.json`, which is the ordinary-document fixture below, each fixture is a focused synthetic probe for a particular constructor or layout.

`release-notes.json` is an original, representative short release-notes document composed for this repository. It is released under CC0-1.0; its expected output was captured byte-for-byte from the checksum-pinned Pandoc 3.14 oracle. The reference archive SHA-256 is recorded in `compat/3.14/manifest.json`.

Regenerate an expected output with the pinned test oracle:

```sh
/tmp/pandoc314/pandoc-3.14/bin/pandoc -f json -t native <fixture.json>
```

`citation-probe.json` pins the multiline one-citation `Cite` paragraph layout. `bullet-list-three-item-probe.json` pins the multiline three-item bullet-list layout. `standalone-inline-title-pair-probe.json` and `standalone-inline-title-pair-body-probe.json` pin a two-word `MetaInlines` title without and with a paragraph body. `standalone-empty-meta-paragraph-probe.json` pins empty metadata with one paragraph in standalone mode. `standalone-bool-metadata-probe.json` pins a one-field `MetaBool` standalone document. `standalone-metadata-list-probe.json` pins a two-item plain-string `MetaList`. `east-asian-line-breaks.json` pins the writer's identical output with the `east_asian_line_breaks` extension enabled and disabled. `table-empty-probe.json` pins the empty table shape; `table-caption-probe.json` pins a one-paragraph plain caption; `table-short-caption-probe.json` pins a one-string short caption. `table-one-column-probe.json` and `table-two-column-probe.json` pin rectangular default-width tables with one header row and one body row. `table-two-body-row-probe.json` pins two body rows; `table-two-header-row-probe.json` pins two header rows; `table-footer-row-probe.json` pins one footer row. `table-attr-probe.json` pins a table-level identifier attribute. `table-multi-inline-cell-probe.json` pins a body cell with a short plain-text inline sequence, and `table-short-note-cell-probe.json` pins a bounded inline `Note` in a table cell. Table cell blocks remain restricted to one plain `Plain` block; deeper nested/multiline content is not yet supported.

The native writer is registered for the tested bounded output subset. The snapshots establish reference behavior for these probes; they do not claim full writer compatibility. Unsupported document shapes return an explicit error rather than being silently discarded.
