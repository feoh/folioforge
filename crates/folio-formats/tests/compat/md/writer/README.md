# Pandoc Markdown writer profile probe

`inline-code-attributes-probe.json` isolates a reStructuredText interpreted-text role represented as attributed Pandoc `Code`; its five expected files are direct Pandoc 3.14 outputs and verify that only the standard `markdown` profile emits inline-code attributes by default. It is shaped by the `:ref:` role used in the user-supplied Verawood release-note document, without copying the document. `profile-probe.md` is an independently authored deployment checklist, not copied from an external publication. `field-guide.md` is an independently authored ordinary operations guide, likewise written for this compatibility suite rather than copied from a publication. Each companion JSON file is the direct Pandoc JSON AST; the `field-guide-*.md` and `profile-probe-*.md` files are direct outputs from Pandoc 3.14 for their named writers with `--wrap=none`.

Reference executable: official Linux amd64 Pandoc 3.14, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`. Commands used:

```sh
pandoc -f markdown -t json profile-probe.md -o profile-probe.json
pandoc -f markdown -t json field-guide.md -o field-guide.json
pandoc -f json -t markdown --wrap=none profile-probe.json -o profile-probe-markdown.md
pandoc -f json -t markdown --standalone --wrap=none profile-probe.json -o profile-probe-markdown-standalone.md
pandoc -f json -t markdown_strict --wrap=none profile-probe.json -o profile-probe-markdown_strict.md
pandoc -f json -t markdown_mmd --wrap=none profile-probe.json -o profile-probe-markdown_mmd.md
pandoc -f json -t markdown_mmd --standalone --wrap=none profile-probe.json -o profile-probe-markdown_mmd-standalone.md
pandoc -f json -t markdown_phpextra --wrap=none profile-probe.json -o profile-probe-markdown_phpextra.md
pandoc -f json -t markdown_github --wrap=none profile-probe.json -o profile-probe-markdown_github.md
for format in markdown markdown_strict markdown_mmd markdown_phpextra markdown_github; do
  pandoc -f json -t "$format" --wrap=none field-guide.json -o "field-guide-$format.md"
done
```

The probe covers YAML metadata, a citation, footnote, a fenced Div containing raw HTML, and a pipe table nested in a list. Fragment outputs omit metadata; the two standalone snapshots pin YAML metadata in `markdown` front matter and `markdown_mmd`'s undelimited metadata block. The other three named profiles do not emit metadata under standalone mode with their default extensions. Observed profile differences include the citation marker (unescaped in `markdown`, escaped in the four variants), the footnote reference (`[1]` for `markdown_strict`, `[^1]` for the other formats), the table encoding (indented simple table for `markdown`, HTML table for `markdown_strict`, pipe tables for the other three), and fenced-Div/raw-HTML output (native fenced Div for `markdown`, HTML Divs for `markdown_mmd` and `markdown_phpextra`, omitted Div wrapper for `markdown_github` and `markdown_strict`). `markdown_phpextra` writes the heading identifier; `markdown_github` does not use `gfm` as an alias. Pandoc 3.14 also writes link and image titles verbatim: quotes are not backslash-escaped, and line breaks remain line breaks inside the quoted title. The focused writer test preserves this unusual output rather than normalizing it. These expected outputs are independent Pandoc 3.14 reference evidence. The registered conformance cases exercise each named profile and the standalone metadata outputs for Markdown and MultiMarkdown.

`raw-blocks-and-figures.json` was written for Folioforge. It pins how raw blocks with trailing blank lines, figures and a closing `#refs` div are written by several Markdown writers and by `plain`.
