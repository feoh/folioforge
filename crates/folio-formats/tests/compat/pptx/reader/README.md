# PPTX reader compatibility fixtures

`ordinary-combined.pptx` is an independently authored synthetic two-slide report, built from literal content with `python-pptx` (no external deck or copied assets) and then repackaged so the first slide's physical part is `slide9.xml` while presentation relationship order remains unchanged. It combines title placeholders, a nested body-placeholder bullet list, a table, an embedded 1×1 PNG, and speaker notes on both slides. The pinned Pandoc 3.14 JSON checks how these features coexist and preserves the slide sequence; individual focused fixtures below isolate the same behavior for diagnosis. The generated report is representative ordinary presentation content, rather than a third-party real-world deck, so provenance and expected output remain reproducible without redistributing external content.

`empty-presentation.pptx` is an independently authored minimal OPC package with a valid office-document relationship and an empty slide list. Pandoc 3.14 emits an empty document; the compatibility case checks that the native reader does too.

`truncated.pptx` is made by truncating the valid ordered-slides package halfway through its bytes. Pandoc 3.14 exits 64 with `Failed to unpack PPTX archive: not enough bytes`; the compatibility case compares that failure with the reader's bounded error path.

`bullet-list.pptx` is an independently authored synthetic OPC package. It is based on Folioforge's minimal ordered-slide test package, whose physical slide filenames deliberately disagree with presentation relationship order; this probe replaces the first slide's two text paragraphs with explicit DrawingML `a:buChar` paragraphs. It checks that adjacent top-level bullet paragraphs group into a Pandoc `BulletList`, a level-1 paragraph nests under the preceding item, and a following level-0 paragraph returns to the outer list, without changing slide order. It does not cover numbered lists, tables, pictures, or notes.

`table.pptx` is an independently generated one-slide Office Open XML presentation containing a 2×2 table. It was authored with `python-pptx` from literal cell text (no external deck or copied assets); its first row is the table header and the second row is the body. `table.expected.json` records the pinned Pandoc 3.14 output, including row/column order and header/body structure.

`notes.pptx` is an independently generated single-slide presentation with two paragraphs in the speaker-notes body placeholder. The expected output confirms Pandoc appends them as a `Div` with class `notes`, after that slide's content; unrelated note placeholders are excluded.

`picture.pptx` is an independently generated presentation containing a single embedded 1×1 PNG picture. Its pinned output checks the image's DrawingML alt text, title and package path. The reader unit test additionally verifies the embedded bytes are registered in the conversion media store with the expected SHA-256 (`e5a003b1c1ff8be3fd1edb6be050f5f4b3bf3c16b75d90205c6857132424f154`).

`placeholders.pptx` is generated with PowerPoint's title-only layout. It checks that the title placeholder maps to a level-2 `Header`.

`body-placeholder.pptx` is generated with PowerPoint's standard title-and-content layout. Its slide body points to placeholder index 1 without an explicit type; the layout points to the master, which identifies index 1 as a body placeholder. The expected Pandoc 3.14 output checks that inherited relationship resolution maps the content to a nested `BulletList`, including a level-1 paragraph whose empty `a:pPr` carries the level.

`layout-conflict.pptx` starts from that independently generated deck but changes layout placeholder index 1 to `type="title"`, conflicting with the master's `type="body"`. Pinned Pandoc 3.14 still reads the slide's content as nested bullets; the compatibility case guards that master placeholder typing wins over a conflicting layout placeholder type.

`master-no-bullets.pptx` removes the bullet markers from the generated master's body-style levels while keeping the same body placeholder paragraphs. Pinned Pandoc emits plain paragraphs (including the nominally nested item), so the case checks that master body-style bullet settings—not placeholder type alone—control list projection.

`title-indexed-placeholder.pptx` removes the standard title shape, then gives the content shape `type="title"` with placeholder index 1. Pinned Pandoc ignores this indexed title placeholder and inserts the ordinary synthetic `Slide 1` heading; the case prevents treating any `type="title"` as the slide title.

`layout-no-bullet.pptx` adds `buNone` at level 1 to the content placeholder's layout `a:lstStyle`, while the master bodyStyle still defines bullets. Pandoc produces a plain paragraph at level 0, a bullet at level 1, and another plain paragraph at level 0. The case checks per-level layout style overrides and fallback to master defaults.

The expected JSON-AST files are from the pinned Pandoc 3.14 Linux amd64 binary (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`; archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). The compatibility route compares each with the same input using `-f pptx -t json`. The fixtures do not cover table styling, merges, or cell lists.
