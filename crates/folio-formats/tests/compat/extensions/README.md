# Extension probes

Inputs of the extension cases in `compat/3.14/cases/extensions.*.json`. All text and markup
here was written for Folioforge.

- `reader-passages.json`: per format (the Markdown family, `ipynb` and `opml` share `markdown`),
  one passage per extension, or `_default` for a format's only extension.
- `writer-passages.json`: one pandoc-types document per extension, with the Markdown `source` it
  was made from where Markdown can state it (converted once with pinned Pandoc 3.14 `-t json`)
  and any options both tools need. Images are data URIs so that no writer needs a file.
- `build_packages.py`: builds `extensions.docx`, `.odt`, `.fodt` and `.epub`; rerun it with
  `python3 -I` after changing it or the `html` passages.

A case file row with `extension_sweep` stands for two cases per format and extension of
`manifest.json`: the bare format name (the default) and the flipped extension (the override).
`tools/xtask/src/extension_cases.rs` expands it. No expected output is checked in; each case is
compared with the pinned reference when it runs.
