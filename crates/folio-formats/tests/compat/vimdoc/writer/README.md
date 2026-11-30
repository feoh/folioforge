# Vimdoc writer fixtures

`independent-probe.json` is a hand-authored Pandoc JSON AST (not produced by a Folioforge reader or round trip). Its first heading has punctuation and a CJK character in both its title and explicit tag; the second heading has an explicit ID and is linked from the first paragraph. The fixture also includes a CJK wide character and a multiline code block. `empty.json`, `raw-html.json`, and `untagged-heading.json` are likewise direct AST fixtures. The untagged heading case verifies that the writer does not invent a help tag; the raw HTML case records Vimdoc's lossy behavior: Pandoc 3.14 omits the unsupported raw HTML block but keeps following prose.

The fixture structure was authored independently; expected text is checked against the pinned Pandoc 3.14 executable by the repository's `compat writer vimdoc` cases. No Pandoc executable is used by Folioforge at runtime.
