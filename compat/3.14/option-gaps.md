# Conversion option gaps

Differences from the pinned Pandoc 3.14 that probes of every option on every text and package writer found on 2026-12-23, and that are still open. `P` stands for both programs. Commands run in `crates/folio-formats/tests/compat/options`; `guide.json` and `skipped-levels.json` are there, and other inputs are given in full. Office output is compared with a shared `--reference-doc`. Differences that have a case are not repeated here: they carry `known_gap` in `cases`, and `xtask next` lists them.

## Folioforge differs

| Route | Command | Difference |
| --- | --- | --- |
| Syntax definitions | `P --syntax-definition=FILE.xml` where a rule enters or includes `##Python` or `##C` | Pandoc uses its own definition of that language; Folioforge leaves the text plain |
| Syntax-highlighting theme files | `P --syntax-highlighting=FILE.theme` for `docx`, `pptx`, `latex`, `beamer`, `typst`, `context`, `ms`, `ansi`, `odt` and `fodt` | Pandoc applies the theme; Folioforge reports that theme files are unsupported by these writers (exit 1) |
| Syntax definitions, jats | `P -t jats --syntax-definition=FILE.xml`, code of the defined language | Pandoc writes `code` with `language`; Folioforge writes `preformat` |
| docx templates | `P guide.json -t docx -B before.html`, also `-A`, `--template` and `default.openxml` in a data directory | Pandoc fills them in; Folioforge ignores them |
| docx, odt, fodt language | `P guide.json -t docx -V lang=de` | Pandoc takes the language from the variable; Folioforge only from the metadata |
| pdf | `P skipped-levels.json -t pdf -N`, also `--top-level-division`, `--incremental`, `--lof` and `--lot` | Folioforge refuses them |
| Template bodies | a template `TEXT $body$` for latex and context | Pandoc wraps the first line with the text before it; Folioforge lays the body out alone. An indented `$body$` also indents code environments |
| Breakable templates | `$~$` in templates for bbcode, dokuwiki, jira, mediawiki, rtf, t2t, xwiki and zimwiki | Pandoc does not wrap; Folioforge does |
| vimdoc | `P guide.json -s -t vimdoc --columns=30`; `$toc$` in a template with `-N` | The title lines wrap elsewhere; entries are indented and numbered differently |
| Extracted media, chunkedhtml | `P --extract-media=DIR -t chunkedhtml` | Pandoc also puts the files in the archive |
| Embedded resources | `<track src="t.vtt">` in HTML; the `DOCTYPE` of slidy and slideous | Folioforge uses `application/octet-stream`; it keeps the line break in the declaration |
| docx pictures | one image under several spellings of its path | Pandoc stores one part for each, Folioforge one for all |
| EPUB media | `.mp4`, `.mp3`, `.pdf` and `.txt` files | Names and media types in the manifest differ (`.mpg4`, `.mpega`, `application/octet-stream`) |
| EPUB with `--sandbox` | document without `lang` | Pandoc ignores the locale and writes `en-US` |
| Terminal escapes in notebooks | `--ipynb-output=all -t plain` with colored output | Pandoc passes the escape character on, Folioforge shows a symbol for it |
| Messages | `P guide.json -t ansi` with display math; other writers too | Folioforge does not warn that TeX math could not be converted |

`--lang` is not an option of Pandoc 3.14; it is Folioforge's own.

## Extraction destination safety

Extraction rejects a FIFO or another nonregular file already in place. The check assumes the destination directory is stable: the path check and write-open of an existing regular target are separate, and the opened handle is checked only after opening. Extraction is not safe in a destination directory subject to concurrent changes by another party; a portable nonblocking, no-follow open is not available in the current dependencies.

## Deliberate limits

These protect the user from untrusted documents and are not to be closed:

- Folioforge does not read files outside the working directory, the directory of the input and the `--resource-path` directories for a document. Pandoc embeds `../FILE` without question.
- Folioforge never uses the network, so remote stylesheets, scripts, templates, images and WebTeX pictures are not fetched.
- Folioforge runs no filters and no Lua, and accepts only listed PDF engines and engine options.
