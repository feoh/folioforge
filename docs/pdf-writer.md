# PDF writer

Folioforge registers `pdf` as a binary output writer. The CLI makes a PDF if the output path ends in `.pdf` or with `-t pdf`. With an output path ending in `.pdf`, `-t latex`, `beamer`, `context`, `html`, `html5`, `ms` or `typst`, also with extensions, names the intermediate format; any other format exits 4, as does an engine that does not read the format. No Pandoc process is used for conversion.

## Engine routes

The route table follows the Pandoc 3.14 manual:

| Intermediate | Engines | Intermediate writer |
| --- | --- | --- |
| LaTeX | `pdflatex` (default), `xelatex`, `lualatex`, `latexmk`, `tectonic`, `pdflatex-dev`, `lualatex-dev` | `latex` standalone output; sections are numbered only with `--number-sections` |
| Beamer, only with `-t beamer` | the same as for LaTeX | `beamer` standalone output. A slide reads its content as an argument, so code with special characters is written as escaped text instead of a verbatim environment, and only harmless frame options are kept |
| ConTeXt | `context` | `context` standalone output |
| HTML | `weasyprint` (manual default), `prince`, `wkhtmltopdf`, `pagedjs-cli` | `html5` standalone output |
| roff ms | `groff` (manual default), `pdfroff` | `ms` output with the selected engine's hyperlink macros (`groff -ms -Tpdf -e -t -k -KUTF-8`; `pdfroff -ms`) |
| Typst | `typst` | native Typst fragment (the existing adapter does not support standalone mode) |

Pass an engine with `--pdf-engine=NAME`; absolute executable paths are supported. Engines receive fixed argument vectors without a shell, run from a unique private temporary directory, and have a 60-second time limit, a 128 MiB output limit, and bounded retained diagnostics. The output must be a non-empty PDF with a `%PDF-` signature. Temporary intermediates and engine files are removed on success and failure. The source and the images together may have at most 128 MiB, also when only escaping made the text that long. LaTeX-family engines are invoked with shell escape disabled. `pdflatex-dev` and `lualatex-dev` run the next release of LaTeX; everything below that is said of `pdflatex` or `lualatex` holds for them too, and they get the same source.

TeX is told its directory in full. With `-output-directory=.` it looked at every file in the directories above, such as `/tmp`, and failed now and then with `No such file or directory` when another program removed one of them. `latexmk` runs TeX itself and may still do so; it was not installed where this was tested.

## Evidence and limitations

- The pinned Pandoc 3.14 differential case `pdf-writer-ordinary-release-summary` compares extracted text, page count, page size and linked URLs. Differential runs passed with `pdflatex` (the default), `xelatex`, `wkhtmltopdf`, and `groff`. The whole matrix passed with `pdflatex-dev`. A `lualatex` differential attempt was blocked because the reference engine environment lacks LuaLaTeX metrics for `lmroman10-regular`; this is an environment failure, not a Folioforge pass. PDF bytes and engine metadata are intentionally not compared; extraction normalizes whitespace and discards an isolated trailing page-number footer so engine-specific footer policy is not mistaken for document text.
- Local real-engine probes passed for `pdflatex`, `xelatex`, `lualatex`, `wkhtmltopdf`, and `groff`; `pdfinfo` reported one page and retained the fixture's external URL annotation; `pdftotext` retained the fixture's heading, prose and list content. The TeX engines produced Letter pages; HTML and ms produced A4 pages. See `tests/compat/pdf/writer/README.md` for the independently authored fixture and `compat/3.14/CONFORMANCE.md` for the differential contract.
- Process-contract stubs cover exact argv, intermediate extension/content, isolated cwd, success, timeouts and missing-engine diagnostics for every documented engine name. These stubs do not establish compatibility of optional engines.
- Real-engine validation passed in an Ubuntu 24.04 Docker environment for `pdflatex`, ConTeXt, `wkhtmltopdf`, `groff`, and Typst 0.15.1; each completed the pinned differential case, including extracted text, one-page metrics, and the external URL annotation. ConTeXt required `mtxrun --generate` before use. The GitHub Actions workflow provisions the same engine routes and setup, but its first hosted run has not yet been confirmed. `lualatex`'s reference differential remains blocked by missing `lmroman10-regular` metrics. `latexmk`, `tectonic`, `weasyprint`, `prince`, `pagedjs-cli`, `pdfroff`, and commercial engines remain unvalidated.
- For a document without pages, such as one that holds only bibliography records, `pdflatex` leaves an empty file. Like Pandoc, Folioforge then succeeds with empty output. `xelatex` leaves no file, and both programs exit 43. Any other empty or invalid engine result is an error.
- `pdflatex`, `xelatex` and `lualatex` run again as often as Pandoc runs them: up to four times while the log asks for it, three times for a table of contents, and twice for undefined references. The 60-second limit covers all runs together.
- Exit statuses follow Pandoc: 43 when the engine fails and 47 when it is not installed. Refusals and time limits exit 1.
- Intermediate writers are bounded subsets. Raw markup that the intermediate would copy, such as raw TeX for a TeX engine, fails explicitly because the engine would execute it; raw markup of other formats is left out, as in Pandoc. Images and formulas are described below. A missing image is replaced by its description, with a warning. Metadata that does not change the engine's input, such as `references`, is not judged. `--pdf-engine-opt` accepts only the typed safe allowlist `-file-line-error`, `-synctex=0`, and `-synctex=1`, and only for `pdflatex`, `xelatex`, and `lualatex`; each accepted value is appended as exactly one argv element, without a shell. The restrictions are intentional: with the pinned Pandoc 3.14 executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), a probe showed it forwards `-file-line-error` to `weasyprint`, while this implementation rejects that engine/option combination before spawning. Pandoc's raw pass-through therefore does not establish that an option has safe or meaningful semantics on every engine route. No arbitrary engine arguments, paths, output controls, or network-enabling values are accepted. Custom PDF templates and engine-specific stylesheet/variable controls are not implemented. Unsupported template inputs fail rather than being silently ignored. External engines may have their own feature-specific rendering differences.

## Images

Local PNG and JPEG images are accepted with every engine, on Unix only. An engine never gets the name that the document has for an image:

- The TeX engines, ConTeXt and Typst read a copy in their private directory, `image-0.png` for example.
- The HTML engines get the image inside the source, as a `data:` address, so that they need not read files. Each use counts towards the size limit.
- `groff` and `pdfroff` get no image. As in Pandoc, the PDF shows `[IMAGE: description]`, or only the caption of a figure. This holds for images of any other type too. PDF and PostScript images are refused, because groff would open them: its macros for PDF start other programs, and PostScript is a program itself.

With the other engines, an SVG image is refused, because it can name other files. With a LaTeX engine the exit status is 43, as in Pandoc where `rsvg-convert` is not installed; where it is, Pandoc converts the image and Folioforge does not. Remote images are refused. So is a PNG or JPEG image of more than 268,435,456 pixels (16,384 by 16,384, for example), or one whose header gives no size: a small file can declare more pixels than an engine has memory for. `groff` and `pdfroff` open no image and have no such limit.

What was compared with Pandoc on real engines: `pdflatex`, `pdflatex-dev`, `xelatex` and `groff` with the default template, `lualatex` and `lualatex-dev` with a template that does not load `fontspec` (`pdf-writer-lualatex-images`). ConTeXt and `wkhtmltopdf` were compared in CI on Ubuntu 24.04, `wkhtmltopdf` only with `pdf-writer-local-raster-images`.

With Typst, Pandoc makes no PDF of a document with a local image: it names its copy by an absolute path, which Typst looks up below the directory of the document, and exits 43. Folioforge makes the PDF (`pdf-writer-images-with-typst`). With `--pdf-engine-opt=--root=/` for Pandoc, the two PDFs had the same text, images and page picture with Typst 0.15.1; that comparison was made by hand.

For `latexmk`, `tectonic` and `pdfroff` only the source for the engine was compared, and `weasyprint`, `prince` and `pagedjs-cli` were not run.

## Untrusted documents

A PDF engine executes its source, so no text of a document may reach it as a command. Raw markup is refused (raw TeX that is one displayed formula counts as a formula), formulas are parsed and written anew, and `pdf/copied_strings.rs` refuses, drops or rewrites every other string that the intermediate writers copy without escaping. A test puts hostile text into each string position of a document and looks for it in the intermediate source.

Know the limits of this evidence:

- Only `pdflatex` and `xelatex` have been run on hostile documents. For `lualatex`, `latexmk`, `tectonic`, ConTeXt, Typst, `pdfroff` and the HTML engines, only the intermediate source was checked, and `biblatex` was not installed.
- This check is the only protection against reading files. With the TeX Live release it was tested with, `openin_any=p` did not stop `\input` from reading an absolute path.
- An engine runs in its own process group, so Ctrl-C in a terminal does not reach it directly; the time limit ends it.

For documents from people you do not trust, run the conversion in a container or another sandbox as well.

## Formulas for TeX engines

TeX would execute what a document hides in a formula. Folioforge therefore parses each formula with a closed grammar and writes it anew from its own tables (`crates/folio-formats/src/pdf/tex_math.rs`); the source text never reaches the engine. A formula with anything else is refused with exit status 1 and a message that names the command, environment or character. The grammar accepts:

- ASCII letters, digits and ordinary punctuation, `'`, groups, subscripts and superscripts, and the escapes `\{ \} \| \% \& \# \_ \$`;
- Greek letters, relations (also after `\not`), binary operators, arrows, dots and other symbols of LaTeX, `amsmath` and `amssymb`; named operators such as `\sin` and `\lim`; big operators with `\limits` and `\nolimits`; `\operatorname` and `\operatorname*`;
- `\frac`, `\dfrac`, `\tfrac`, `\cfrac`, `\binom` and its variants, `\sqrt` with an optional index, `\overset`, `\underset`, `\stackrel`, `\xrightarrow`, `\xleftarrow`, `\boxed`, phantoms, `\pmod`, `\cancel`, `\bcancel`, `\xcancel`, `\substack`, `\mathop`, `\mathrel`, `\mathbin`; an argument in brackets for the arrows with text; accents, lines, braces and arrows over and under a formula;
- `\mathbb`, `\mathbf`, `\mathcal`, `\mathfrak`, `\mathit`, `\mathnormal`, `\mathrm`, `\mathsf`, `\mathtt`, `\boldsymbol`; `\text`, `\mbox` and `\textbf`, `\textit`, `\textrm`, `\textsf`, `\texttt`, `\textnormal` with plain text, escaped characters and formulas between `$`, but no commands;
- `\left`, `\middle`, `\right` and the sizes from `\big` to `\Biggr` with a fixed set of delimiters; `\,`, `\quad`, `~` and the other fixed spaces; `\displaystyle` and its relatives;
- the environments `matrix`, `pmatrix`, `bmatrix`, `Bmatrix`, `vmatrix`, `Vmatrix`, `smallmatrix`, `cases`, `aligned`, `alignedat`, `gathered`, `split` and `array` (columns `l`, `c`, `r` and `|` only, with `\hline` between rows). `&` and `\\` are allowed only there and in displays, `\\` also with a star or a plain distance such as `[2pt]`. A row may not start with `[` or `*`;
- as a displayed formula of its own, `align`, `alignat`, `eqnarray`, `equation`, `flalign`, `gather`, `multline`, their starred forms and `displaymath`. Raw TeX that is exactly one of these is accepted in the same way, because Markdown reads `\begin{align}` without `$$` as raw TeX;
- `\tag`, `\tag*`, `\label` with a plain name, `\notag` and `\nonumber` directly in a displayed formula.

Not accepted are, among others, `\mathscr`, `\hspace`, `\color`, `\intertext`, `\ref`, `\over`, `\choose`, `\rm` and its relatives, commands in `\text`, other column types, comments, and letters outside ASCII except in text. `\smallsetminus` is left out because it fails in `xelatex` with the default template.

All LaTeX engines accept this. ConTeXt is not LaTeX, so with `context` a formula may hold only the commands of plain TeX, `\frac` and `\sqrt`: Greek letters, common symbols, relations and arrows, big operators, named functions, accents, `\left` and `\right`, sizes and spaces. Every other command, such as `\mathbb`, `\text` or `\begin`, is refused by name, where Pandoc passes it on. Raw TeX is never taken for a formula there. If a displayed formula starts with a bracket, `{}` is written before it; ConTeXt would take the bracket for options and lose its text.

A formula is limited to 64 KiB and 32 levels. A further limit counts how often TeX typesets each part, because nested `\boldsymbol`, `\overrightarrow`, `\phantom` or `\overset` take exponential time.

Formulas may stand in the title, author, abstract and headings, and go with any setting from the command line except some languages, also with an own template or included files: those come from the user, not from the document. In metadata of the document, a few settings could change what the characters of a formula mean and are refused together with formulas, by name: a `documentclass` or `fontfamily` that is not in the lists of `tex_math.rs`, `shorthands` other than `false`, `babeloptions` other than `provide`, and a `classoption` that is not a known option of the common classes, because Babel reads those too.

A language can change formulas: some definitions of Babel declare shorthands or redefine characters and operators. Formulas are therefore accepted only with English, whose definitions do neither, and with the languages that Babel loads from its own data files (Arabic, Chinese, Japanese, Korean, Persian, Russian, Ukrainian and others, but not Hebrew). With every other language, such as French, German or Spanish, a document with formulas is refused, also when the language comes from the command line or from a `lang` attribute in the text. The definitions of those languages were not available where this was tested.

The case `pdf-writer-formula-corpus` compares about 180 everyday formulas with Pandoc under `pdflatex` and `xelatex`, and `pdf-writer-formula-displays` displayed environments, formulas in metadata and headings, and template settings. The cases `pdf-writer-lualatex-formula-corpus` and `pdf-writer-lualatex-formula-displays` do so under `lualatex`, with a template that does not need `luaotfload`. `pdf-writer-context-formulas` is for ConTeXt, which has not been run on it yet. `latexmk` runs `pdflatex` and `tectonic` is a XeTeX; both get the same source as the other LaTeX engines, and neither was installed. A fuzz test checks that what is written holds no control sequence outside the tables.
