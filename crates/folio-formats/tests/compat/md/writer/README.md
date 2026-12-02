# Pandoc Markdown writer profile probe

`profile-probe.md` is an independently authored, synthetic deployment checklist. It is not taken from an external publication. The companion JSON is its Pandoc JSON AST; each `profile-probe-*.md` file is the direct output of Pandoc 3.14 for that named writer with `--wrap=none`.

Reference executable: official Linux amd64 Pandoc 3.14, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`. Commands used:

```sh
pandoc -f markdown -t json profile-probe.md -o profile-probe.json
pandoc -f json -t markdown --wrap=none profile-probe.json -o profile-probe-markdown.md
pandoc -f json -t markdown --standalone --wrap=none profile-probe.json -o profile-probe-markdown-standalone.md
pandoc -f json -t markdown_strict --wrap=none profile-probe.json -o profile-probe-markdown_strict.md
pandoc -f json -t markdown_mmd --wrap=none profile-probe.json -o profile-probe-markdown_mmd.md
pandoc -f json -t markdown_mmd --standalone --wrap=none profile-probe.json -o profile-probe-markdown_mmd-standalone.md
pandoc -f json -t markdown_phpextra --wrap=none profile-probe.json -o profile-probe-markdown_phpextra.md
pandoc -f json -t markdown_github --wrap=none profile-probe.json -o profile-probe-markdown_github.md
```

The probe covers YAML metadata, a citation, footnote, a fenced Div containing raw HTML, and a pipe table nested in a list. Fragment outputs omit metadata; the two standalone snapshots pin YAML metadata in `markdown` front matter and `markdown_mmd`'s undelimited metadata block. The other three named profiles do not emit metadata under standalone mode with their default extensions. Observed profile differences include the citation marker (unescaped in `markdown`, escaped in the four variants), the footnote reference (`[1]` for `markdown_strict`, `[^1]` for the other formats), the table encoding (indented simple table for `markdown`, HTML table for `markdown_strict`, pipe tables for the other three), and fenced-Div/raw-HTML output (native fenced Div for `markdown`, HTML Divs for `markdown_mmd` and `markdown_phpextra`, omitted Div wrapper for `markdown_github` and `markdown_strict`). `markdown_phpextra` writes the heading identifier; `markdown_github` does not use `gfm` as an alias. Pandoc 3.14 also writes link and image titles verbatim: quotes are not backslash-escaped, and line breaks remain line breaks inside the quoted title. The focused writer test preserves this unusual output rather than normalizing it. These expected outputs are reference evidence, not a claim that Folioforge has registered or implemented these writers.
