# Conversion option gaps

Differences from the pinned Pandoc 3.14 that probes of every option on every text and package writer found on 2026-12-23, and that are still open. `P` stands for both programs. Commands run in `crates/folio-formats/tests/compat/options`; `guide.json` and `skipped-levels.json` are there, and other inputs are given in full. Office output is compared with a shared `--reference-doc`.

## Folioforge differs

| Route | Command | Difference |
| --- | --- | --- |
| Highlighting themes, all highlighting writers | `P guide.json -s -t html --syntax-highlighting=FILE.theme` with a KDE JSON theme | Pandoc uses the theme; Folioforge exits 6. A file that is no theme exits 6 in both |
| Syntax definitions | `P --syntax-definition=FILE.xml` where a rule enters or includes `##Python` or `##C` | Pandoc uses its own definition of that language; Folioforge leaves the text plain |
| Syntax definitions, jats | `P -t jats --syntax-definition=FILE.xml`, code of the defined language | Pandoc writes `code` with `language`; Folioforge writes `preformat` |
| Idiomatic highlighting, latex and beamer | `printf 'x[^1]\n\n[^1]: a \`b\`\n' \| P -s -t latex --syntax-highlighting=idiomatic` | Folioforge does not load `fancyvrb` or set `\VerbatimFootnotes` |
| docx templates | `P guide.json -t docx -B before.html`, also `-A`, `--template` and `default.openxml` in a data directory | Pandoc fills them in; Folioforge ignores them |
| docx, odt, fodt language | `P guide.json -t docx -V lang=de` | Pandoc takes the language from the variable; Folioforge only from the metadata |
| docx direction | `P guide.json -t docx -M dir=rtl` | Folioforge leaves out `w:bidi` and `w:rtl` |
| OpenDocument direction | `P skipped-levels.json -s -t opendocument -M dir=rtl` | The automatic paragraph styles are numbered in another order |
| docx numbering | `P skipped-levels.json -t docx -N --shift-heading-level-by=2` | Pandoc numbers from the shallowest shifted level (`0.1`); Folioforge from level one (`0.0.0.1`) |
| pdf | `P skipped-levels.json -t pdf -N`, also `--top-level-division`, `--incremental`, `--lof` and `--lot` | Folioforge refuses them |
| jats and ms templates | `P guide.json -s -t jats -V title=X` | In Pandoc the metadata title wins; in Folioforge the variable does |
| org and rst templates | a template with `$math$`, document without math | Pandoc prints `false`, Folioforge nothing |
| rst includes | `printf '![i](gate.png) x\n' \| P -t rst -A after.html` | A blank line before the included text is missing when the body ends with substitutions |
| Template bodies | a template `TEXT $body$` for latex and context | Pandoc wraps the first line with the text before it; Folioforge lays the body out alone. An indented `$body$` also indents code environments |
| Breakable templates | `$~$` in templates for bbcode, dokuwiki, jira, mediawiki, rtf, t2t, xwiki and zimwiki | Pandoc does not wrap; Folioforge does |
| man metadata | `header-includes: 'raw \`x\`{=html} line'` | Pandoc keeps both spaces |
| Markdown metadata | `P skipped-levels.json -s -t markdown -M n=3` | Pandoc writes `n:`, Folioforge `"n":` |
| vimdoc | `P guide.json -s -t vimdoc --columns=30`; `$toc$` in a template with `-N` | The title lines wrap elsewhere; entries are indented and numbered differently |
| Markdown readers, `-p` | `printf -- '-\titem\n' \| P -p -t native` | Folioforge does not see a list |
| Markdown readers, `--tab-stop=2` | `printf 'T\n\n:   d\n' \| P --tab-stop=2` | Pandoc reads a paragraph, Folioforge a code block |
| Extracted media, chunkedhtml | `P --extract-media=DIR -t chunkedhtml` | Pandoc also puts the files in the archive |
| Malformed citation abbreviations, HTML and native | `P harbour-citations.json -t html --citeproc --csl=harbour-short.csl --citation-abbreviations=harbour-abbreviations-malformed.json` (also `-t native`) | Pandoc exits 24; Folioforge exits 1 |
| Local paths with `?` or `#` | `echo '![q](gate.png?x=1)' \| P -t rtf`; also docx, odt, fodt, fb2, icml, pptx, ipynb and epub | Only `--embed-resources` drops these parts in Pandoc; Folioforge always does and finds the file |
| Missing images | `echo '![q](none.png)' \| P -t ipynb`, also chunkedhtml and pptx | Pandoc exits 99, Folioforge 1 |
| Data URIs as images | `echo '![d](data:image/png;base64,iVBORw0KGgo=)' \| P -t latex`, also typst and icml | Pandoc leaves the image out in latex and writes its bytes in the others |
| Embedded resources | `<track src="t.vtt">` in HTML; the `DOCTYPE` of slidy and slideous | Folioforge uses `application/octet-stream`; it keeps the line break in the declaration |
| docx pictures | one image under several spellings of its path | Pandoc stores one part for each, Folioforge one for all |
| EPUB media | `.mp4`, `.mp3`, `.pdf` and `.txt` files | Names and media types in the manifest differ (`.mpg4`, `.mpega`, `application/octet-stream`) |
| EPUB with `--sandbox` | document without `lang` | Pandoc ignores the locale and writes `en-US` |
| Terminal escapes in notebooks | `--ipynb-output=all -t plain` with colored output | Pandoc passes the escape character on, Folioforge shows a symbol for it |
| Defaults files | `ipynb-output: all` | Pandoc 3.14 accepts no value of this key (exit 64); Folioforge accepts the values of the option |
| Bibliographies | `P -C --bibliography=FILE.txt` | Pandoc exits 4, Folioforge 1 |
| Messages | `P guide.json -t ansi` with display math; other writers too | Folioforge does not warn that TeX math could not be converted |

`--lang` is not an option of Pandoc 3.14; it is Folioforge's own.

## Extraction destination safety

Extraction rejects a FIFO or another nonregular file already in place. The check assumes the destination directory is stable: the path check and write-open of an existing regular target are separate, and the opened handle is checked only after opening. Extraction is not safe in a destination directory subject to concurrent changes by another party; a portable nonblocking, no-follow open is not available in the current dependencies.

## Deliberate limits

These protect the user from untrusted documents and are not to be closed:

- Folioforge does not read files outside the working directory, the directory of the input and the `--resource-path` directories for a document. Pandoc embeds `../FILE` without question.
- Folioforge never uses the network, so remote stylesheets, scripts, templates, images and WebTeX pictures are not fetched.
- Folioforge runs no filters and no Lua, and accepts only listed PDF engines and engine options.
