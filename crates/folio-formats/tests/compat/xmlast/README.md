# XML AST writer fixtures

`writer/ordinary-note.json` is an independently authored compatibility probe, not generated from Pandoc output. It models an original short community-gardening field note (title/audience metadata, quoted prose, emphasis, a practical checklist, and a closing observation). It was written for this repository to exercise ordinary document constructors and metadata in the XML writer; it is not copied from an external document or from a reference conversion.

`writer/empty-document.json` is a hand-authored minimal document with empty metadata, used to test standalone wrapper behavior.

`tests/fixtures/xmlast/all-constructors.xml` is the pinned oracle output for `tests/fixtures/pandoc-1.23.1.2-all-constructors.json`, generated with the Pandoc 3.14 executable.
