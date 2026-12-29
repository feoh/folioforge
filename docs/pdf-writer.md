# PDF writer

Folioforge registers `pdf` as a binary output writer. The CLI makes a PDF if the output path ends in `.pdf` or with `-t pdf`. With an output path ending in `.pdf`, `-t latex`, `beamer`, `context`, `html`, `html5`, `ms` or `typst`, also with extensions, names the intermediate format; any other format exits 4, as does an engine that does not read the format. No Pandoc process is used for conversion.

## Engine routes

The route table follows the Pandoc 3.14 manual:

| Intermediate | Engines | Intermediate writer |
| --- | --- | --- |
| LaTeX | `pdflatex` (default), `xelatex`, `lualatex`, `latexmk`, `tectonic` | `latex` standalone output; sections are numbered only with `--number-sections` |
| Beamer, only with `-t beamer` | the same as for LaTeX | `beamer` standalone output. A slide reads its content as an argument, so code with special characters is written as escaped text instead of a verbatim environment, and only harmless frame options are kept |
| ConTeXt | `context` | `context` standalone output |
| HTML | `weasyprint` (manual default), `prince`, `wkhtmltopdf`, `pagedjs-cli` | `html5` standalone output |
| roff ms | `groff` (manual default), `pdfroff` | `ms` output with the selected engine's hyperlink macros (`groff -ms -Tpdf -e -t -k -KUTF-8`; `pdfroff -ms`) |
| Typst | `typst` | native Typst fragment (the existing adapter does not support standalone mode) |

Pass an engine with `--pdf-engine=NAME`; absolute executable paths are supported. Engines receive fixed argument vectors without a shell, run from a unique private temporary directory, and have a 60-second time limit, a 128 MiB output limit, and bounded retained diagnostics. The output must be a non-empty PDF with a `%PDF-` signature. Temporary intermediates and engine files are removed on success and failure. LaTeX-family engines are invoked with shell escape disabled.

## Evidence and limitations

- The pinned Pandoc 3.14 differential case `pdf-writer-ordinary-release-summary` compares extracted text, page count, page size and linked URLs. Differential runs passed with `pdflatex` (the default), `xelatex`, `wkhtmltopdf`, and `groff`. A `lualatex` differential attempt was blocked because the reference engine environment lacks LuaLaTeX metrics for `lmroman10-regular`; this is an environment failure, not a Folioforge pass. PDF bytes and engine metadata are intentionally not compared; extraction normalizes whitespace and discards an isolated trailing page-number footer so engine-specific footer policy is not mistaken for document text.
- Local real-engine probes passed for `pdflatex`, `xelatex`, `lualatex`, `wkhtmltopdf`, and `groff`; `pdfinfo` reported one page and retained the fixture's external URL annotation; `pdftotext` retained the fixture's heading, prose and list content. The TeX engines produced Letter pages; HTML and ms produced A4 pages. See `tests/compat/pdf/writer/README.md` for the independently authored fixture and `compat/3.14/CONFORMANCE.md` for the differential contract.
- Process-contract stubs cover exact argv, intermediate extension/content, isolated cwd, success, timeouts and missing-engine diagnostics for every documented engine name. These stubs do not establish compatibility of optional engines.
- Real-engine validation passed in an Ubuntu 24.04 Docker environment for `pdflatex`, ConTeXt, `wkhtmltopdf`, `groff`, and Typst 0.15.1; each completed the pinned differential case, including extracted text, one-page metrics, and the external URL annotation. ConTeXt required `mtxrun --generate` before use. The GitHub Actions workflow provisions the same engine routes and setup, but its first hosted run has not yet been confirmed. `lualatex`'s reference differential remains blocked by missing `lmroman10-regular` metrics. `latexmk`, `tectonic`, `weasyprint`, `prince`, `pagedjs-cli`, `pdfroff`, and commercial engines remain unvalidated.
- For a document without pages, such as one that holds only bibliography records, `pdflatex` leaves an empty file. Like Pandoc, Folioforge then succeeds with empty output. `xelatex` leaves no file, and both programs exit 43. Any other empty or invalid engine result is an error.
- `pdflatex`, `xelatex` and `lualatex` run again as often as Pandoc runs them: up to four times while the log asks for it, three times for a table of contents, and twice for undefined references. The 60-second limit covers all runs together.
- Exit statuses follow Pandoc: 43 when the engine fails and 47 when it is not installed. Refusals and time limits exit 1.
- Intermediate writers are bounded subsets. Raw markup that the intermediate would copy, such as raw TeX for a TeX engine, fails explicitly because the engine would execute it; raw markup of other formats is left out, as in Pandoc. `pdflatex` and `xelatex` accept local PNG and JPEG images and the formulas described below; the other engines refuse images. The other TeX engines (`lualatex`, `latexmk`, `tectonic`, `context`) refuse math; the HTML, ms and Typst routes convert it to the notation of their engine. An SVG image ends the conversion with exit status 43 and a message that names it. Pandoc also exits 43 where `rsvg-convert` is not installed; where it is, Pandoc converts the image and Folioforge does not. A missing image is replaced by its description, with a warning. Metadata that does not change the engine's input, such as `references`, is not judged. `--pdf-engine-opt` accepts only the typed safe allowlist `-file-line-error`, `-synctex=0`, and `-synctex=1`, and only for `pdflatex`, `xelatex`, and `lualatex`; each accepted value is appended as exactly one argv element, without a shell. The restrictions are intentional: with the pinned Pandoc 3.14 executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), a probe showed it forwards `-file-line-error` to `weasyprint`, while this implementation rejects that engine/option combination before spawning. Pandoc's raw pass-through therefore does not establish that an option has safe or meaningful semantics on every engine route. No arbitrary engine arguments, paths, output controls, or network-enabling values are accepted. Custom PDF templates and engine-specific stylesheet/variable controls are not implemented. Unsupported template inputs fail rather than being silently ignored. External engines may have their own feature-specific rendering differences.

## Untrusted documents

A PDF engine executes its source, so no text of a document may reach it as a command. Raw markup is refused, formulas are parsed and written anew, and `pdf/copied_strings.rs` refuses, drops or rewrites every other string that the intermediate writers copy without escaping. A test puts hostile text into each string position of a document and looks for it in the intermediate source.

Know the limits of this evidence:

- Only `pdflatex` and `xelatex` have been run on hostile documents. For ConTeXt, Typst, `pdfroff` and the HTML engines, only the intermediate source was checked, and `biblatex` was not installed.
- This check is the only protection against reading files. With the TeX Live release it was tested with, `openin_any=p` did not stop `\input` from reading an absolute path.
- An engine runs in its own process group, so Ctrl-C in a terminal does not reach it directly; the time limit ends it.

For documents from people you do not trust, run the conversion in a container or another sandbox as well.

## Formulas for pdflatex and xelatex

TeX would execute what a document hides in a formula. Folioforge therefore parses each formula with a closed grammar and writes it anew from its own tables (`crates/folio-formats/src/pdf/tex_math.rs`); the source text never reaches the engine. A formula with anything else is refused with exit status 1 and a message that names the command, environment or character. The grammar accepts:

- ASCII letters, digits and ordinary punctuation, `'`, groups, subscripts and superscripts, and the escapes `\{ \} \| \% \& \# \_ \$`;
- Greek letters, relations (also after `\not`), binary operators, arrows, dots and other symbols of LaTeX, `amsmath` and `amssymb`; named operators such as `\sin` and `\lim`; big operators with `\limits` and `\nolimits`; `\operatorname` and `\operatorname*`;
- `\frac`, `\dfrac`, `\tfrac`, `\cfrac`, `\binom` and its variants, `\sqrt` with an optional index, `\overset`, `\underset`, `\stackrel`, `\xrightarrow`, `\xleftarrow`, `\boxed`, phantoms, `\pmod`; accents, lines, braces and arrows over and under a formula;
- `\mathbb`, `\mathbf`, `\mathcal`, `\mathfrak`, `\mathit`, `\mathnormal`, `\mathrm`, `\mathsf`, `\mathtt`, `\boldsymbol`; `\text`, `\mbox` and `\textbf`, `\textit`, `\textrm`, `\textsf`, `\texttt`, `\textnormal` with plain text and escaped characters, but no commands and no `$`;
- `\left`, `\middle`, `\right` and the sizes from `\big` to `\Biggr` with a fixed set of delimiters; `\,`, `\quad` and the other fixed spaces; `\displaystyle` and its relatives;
- the environments `matrix`, `pmatrix`, `bmatrix`, `vmatrix`, `cases`, `aligned` and `array` (columns `l`, `c`, `r` and `|` only). `&` and `\\` are allowed only there, and a row may not start with `[` or `*`.

Not accepted are, among others, `align` and the other display environments, `Bmatrix`, `Vmatrix`, `\substack`, `\hline`, `\cancel`, `\mathscr`, `\tag`, `\label`, `\hspace`, comments, `~`, and letters outside ASCII except in text. `\smallsetminus` is left out because it fails in `xelatex` with the default template.

A formula is limited to 64 KiB and 32 levels. A further limit counts how often TeX typesets each part, because nested `\boldsymbol`, `\overrightarrow`, `\phantom` or `\overset` take exponential time.

Formulas also need the bundled template: customized templates, metadata that configures it, formulas in metadata such as the title, and language switches other than the metadata field `lang` with `en`, `en-GB` or `en-US` are refused together with math.

The case `pdf-writer-formula-corpus` compares about 180 everyday formulas with Pandoc under both engines. A fuzz test checks that what is written holds no control sequence outside the tables.
