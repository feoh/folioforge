# Verified Markdown, CommonMark and HTML differences

Differences that have a case are not repeated here: they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists them.

`sourcepos` needs more than an adapter change: the readers do not keep original source offsets
across block parsing, inline tokenization and nested containers. Do not infer positions from
normalized text. The exact expected output for a larger input is
`crates/folio-formats/tests/compat/common/reader/sourcepos-probe.expected.json`.
