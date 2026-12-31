# Conversion option gaps

How Folioforge's options differ from those of the pinned Pandoc 3.14 on purpose. Differences that have a case are not all repeated here: in the source repository they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists those that are still open.

## Folioforge differs

| Route | Command | Difference |
| --- | --- | --- |
| Terminal escapes | `-t plain` or `-t ansi` for any document with control characters, such as a notebook with colored output and `--ipynb-output=all` | Pandoc passes the escape character on, Folioforge shows a symbol for it |
| Terminal escapes in messages | a formula with an escape character that cannot be converted, with `--math-method=mathml` | Pandoc passes control characters of the document on to standard error, Folioforge shows a symbol for each; the `--log` file has them in both |

`--lang` is not an option of Pandoc 3.14; it is Folioforge's own.

## Scripts and files that options print

`--completion=bash`, `zsh` and `fish` (and the deprecated `--bash-completion`) print Folioforge's own scripts, made from its own table of options. They share no text with those of Pandoc.

`--print-default-data-file` prints only files that Folioforge contains anyway, and the few parts that make the reference documents complete packages. `folioforge --completion=bash` lists their names.

- The same as in Pandoc, to the byte: the 62 files in `templates/`, `default.csl`, `epub.css` and `odt/manifest.rdf`.
- Made by Folioforge, under the name of Pandoc's: `reference.docx`, `reference.odt` and `reference.pptx`, and their parts in `docx/`, `odt/` and `pptx/`. Exceptions are `odt/manifest.rdf`, which is Pandoc's, and what `LICENSES.md` says under "Default PowerPoint parts". They look different, but the styles and layouts have the names that the writers use. `reference.pptx` has no slides, so `pptx/ppt/slides/`, `pptx/ppt/notesSlides/` and `pptx/docProps/core.xml` are not there.
- Left out, with exit status 97 and the message for an unknown file:
  - `abbreviations`, `translations/`, `docbook-entities.txt` and `MANUAL.txt`: Folioforge has no such files, and does not ship copies of Pandoc's only to print them. The words of `abbreviations` are built into the Markdown reader; `--abbreviations` takes a file with others.
  - `init.lua` and `creole.lua`: Folioforge runs no Lua.
  - `dzslides/template.html`: Folioforge contains only a section of that file.

Like a conversion, `--print-default-data-file` writes no binary file to a terminal, and `-o -` means standard output. Pandoc writes the file to the terminal, and makes a file named `-`.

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
