# Differences found by the sweep

Inputs that `xtask sweep --pin` wrote. Each is a fixture of this project, shrunk to the part on
which Folioforge differs from pinned Pandoc 3.14, and belongs to a case with a `known_gap` field in
`compat/3.14/cases`. `*.expected.json` is the document that Pandoc 3.14 reads from the input.

When a gap closes, delete `known_gap` and the feature `known-gap` from its case. The input stays
here as its regression test. A sweep does not read this directory.
