# Known gaps

Inputs on which Folioforge still differs from pinned Pandoc 3.14. Each belongs to a case with a
`known_gap` field in `compat/3.14/cases`; see `compat/3.14/CONFORMANCE.md`. All inputs were written
for this project. `*.expected.json` is the document that Pandoc 3.14 reads from the input.

When a gap closes, delete `known_gap` from its case. The input stays here as its regression test.
