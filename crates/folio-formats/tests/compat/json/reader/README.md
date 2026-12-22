# JSON reader tab-option fixture

`tab-options.json` is an independently authored Pandoc JSON document with a literal tab only in insignificant JSON whitespace and an escaped tab in a code-block value. Pandoc 3.14 accepts `--tab-stop` and `--preserve-tabs` as no-ops for JSON input; the pinned default, preservation/width-2, and explicit-false/width-8 cases compare the complete JSON AST.
