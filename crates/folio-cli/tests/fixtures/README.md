# Markdown → JSON → HTML pipeline fixture

`markdown-html-roundtrip.md` is an independently authored Folioforge test source, not copied from Pandoc's source or test corpus. It covers a Unicode heading, nested tight list, titled link, inline code containing `<`, and a fenced code block containing literal `<`. The source is distributed under the repository's MIT OR Apache-2.0 license.

`pandoc-3.14-markdown-html-roundtrip.json` is the direct JSON output for that Markdown source from the checksum-pinned Pandoc 3.14 Linux amd64 archive recorded in `compat/3.14/manifest.json` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). It is a reference result, not a runtime dependency. The CLI integration test compares the complete parsed AST with this oracle, then verifies that the JSON→HTML and direct Markdown→HTML routes emit the same fragment.

With `-s`, the same reference emits this AST without the final newline (`pandoc -s -f markdown -t json`); the CLI test pins that byte difference and the semantic equality.

## External citeproc bibliography fixture

`citeproc-external.expected.txt` is the pinned Pandoc 3.14 output for the inline Markdown input `[@alpha; @beta; @alpha]\n\n[@missing]\n`, `citeproc-external.csl`, and the two local bibliography fixtures `citeproc-external-first.json` and `citeproc-external-last.yaml`. The command below was run with the checksum-pinned Pandoc 3.14 binary from `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; executable SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The warning for the deliberately missing citation is expected on stderr; standard output matches the expected file.

From the repository root:

```sh
printf '[@alpha; @beta; @alpha]\n\n[@missing]\n' | /tmp/pandoc-3.14/bin/pandoc -f markdown -t plain --citeproc --csl=crates/folio-cli/tests/fixtures/citeproc-external.csl --bibliography=crates/folio-cli/tests/fixtures/citeproc-external-first.json --bibliography=crates/folio-cli/tests/fixtures/citeproc-external-last.yaml
```
