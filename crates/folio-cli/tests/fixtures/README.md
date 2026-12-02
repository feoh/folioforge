# Markdown → JSON → HTML pipeline fixture

`markdown-html-roundtrip.md` is an independently authored Folioforge test source, not copied from Pandoc's source or test corpus. It covers a Unicode heading, nested tight list, titled link, inline code containing `<`, and a fenced code block containing literal `<`. The source is distributed under the repository's MIT OR Apache-2.0 license.

`pandoc-3.14-markdown-html-roundtrip.json` is the direct JSON output for that Markdown source from the checksum-pinned Pandoc 3.14 Linux amd64 archive recorded in `compat/3.14/manifest.json` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). It is a reference result, not a runtime dependency. The CLI integration test compares the complete parsed AST with this oracle, then verifies that the JSON→HTML and direct Markdown→HTML routes emit the same fragment.

With `-s`, the same reference emits this AST without the final newline (`pandoc -s -f markdown -t json`); the CLI test pins that byte difference and the semantic equality.
