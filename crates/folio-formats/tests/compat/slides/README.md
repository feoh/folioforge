# HTML slide writer documents

Original Folioforge-authored documents, stored as Pandoc JSON. They are not
taken from Pandoc's tests. Every case in `compat/3.14/cases/` that uses them
compares output byte for byte with pinned Pandoc 3.14.

- `sections.json`: slide breaks, title slides, pauses, speaker notes.
- `mixed.json`: columns, a rule slide, notes and code in one deck.
- `incremental.json`: lists revealed item by item, and what switches that.
- `attributes.json`: slide, fragment, image and link attributes.
- `survey.json`: nested headings, a rule, notes and links between slides, for
  the default and explicit slide levels. PPTX and Beamer cases use it too.
