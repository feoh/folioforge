# Fixtures for definitions that are used again

These sources were written for this repository and are released under CC0-1.0.
They are not copied from Pandoc or another test suite. Each uses a note, link
target, substitution, attribute, string or YAML alias more than once, or notes
inside notes, in an ordinary amount. They show that the limit on copies
(`docs/resources.md`) does not change such documents.

Each `*.expected.json` is the output of the checksum-pinned Pandoc 3.14 for the
source beside it (`pandoc -f FORMAT -t json`). The cases are in
`compat/3.14/cases/robustness-definitions.reader.json`. Small injected budgets
in `crates/folio-formats/src/registry/repetition_tests.rs` cover expansion
limits without large inputs. The RST excerpt test reads `include-excerpt.txt`.

The cases in `compat/3.14/cases/robustness-limits.reader.json` hold what a limit
or an early end of a search once changed: a code span after a list item that a
backtick runs into, and a Textile paragraph of dashes that was refused.
The `emoji-in-headings` inputs show that Textile spells emoji in identifiers.
`missing-note.html` refers to a note that is not there, which both programs
report.
