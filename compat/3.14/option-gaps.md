# Conversion option gaps

Differences from the pinned Pandoc 3.14 that probes of every option on every text and package writer found on 2026-12-23, and that are still open. `P` stands for both programs. Commands run in `crates/folio-formats/tests/compat/options`; `guide.json` and `skipped-levels.json` are there, and other inputs are given in full. Office output is compared with a shared `--reference-doc`. Differences that have a case are not repeated here: they carry `known_gap` in `cases`, and `xtask next` lists them.

## Folioforge differs

| Route | Command | Difference |
| --- | --- | --- |
| Terminal escapes | `-t plain` or `-t ansi` for any document with control characters, such as a notebook with colored output and `--ipynb-output=all` | Pandoc passes the escape character on, Folioforge shows a symbol for it |

`--lang` is not an option of Pandoc 3.14; it is Folioforge's own.

## Extraction destination safety

Extraction rejects a FIFO or another nonregular file already in place. The check assumes the destination directory is stable: the path check and write-open of an existing regular target are separate, and the opened handle is checked only after opening. Extraction is not safe in a destination directory subject to concurrent changes by another party; a portable nonblocking, no-follow open is not available in the current dependencies.

## Deliberate limits

These protect the user from untrusted documents and are not to be closed:

- Folioforge does not read files outside the working directory, the directory of the input and the `--resource-path` directories for a document. Pandoc embeds `../FILE` without question.
- Folioforge never uses the network, so remote stylesheets, scripts, templates, images and WebTeX pictures are not fetched.
- Folioforge leaves `-B` and `-A` files out of docx, with a warning, unless they are well-formed OpenXML. Pandoc copies any text into `word/document.xml`, which Word then cannot open.
- Folioforge runs no other programs for pictures. If `rsvg-convert` is on `PATH`, Pandoc also stores a PNG of each SVG picture in docx, pptx and other packages.
- Folioforge declares a picture of unknown type in the manifest of odt packages, which Pandoc leaves out although OpenDocument requires it.
- Folioforge runs no filters and no Lua, and accepts only listed PDF engines and engine options.
