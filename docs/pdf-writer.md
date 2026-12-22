# PDF writer

Folioforge registers `pdf` as a binary output writer. The CLI infers it from an output path ending in `.pdf`, or it can be selected with `-t pdf`. No Pandoc process is used for conversion.

## Engine routes

The route table follows the Pandoc 3.14 manual:

| Intermediate | Engines | Intermediate writer |
| --- | --- | --- |
| LaTeX | `pdflatex` (default), `xelatex`, `lualatex`, `latexmk`, `tectonic` | `latex` standalone output; section numbering is disabled as in Pandoc's default LaTeX template |
| ConTeXt | `context` | `context` standalone output |
| HTML | `weasyprint` (manual default), `prince`, `wkhtmltopdf`, `pagedjs-cli` | `html5` standalone output |
| roff ms | `groff` (manual default), `pdfroff` | `ms` output with the selected engine's hyperlink macros (`groff -e -Tpdf -ms`; `pdfroff -ms`) |
| Typst | `typst` | native Typst fragment (the existing adapter does not support standalone mode) |

Pass an engine with `--pdf-engine=NAME`; absolute executable paths are supported. Engines receive fixed argument vectors without a shell, run from a unique private temporary directory, and have a 60-second time limit, a 128 MiB output limit, and bounded retained diagnostics. The output must be a non-empty PDF with a `%PDF-` signature. Temporary intermediates and engine files are removed on success and failure. LaTeX-family engines are invoked with shell escape disabled.

## Evidence and limitations

- The pinned Pandoc 3.14 differential case `pdf-writer-ordinary-release-summary` compares extracted text, page count, page size and linked URLs. Differential runs passed with `pdflatex` (the default), `xelatex`, `wkhtmltopdf`, and `groff`. A `lualatex` differential attempt was blocked because the reference engine environment lacks LuaLaTeX metrics for `lmroman10-regular`; this is an environment failure, not a Folioforge pass. PDF bytes and engine metadata are intentionally not compared; extraction normalizes whitespace and discards an isolated trailing page-number footer so engine-specific footer policy is not mistaken for document text.
- Local real-engine probes passed for `pdflatex`, `xelatex`, `lualatex`, `wkhtmltopdf`, and `groff`; `pdfinfo` reported one page and retained the fixture's external URL annotation; `pdftotext` retained the fixture's heading, prose and list content. The TeX engines produced Letter pages; HTML and ms produced A4 pages. See `tests/compat/pdf/writer/README.md` for the independently authored fixture and `compat/3.14/CONFORMANCE.md` for the differential contract.
- Process-contract stubs cover exact argv, intermediate extension/content, isolated cwd, success, timeouts and missing-engine diagnostics for every documented engine name. These stubs do not establish compatibility of optional engines.
- Real-engine validation passed in an Ubuntu 24.04 Docker environment for `pdflatex`, ConTeXt, `wkhtmltopdf`, `groff`, and Typst 0.15.1; each completed the pinned differential case, including extracted text, one-page metrics, and the external URL annotation. ConTeXt required `mtxrun --generate` before use. The GitHub Actions workflow provisions the same engine routes and setup, but its first hosted run has not yet been confirmed. `lualatex`'s reference differential remains blocked by missing `lmroman10-regular` metrics. `latexmk`, `tectonic`, `weasyprint`, `prince`, `pagedjs-cli`, `pdfroff`, and commercial engines remain unvalidated.
- Empty documents are a known reference limitation: Pandoc 3.14 exits successfully but produces a zero-byte file with the local `pdflatex` setup. Folioforge rejects an empty or invalid engine result instead of presenting it as a usable PDF. This behavior is not listed as a passing PDF differential case.
- Intermediate writers are bounded subsets. AST images and raw markup fail explicitly: assets are not staged into the isolated directory, and raw intermediate syntax would execute in the selected engine. Math is also rejected for TeX-based engines until their input can be sandboxed. `--pdf-engine-opt` accepts only the typed safe allowlist `-file-line-error`, `-synctex=0`, and `-synctex=1`, and only for `pdflatex`, `xelatex`, and `lualatex`; each accepted value is appended as exactly one argv element, without a shell. The restrictions are intentional: with the pinned Pandoc 3.14 executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), a probe showed it forwards `-file-line-error` to `weasyprint`, while this implementation rejects that engine/option combination before spawning. Pandoc's raw pass-through therefore does not establish that an option has safe or meaningful semantics on every engine route. No arbitrary engine arguments, paths, output controls, or network-enabling values are accepted. Custom PDF templates and engine-specific stylesheet/variable controls are not implemented. Unsupported template inputs fail rather than being silently ignored. External engines may have their own feature-specific rendering differences.
