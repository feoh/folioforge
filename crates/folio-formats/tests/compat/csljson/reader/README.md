# CSL JSON reader tab-option fixture

`tab-options.json` is an independently authored CSL JSON citation with a literal tab only between JSON tokens. Pandoc 3.14 accepts `--tab-stop` and `--preserve-tabs` as no-ops for CSL JSON input; the pinned default, preservation/width-2, and explicit-false/width-8 cases compare the complete Pandoc document.
