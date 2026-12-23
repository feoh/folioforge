# Section and slide option cases

`sections.md`, `lists.md` and `slides.md` were written for Folioforge and are
covered by the repository license. The JSON files are the same documents read
by the pinned Pandoc 3.14 (`-f markdown -t json`), so that both tools receive
identical input.

`compat/3.14/cases/section-options.writer.json` runs them through each writer
that the option affects and through some that ignore it. A survey of every
Pandoc 3.14 output name decided which is which; the result is
`FormatOptions::project_section_options`.
