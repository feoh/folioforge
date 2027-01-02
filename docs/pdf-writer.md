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
| roff ms | `groff` (manual default), `pdfroff` | `ms` output with the selected engine's hyperlink macros (`groff -ms -Tpdf -e -t -k -KUTF-8`; `pdfroff -ms -mpdfmark -mspdf -e -t -k -KUTF-8`) |
| Typst | `typst` | native Typst fragment (the existing adapter does not support standalone mode) |

Pass an engine with `--pdf-engine=NAME`; absolute executable paths are supported. Engines receive fixed argument vectors without a shell, run from a unique private temporary directory, and have a 60-second time limit, a 128 MiB output limit, and bounded retained diagnostics. The output must be a non-empty PDF with a `%PDF-` signature. Temporary intermediates and engine files are removed on success and failure. The source and the images together may have at most 128 MiB, also when only escaping made the text that long. LaTeX-family engines are invoked with shell escape disabled. `pdflatex-dev` and `lualatex-dev` run the next release of LaTeX; everything below that is said of `pdflatex` or `lualatex` holds for them too, and they get the same source.

TeX is told its directory in full, also through `latexmk -outdir`. With `-output-directory=.` TeX looked at every file in the directories above, such as `/tmp`, and failed now and then with `No such file or directory` when another program removed one of them. A trace of `latexmk` 4.83 showed no look at other files in `/tmp`, with or without that option.

`wkhtmltopdf` gets the size of the page and its margins as options, as from Pandoc: `papersize`, `margin-top` and its relatives, or 1.25 inches (1.2 at the bottom). A value that is not a plain number with a unit is not passed on.

## When an engine fails or leaves something out

- If a LaTeX engine fails, the message has the first error of its log and the line of the source, as from Pandoc, not the whole log. For a character that `pdflatex` cannot print, a font or a TeX package that is not installed, and `lualatex` without `luaotfload`, it also says what to do. For another error, run Folioforge with `-t latex -s` and look at that line.
- XeTeX and LuaTeX succeed if a font lacks a character, and leave it out. A warning names these characters, like Pandoc's `Missing character`, but one for all of them, with the options that help. It is given for the LaTeX engines that leave a log, which Tectonic does not.
- In both cases the advice names installed fonts that have the characters, if there are any: `fc-list` of fontconfig is asked, without a shell and for at most 5 seconds. It gets only the code points. It runs only when there is such a problem; without it the advice says `FONT`.
- If an engine is not installed, the message lists the ones that are.

## Evidence and limitations

- The pinned Pandoc 3.14 differential case `pdf-writer-ordinary-release-summary` compares extracted text, page count, page size and linked URLs. Differential runs passed with `pdflatex` (the default), `xelatex`, `wkhtmltopdf`, and `groff`. The whole matrix passed with `pdflatex-dev`. The next section lists the other engines. PDF bytes and engine metadata are intentionally not compared; extraction normalizes whitespace and discards an isolated trailing page-number footer so engine-specific footer policy is not mistaken for document text.
- Local real-engine probes passed for `pdflatex`, `xelatex`, `lualatex`, `wkhtmltopdf`, and `groff`; `pdfinfo` reported one page and retained the fixture's external URL annotation; `pdftotext` retained the fixture's heading, prose and list content. The TeX engines produced Letter pages; HTML and ms produced A4 pages. See `tests/compat/pdf/writer/README.md` for the independently authored fixture and `compat/3.14/CONFORMANCE.md` for the differential contract.
- Process-contract stubs cover exact argv, intermediate extension/content, isolated cwd, success, timeouts and missing-engine diagnostics for every documented engine name. These stubs do not establish compatibility of optional engines.
- All cases for the engine passed on Ubuntu 24.04 with `lualatex` (default template), `latexmk` 4.83, ConTeXt 2023.05.05, `weasyprint` 61.1, `wkhtmltopdf` 0.12.6 and `pdfroff` of groff 1.23, also with Tectonic 0.17.0 and with `pagedjs-cli` 0.4.3 on Arch Linux, and locally with `pdflatex`, `xelatex`, `groff` and Typst 0.15.1. The CI job for PDF engines runs all of these but Tectonic, which downloads its packages while it runs, and `pagedjs-cli`, which needs a browser. `prince` is not free and was never run; it gets the same source as `weasyprint`, and the same arguments as from Pandoc. ConTeXt needs `mtxrun --generate` before its first use.
- For a document without pages, such as one that holds only bibliography records, `pdflatex` leaves an empty file. Like Pandoc, Folioforge then succeeds with empty output. `xelatex` leaves no file, and both programs exit 43. Any other empty or invalid engine result is an error.
- `pdflatex`, `xelatex` and `lualatex` run again as often as Pandoc runs them: up to four times while the log asks for it, three times for a table of contents, and twice for undefined references. The 60-second limit covers all runs together.
- Exit statuses follow Pandoc: 43 when the engine fails and 47 when it is not installed. Refusals and time limits exit 1.
- Raw markup that the intermediate would copy, such as raw TeX for a TeX engine, fails explicitly because the engine would execute it; raw markup of other formats is left out, as in Pandoc. Images and formulas are described below. A missing image is replaced by its description, with a warning. Metadata that does not change the engine's input, such as `references`, is not judged. `--pdf-engine-opt` accepts only the typed safe allowlist `-file-line-error`, `-synctex=0`, and `-synctex=1`, and only for `pdflatex`, `xelatex`, and `lualatex`; each accepted value is appended as exactly one argv element, without a shell. The restrictions are intentional: with the pinned Pandoc 3.14 executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), a probe showed it forwards `-file-line-error` to `weasyprint`, while this implementation rejects that engine/option combination before spawning. Pandoc's raw pass-through therefore does not establish that an option has safe or meaningful semantics on every engine route. No arbitrary engine arguments, paths, output controls, or network-enabling values are accepted. Custom PDF templates and engine-specific stylesheet/variable controls are not implemented. Unsupported template inputs fail rather than being silently ignored. External engines may have their own feature-specific rendering differences.

## Images

Local PNG, JPEG and SVG images are accepted with every engine, and PDF images with the LaTeX engines, ConTeXt and Typst, on Unix only. An engine never gets the name that the document has for an image:

- The TeX engines, ConTeXt and Typst read a copy in their private directory, `image-0.png` for example.
- The HTML engines get the image inside the source, as a `data:` address, so that they need not read files. Each use counts towards the size limit.
- `groff` and `pdfroff` get no image. As in Pandoc, the PDF shows `[IMAGE: description]`, or only the caption of a figure. This holds for images of any other type too. PDF and PostScript images are refused by their names, because groff would open them: its macros for PDF put the name into commands of a shell, for which Pandoc turns the safety of groff off, and PostScript is a program itself.

Remote images are refused. So is a PNG or JPEG image of more than 268,435,456 pixels (16,384 by 16,384, for example), or one whose header gives no size: a small file can declare more pixels than an engine has memory for. `groff` and `pdfroff` open no image and have no such limit.

### SVG images

For the LaTeX engines and ConTeXt, `rsvg-convert` turns an SVG image into a PDF image, with the arguments that Pandoc uses. Typst and the HTML engines draw SVG images themselves. Like Pandoc, Folioforge converts for a LaTeX engine only if it is the default one or given by its bare name, such as `--pdf-engine=xelatex`: with a path, without `rsvg-convert`, or if the image cannot be converted, the exit status is 43. With ConTeXt given as a path Pandoc prints a box with the name of a temporary file; Folioforge converts the image.

An SVG image can include files, load images and stylesheets from anywhere, run scripts, and repeat its parts without end. With `rsvg-convert` alone, `xi:include` printed the text of a file beside the image. No program therefore gets the image as it is. `pdf/svg.rs` parses it and writes it anew:

- only elements of a fixed list that draw something, without scripts, animations, `foreignObject`, and elements of other namespaces;
- references only to parts of the same image (`#name`), `http`, `https` and `mailto` links on text and shapes, and PNG or JPEG images inside a `data:` address, which count towards the pixel limit;
- stylesheets and `style` attributes only as plain rules with known functions; rules that start with `@` are left out;
- no document type. Entities that it declares with a value are replaced, and one that names a file is an error.

A warning says how many visible parts were left out. A compressed image (`.svgz`, or `.svg` with such content) is unpacked first, and only the text written anew goes on. What it unpacks to counts like another image: at most 32 MiB for one image and 128 MiB for all images of a document, both counted while unpacking. A file may have up to 1,000 gzip members, which are read as one text. Compressed data that is damaged, cut off, compressed twice or followed by other data is refused. The image is also refused if it is not UTF-8, nests deeper than 128 elements, has an element with more than 1,000 attributes, has more than 600,000 elements and pieces of text (the white space between two elements is one), has a canvas of more than 67,108,864 pixels (8,192 by 8,192) or a size that is no plain length, if its parts refer to each other in a circle, or if `use`, patterns, markers and the like repeat them more than 400,000 times. Of several elements with the same identifier the first one keeps it. References of more than 1,000 bytes are left out. Indented drawings of 50,000 paths, labels or repeated symbols are accepted. Rules may not change the size of the first element. `rsvg-convert` runs without a shell in the private directory, on generated names, within the time limit of the engine and, on Linux, with at most 2 GiB of memory; Typst and the HTML engines may use 4 GiB there, with all processes they start. On other systems only the limits on the image hold.

Twenty-five hostile images with addresses of files and of a local server in every place that can hold one were converted under `strace` with `pdflatex`, `xelatex`, ConTeXt, Typst, `weasyprint`, `wkhtmltopdf` and `pagedjs-cli`: no program looked at one of the files or connected to the server. The same trace shows that each of these programs, or `rsvg-convert` before it, opens the file when it gets such an image or address directly.

The count of repeated parts is meant to be higher than what is drawn, not exact: an element counts as painted with every pattern, gradient and marker that it, anything around it or a rule could give it. A test compares the count with a small renderer of its own on random images with patterns, markers, masks, rules and inherited values. That is no proof for every program and every image. The second line of defence are the limits of time and memory above: they stop a program that draws more than was counted. Of 54,435 SVG files on an Arch Linux system none was refused for its parts; 21 copies of three drawings with a canvas of 51,500 by 51,500 were, and 5 files that are no valid XML. 3,000 of the files were drawn by `rsvg-convert` before and after: all that it can draw looked the same, pixel by pixel, except one that holds another SVG image in a `data:` address, which is left out with a warning.

### PDF images

The LaTeX engines, ConTeXt and Typst show one page of a PDF image: the first one, or with a LaTeX engine the one that the attribute `page` names, as in `![](a.pdf){page=2}`. Pandoc passes this attribute on only for LaTeX, too. An image counts as PDF by its content, so the name need not end in `.pdf`; Pandoc exits 43 for a name without an ending.

No engine gets the PDF file of the document. `pdf/pdf_page.rs` parses it and writes a new one that holds the page and what it draws with:

- Dictionaries get only keys of a fixed list, which describe forms, images, fonts, colors, patterns, shadings, functions and graphics states. Actions, JavaScript, links and other annotations, forms to fill in, attached files, metadata, references to pages of other files (`/Ref`), OPI, halftones and alternate images are not in it and are left out without a warning. The look of annotations is lost in Pandoc too.
- Names, numbers and strings are written anew. Only the data of streams are copied. No engine looks for files or commands in them.
- Resources, boxes and the rotation that the page takes from the page tree are written into it. ConTeXt does not look for inherited resources, so with Pandoc such a page loses its text there (`pdf-writer-context-pdf-image-with-inherited-resources`).
- Object streams are unpacked, and the new file has none.

Refused, with exit status 43 for a LaTeX engine, is a file

- that is encrypted, also with an empty password. Of the LaTeX engines only pdfTeX decrypts such a file;
- with a stream whose data are in another file, a PostScript part, an unknown filter, or a name with one of `<>[]{}%` or a control character, which ConTeXt would write into its output unescaped;
- whose cross-reference table or objects are damaged. Some engines repair such files;
- with a page larger than 16,300 points or further than 1,000,000 from the origin, objects nested deeper than 64 or a chain of more than 300, a page tree that is a circle or deeper than 64, a name of more than 127 bytes or a string of more than 32,767. Given the original file with a circular page tree, `xelatex` and `lualatex` run without end;
- that takes too much work. The bytes that are read, unpacked and written count like those of other images, at most 128 MiB for all images of a document. The streams that draw the page count with their unpacked size each time the page names them, because some engines unpack and join them.

The TeX engines and ConTeXt may use 4 GiB of memory, like the engines that draw SVG images.

Other engines and types:

- `weasyprint` and `wkhtmltopdf` show nothing for the `embed` element that Pandoc writes for a PDF image, and say nothing about it. `prince` and `pagedjs-cli` were not tried. PDF images are refused with all four.
- PostScript images (`.eps`, `.ps`) are refused with every engine, because they are programs. `xelatex` and ConTeXt start Ghostscript for them, also without shell escape. `pdflatex` and `lualatex` cannot read them: LaTeX runs `repstopdf`, a script that starts Ghostscript, for which Folioforge would have to allow shell escape.

Fifty-one hostile files were converted under `strace` with `pdflatex`, `xelatex`, `lualatex`, `latexmk`, ConTeXt and Typst. They hold actions of six kinds, attached and referenced files, streams in other files and behind addresses, fonts and character maps named like files and commands, names and strings that try to end what holds them, circles, deep chains and data that unpack to 1 GiB. No program opened one of the named files, connected anywhere or started another program than usual. In the same trace each of the three TeX programs is seen to open the file when its source names it. One file with 50,000 forms ran into the time limit with `xelatex`. Images that unpack to 100 MiB, and 1,000 uses of an image of 30 MB, needed at most 5 seconds and 430 MB.

Of 613 PDF files on an Arch Linux system one was refused, whose table is damaged. The first pages of the others look the same after writing them anew, pixel by pixel at 50 dpi, and have the same text. 54 of them from different packages were also compared as images in a document: with `pdflatex`, `latexmk` and Typst all were the same as from Pandoc, and so were those that Pandoc can convert with `xelatex` (52), `lualatex` (53) and ConTeXt (53). Folioforge converted the others, too.

### Comparison

What was compared with Pandoc on real engines: `pdflatex`, `pdflatex-dev`, `xelatex` and `groff` with the default template, `lualatex` and `lualatex-dev` with a template that does not load `fontspec` (`pdf-writer-lualatex-images`), and those of the list above. With `wkhtmltopdf` Pandoc draws an icon for a missing image and loses its description; Folioforge prints it (`pdf-writer-missing-image-with-wkhtmltopdf`).

With Typst given as a path, Pandoc makes no PDF of a document with a local image: it names its copy by an absolute path, which Typst looks up below the directory of the document, and exits 43. With the bare name `typst` it works, and both programs give the same (`pdf-writer-images-with-typst-by-name`). Folioforge makes the PDF (`pdf-writer-images-with-typst`). With `--pdf-engine-opt=--root=/` for Pandoc, the two PDFs had the same text, images and page picture with Typst 0.15.1; that comparison was made by hand.

## Untrusted documents

A PDF engine executes its source, so no text of a document may reach it as a command. Raw markup is refused (raw TeX that is one displayed formula counts as a formula), formulas are parsed and written anew, and `pdf/copied_strings.rs` refuses, drops or rewrites every other string that the intermediate writers copy without escaping. A test puts hostile text into each string position of a document and looks for it in the intermediate source.

Know the limits of this evidence:

- Apart from SVG and PDF images, only `pdflatex` and `xelatex` have been run on hostile documents. For `lualatex`, `latexmk`, `tectonic`, ConTeXt, Typst, `pdfroff` and the HTML engines, only the intermediate source was checked, and `biblatex` was not installed.
- This check is the only protection against reading files. With the TeX Live release it was tested with, `openin_any=p` did not stop `\input` from reading an absolute path.
- An engine runs in its own process group, so Ctrl-C in a terminal does not reach it directly; the time limit ends it.

For documents from people you do not trust, run the conversion in a container or another sandbox as well.

## Formulas for TeX engines

TeX would execute what a document hides in a formula. Folioforge therefore parses each formula with a closed grammar and writes it anew from its own tables (`crates/folio-formats/src/pdf/tex_math.rs`); the source text never reaches the engine. A formula with anything else is refused with exit status 1 and a message that names the command, environment or character. The grammar accepts:

- letters, digits, signs and symbols of Unicode, such as `α` and `≤`, but no invisible characters; `'`, groups, subscripts and superscripts, and the escapes `\{ \} \| \% \& \# \_ \$`;
- Greek letters, relations, binary operators, arrows, dots and other symbols of LaTeX, `amsmath` and `amssymb`; named operators such as `\sin` and `\lim`; big operators with `\limits` and `\nolimits`; `\operatorname` and `\operatorname*`; `\not` before a character, symbol or group;
- `\frac`, `\dfrac`, `\tfrac`, `\cfrac`, `\binom` and its variants, `\sqrt` with an optional index, `\overset`, `\underset`, `\stackrel`, `\xrightarrow`, `\xleftarrow`, `\boxed`, phantoms, `\pmod`, `\cancel`, `\bcancel`, `\xcancel`, `\substack`, `\mathop`, `\mathrel`, `\mathbin`; an argument in brackets for the arrows with text; `\genfrac`, `\sideset`, `\overunderset`, `\buildrel`, `\root … \of`, `\mathchoice`, `\pmb`; accents, lines, braces and arrows over and under a formula;
- `\over`, `\atop`, `\choose`, `\brack`, `\brace`, `\above`, and `\overwithdelims` and `\atopwithdelims`. They split the group they stand in, and groups are written as they are read, so that they split the same as from Pandoc;
- the alphabets `\mathbb`, `\mathbf`, `\mathcal`, `\mathfrak`, `\mathit`, `\mathnormal`, `\mathrm`, `\mathsf`, `\mathtt`, `\boldsymbol`, the old `\rm`, `\bf`, `\it`, `\cal`, `\sf`, `\tt`, `\sl`, `\sc`, `\mit`, which hold to the end of their group, and those of `unicode-math`, such as `\mathscr`, `\mathup` and `\symbf`;
- `\color`, `\textcolor`, `\colorbox` and `\fcolorbox` with one of the 19 colors that `xcolor` knows by name without options;
- spaces and boxes with plain distances, which are a number and a unit: `\hspace`, `\vspace`, `\kern`, `\hskip`, `\mkern`, `\mskip`, `\mspace`, `\rule`, `\raisebox`, `\framebox` and `\makebox`;
- text in `\text`, `\mbox`, `\hbox`, `\fbox`, `\emph`, `\textbf` and their relatives. It may hold groups, these commands again, formulas between `$` or `\(` and `\)`, `\ensuremath`, accents on one or two letters, switches of font and size, and named characters such as `\ss`, `\S` and `\ldots`;
- `\href` to an `http`, `https` or `mailto` address, and `\url` in text. With other schemes `hyperref` opens files and starts programs;
- `\ref`, `\eqref` and `\pageref` with a plain name;
- comments, and macros that the formula defines itself (see below);
- `\left`, `\middle`, `\right` and the sizes from `\big` to `\Biggr` with a fixed set of delimiters; `\,`, `\quad`, `~` and the other fixed spaces; `\displaystyle` and its relatives;
- the environments `matrix`, `pmatrix`, `bmatrix`, `Bmatrix`, `vmatrix`, `Vmatrix`, `smallmatrix`, `cases`, `aligned`, `alignedat`, `gathered`, `split`, `subarray` and `array` (columns `l`, `c`, `r`, `p{…}`, `|`, `@{…}` and `*{…}{…}`), with `\hline`, `\cline`, `\multicolumn` and `\hdotsfor`. A column `p` holds text. `&` is allowed only there and in displays, `\\` also between the lines of a formula, with a star or a plain distance such as `[2pt]`. `\\` and `\begin` would take a `[` or `*` at the start of a row for an argument, so that `{}[` and `{*}` are written;
- as a formula of its own, `align`, `alignat`, `eqnarray`, `equation`, `flalign`, `gather`, `multline`, their starred forms and `displaymath`. Raw TeX that is exactly one of these is accepted in the same way, because Markdown reads `\begin{align}` without `$$` as raw TeX;
- `\tag`, `\tag*`, `\label` with a plain name, `\notag`, `\nonumber`, `\eqno` and `\leqno` directly in a displayed formula; `\intertext` and `\displaybreak` in `align`, `alignat`, `flalign` and `gather`.

The engine never gets a definition. `\def` with plain parameters, `\let`, `\newcommand`, `\renewcommand` and `\providecommand` are carried out in `pdf/tex_math/macros.rs`, with the groups of TeX, and the result is parsed like any other source. Macros may add 1,000 bytes to a formula and 16 more for each byte of it, so that one that calls itself ends with an error. TeX, and so Pandoc, never ends there. Comments are removed there too.

Not accepted are, with the reason:

- `\gdef`, `\global`, and definitions inside of an environment or between `\left` and `\right`: they last longer or shorter than the formula shows. Definitions with text between the parameters, and `\newcommand` for a name that exists, which is an error in LaTeX;
- colors by numbers or expressions such as `red!50`: `xcolor` computes them, and they are more than a name;
- distances that stretch (`plus`, `minus`), are computed or name a length such as `\textwidth`;
- `\char`, `\mathchar`, `\symbol`, `\vrule`, `\hbox to`, `\noalign` and `\cr`: TeX scans numbers, words or rows after them without an end that could be checked;
- `\verb`, `\footnote`, `\parbox`, `minipage` and `tabular`, which hold more than a formula and its text;
- `\\` inside of a group or of `\text`, and a few commands that print the wrong character in a formula, such as `\ss` outside of text;
- what Pandoc's template does not define either, such as `\bm`, `\ce`, `\num`, `dcases` and `\llbracket`. Pandoc exits 43 there.

`\mathscr` and the other names of `unicode-math`, and most characters outside ASCII, are only for the engines that read Unicode. `pdflatex` ends with the error that it gives with Pandoc, and exit status 43; `xelatex` does so at `\smallsetminus`. A few characters print as others in a formula with `pdflatex`, also from Pandoc: `90°` becomes `90ř` and `x × y` becomes `xÖy`. In `\text` they are right.

All LaTeX engines get the same source. ConTeXt is not LaTeX, so with `context` a formula may hold only the commands that ConTeXt defines with the same meaning; each was tried. These are most symbols, relations and arrows, operators, accents, fractions, binomials, roots, delimiters, `\overset` and its relatives, `\mathbb`, `\mathbf`, `\mathcal`, `\mathfrak`, `\mathit`, `\mathrm`, `\mathtt`, `\boldsymbol`, and `\text` and `\mbox` without commands and the character `|`. Characters outside ASCII, comments, `\def` and `\let` are accepted as well. `\hspace` prints its argument there, and `\(` in text, `\sp` and `\rm` mean something else, so that they are refused. Environments, `\tag`, `\operatorname`, `\cancel`, `\mathsf` and a few symbols are not defined there: Pandoc passes them on and exits 43, Folioforge refuses them by name. It also refuses symbols that ConTeXt prints as a question mark (`\backprime`, `\bigstar`, `\digamma`, `\pitchfork`, `\subseteqq`, `\supseteqq`) or turns round (`\circlearrowleft`, `\ntriangleleft` and their counterparts), and `\xrightarrow` with text below. Raw TeX is never taken for a formula there. ConTeXt takes a bracket after a large operator, as in `\sum [f(x)]`, for options and loses its text, and it extends an alphabet without braces, as in `\mathbb R x`, to the rest of the formula. Pandoc's PDF shows that; Folioforge writes `{}` before the bracket and braces around the letter (`pdf-writer-context-formulas-that-lose-text`). If a displayed formula starts with a bracket, `{}` is written before it; ConTeXt would take the bracket for options and lose its text.

A formula is limited to 64 KiB and 32 levels. A further limit counts how often TeX typesets each part, because nested `\boldsymbol`, `\pmb`, `\overrightarrow`, `\phantom` or `\overset` take exponential time. It also counts what `@{…}` puts into each row of an array. The slowest formula within the limits that was found took 51 seconds with `xelatex` (30 nested `\overbracket` around 40,000 letters) and then failed; the time limit of the engine ends longer ones.

Formulas may stand in the title, author, abstract and headings, and go with any setting from the command line except some languages, also with an own template or included files: those come from the user, not from the document. In metadata of the document, a few settings could change what the characters of a formula mean and are refused together with formulas, by name: a `documentclass` or `fontfamily` that is not in the lists of `tex_math.rs`, `shorthands` other than `false`, `babeloptions` other than `provide=*` and `provide*=*`, and a `classoption` that is not a known option of the common classes, because Babel reads those too.

A language can change formulas, because its definition in Babel can make characters into commands (shorthands) and redefine operators. Formulas are therefore accepted only with languages that were compared with Pandoc (`pdf/math_languages.rs`), for the main language and for `lang` attributes in the text. These are English, all languages that the template loads from the data files of Babel (Arabic, Chinese, Hebrew, Japanese, Korean, Persian, Russian, Ukrainian and others), and these with a definition of their own: Afrikaans, Albanian, Basque, Breton, Bulgarian, Catalan, Croatian, Czech, Danish, Dutch, Esperanto, Estonian, Finnish, French, Friulan, German, Greek, Hindi, Hungarian, Icelandic, Interlingua, Irish, Italian, Latin, Latvian, Lithuanian, Norwegian, Occitan, Piedmontese, Polish, Portuguese, Romanian, Romansh, Northern Sami, Scottish Gaelic, Serbian, Slovak, Slovenian, Spanish, Swedish, Turkish, Vietnamese and Welsh. A tag that the writer does not know, such as `sw`, loads nothing and is accepted too. Babel needs the files of the language, for example the package `texlive-lang-german`; without them both programs exit 43.

Every other combination is refused, also when the language comes from the command line:

- **Galician.** Its definition makes the point a command in formulas, which prints nothing when shorthands are off: `p < 0.05` becomes `p < 005` in Pandoc's PDF. With `xelatex` and `lualatex` it also prints `\lim` as `l1m`.
- **Any language with a definition of its own, if shorthands are on.** The default template writes `shorthands=off` unless `shorthands` is set. With `-V shorthands=true`, or an own template without `shorthands=off`, text in a formula such as `"a` turns into `ä` or stops the engine. Folioforge looks for the option in the source that the engine gets. English and the languages from data files are not affected.
- **Greek with `pdflatex` or `latexmk`, if the text of a formula has Latin letters,** as in `\text{avg}` or `\tag{A}`. pdfTeX prints Greek letters instead and leaves out `v`. `xelatex` and `lualatex` print the text as it is.
- **Hungarian, if the text of a formula has a backtick.** Babel makes it a command even with shorthands off, and Pandoc exits 43. With `xelatex` and `lualatex` a backtick outside of text would work, but is refused too. If the engine is given by its path, quotation marks in the text around formulas stop it in both programs, because they are written as ` ``b'' `. With a bare name such as `xelatex`, and for ConTeXt, quotation marks and dashes are written as characters, as in Pandoc.

The last two hold for the whole document, also if the formula stands outside of the part in that language. Spanish prints names of operators in Spanish (`lím`, `máx`, `mód`), as from Pandoc. In Latvian, numbered displays such as `align` stop the engine in both programs.

This was compared on TeX Live 2023 with Babel 24.1: 488 formulas in each language, as the main language and in a part of an English document, with `pdflatex`, `xelatex` and `lualatex`, and 1,400 formulas of random punctuation. Text and page pictures were the same as from Pandoc. Other releases of these definitions were not tried. The cases `pdf-writer-formulas-in-languages` and `pdf-writer-formulas-in-hebrew` need no language packages: the first one tells Babel to use its data files (`babeloptions=provide*=*`), so no case loads the definitions themselves.

The case `pdf-writer-formula-corpus` compares about 180 everyday formulas with Pandoc under `pdflatex` and `xelatex`, and `pdf-writer-more-formulas` 75 more with the commands of later lists, `pdf-writer-unicode-formulas` those for engines that read Unicode, and `pdf-writer-formula-displays` displayed environments, formulas in metadata and headings, and template settings. The cases `pdf-writer-lualatex-formula-corpus` and `pdf-writer-lualatex-formula-displays` do so under `lualatex`, with a template that does not need `luaotfload`. `pdf-writer-context-formulas` and `pdf-writer-context-more-formulas` are for ConTeXt; 150 random documents with five formulas each also had the same text there as from Pandoc. `latexmk` and `tectonic` get the same source as the other LaTeX engines and passed both corpora. `pdf-writer-context-unicode-formulas` has characters and macros for ConTeXt. Beyond the cases, about 900 formulas were compared by hand with `pdflatex`, `xelatex`, `lualatex` and ConTeXt, also as pictures. A fuzz test checks, without the parser, that what is written holds no control sequence outside the tables and only plain names, numbers and addresses as their arguments. 3,116 hostile formulas, which hide a file, a program or an address in every new place, were tried: 60 were accepted, all of them `\let\q=` with a dangerous command, which is then not written. A trace of `pdflatex`, `xelatex`, `lualatex` and ConTeXt on these showed no look at the file, no other program and no connection.
