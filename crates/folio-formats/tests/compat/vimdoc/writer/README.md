# Vimdoc writer fixtures

`independent-probe.json` is a hand-authored Pandoc JSON AST (not produced by a Folioforge reader or round trip). It deliberately gives both headings explicit IDs and links the first paragraph to the second heading, then includes a CJK wide character and a multiline code block. `empty.json` and `raw-html.json` are likewise direct AST fixtures. The raw HTML case records Vimdoc's lossy behavior: Pandoc 3.14 omits the unsupported raw HTML block but keeps following prose.

The fixture structure was authored independently; expected text is checked against the pinned Pandoc 3.14 executable by the repository's `compat writer vimdoc` cases. No Pandoc executable is used by Folioforge at runtime.
