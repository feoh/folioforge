# DOCX writer compatibility fixture

`ordinary-subset.json` is a small Pandoc JSON AST authored by hand for this writer compatibility case; it was not generated with Folioforge or Pandoc. It covers an ordinary paragraph, a level-one heading, strong and emphasis inlines, a simple bullet list, and one ordinary decimal ordered list. Metadata is deliberately empty because the bounded writer does not currently serialize document metadata.

The pinned Pandoc 3.14 oracle receives this fixture as JSON and writes DOCX. The compat runner compares the resulting ZIP package structurally without package-part exclusions.
