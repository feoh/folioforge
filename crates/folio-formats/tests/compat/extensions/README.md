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

## Extensions without an observable effect

`compat matrix` runs Pandoc with each extension on and off. A case has `effect_verified` when the
two outputs differ and `no_effect_observed` when they do not. Every extension has a verified effect
in at least one format and direction, except `sourcepos`: Folioforge refuses it on readers, and
`check_sourcepos` checks Pandoc's effect there instead.

Pandoc 3.14 accepts the extensions below in one direction but showed no effect there, in any
format that lists them. Beyond the passages here, each was tried on further
documents with one extension flipped, and the writers also with `-s`, `--toc`, `-N`, `--reference-links`,
`--wrap=preserve` and `--citeproc`. They need no better probe.

- Readers: `element_citations`, `gutenberg`, `native_numbering`, `xrefs_name`, `xrefs_number`.
- Writers: `abbreviations`, `angle_brackets_escapable`, `autolink_bare_uris`,
  `blank_before_blockquote`, `blank_before_header`, `east_asian_line_breaks`, `epub_html_exts`,
  `example_lists`, `ignore_line_breaks`, `implicit_header_references`, `inline_notes`,
  `latex_macros`, `lists_without_preceding_blankline`, `mmd_link_attributes`, `raw_markdown`,
  `rebase_relative_paths`, `short_subsuperscripts`, `sourcepos`, `spaced_reference_links`,
  `styles`, `table_attributes`.

The OPML writer showed no effect for any extension. Elsewhere a format can show none because the
effect needs a second extension that is off by default there (`fenced_code_attributes` in
`markdown_strict` needs `fenced_code_blocks`); a case flips only one.
