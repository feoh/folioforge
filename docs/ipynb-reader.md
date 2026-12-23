# Jupyter notebook reader

The native `ipynb` reader parses bounded nbformat JSON and maps notebook metadata to `jupyter` metadata. It preserves ordered markdown, raw, and code cells as nested `Div`s; parses Markdown cells using the `ipynb` Markdown extension profile; retains code language, IDs, tags, execution counts, stream output, and common rich output forms; and resolves image attachments and output images through `ConversionContext`. It never launches a kernel or delegates conversion to Pandoc.

Input is limited to 128 MiB and 100,000 cells. JSON nesting and numeric expansion have additional bounds in the JSON decoder. Cell source may be a string or list of strings. The tested `hard_line_breaks` option is projected into Markdown cells; other supported Markdown extension overrides use the existing Markdown reader capability set. Unsupported overrides are rejected.

Current bounded output support includes streams, errors, execute results/display data, common image MIME types, HTML, Markdown, LaTeX, and plain text. Unsupported MIME entries are omitted; notebook execution state is not run or recomputed. The [fixture notes](../crates/folio-formats/tests/compat/ipynb/reader/README.md) record the exact Pandoc 3.14 reference behavior, fixture provenance, and known scope limits.
