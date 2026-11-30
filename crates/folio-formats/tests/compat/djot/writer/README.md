# Djot writer probe

`field-guide.json` is an original, ordinary-use garden field note written for this test. It is not adapted from a published source; its text is dedicated to the public domain under CC0 1.0 Universal. No people, organizations, or real locations are represented.

Expected outcomes: a readable paragraph with literal braces escaped; two adjacent attributed spans remain separate; soft breaks remain soft and hard breaks use a forced line break; a nested-list link retains its URL and title; the unsupported citation annotation is omitted while its visible text remains. `minimal.json` emits one plain paragraph; `empty.json` emits a single final newline.

Pinned reference: Pandoc 3.14 according to `compat/3.14/manifest.json`. Local exploratory checks used the installed Pandoc 3.11 and are not a substitute for the pinned differential run.
