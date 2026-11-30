# CommonMark-family writer probe fixture

`ordinary-release-note.json` is an original, synthetic but ordinary release-note document authored for Folioforge's CommonMark-family writer tests. It is not copied or adapted from an external publication; no third-party license or attribution applies. It contains nested emphasis, a task-like list item, a pipe in prose, a link, and inline raw HTML so output behavior can be checked under each profile.

Expected behavior: all profiles retain the heading, nested emphasis, link, prose pipe, and raw HTML. Pandoc 3.14 escapes the task-like `[x]` marker as literal text for all three profiles by default; separate unit coverage verifies that the `task_lists` extension override can opt into task syntax. `commonmark_x` writes raw HTML as a `{=html}` code-span attribute, while `commonmark` and `gfm` emit it directly. Differential conformance cases use `--wrap=none` to isolate format syntax from the separate automatic line-wrapping behavior.

This is a bounded partial writer, not a claim of complete Pandoc 3.14 parity. Only the field-guide route is pinned per profile; many less-common constructors and extension interactions remain unverified, and unsupported block shapes may be omitted. Automatic text wrapping is not implemented by this writer. Keep these writers output-only and do not treat the registered direction as full AST coverage.
