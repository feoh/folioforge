# Muse writer

Folioforge's `muse` adapter is output-only and writes a Muse fragment. Pandoc 3.14's Muse `amuse` extension is enabled by default; `muse-amuse` disables it and `muse+amuse` explicitly enables it. `--standalone` is accepted and intentionally produces the same fragment as ordinary output, matching Pandoc's Muse writer.

The writer renders headings, paragraphs, emphasis, basic inline constructs, lists, quotes, code/example blocks, tables and numbered inline footnotes. Div containers (including directive-class Divs) are flattened, so their attributes and directive semantics are lost. Raw HTML and TeX are represented as Muse literal blocks; unsupported raw formats and several model-only constructs (including rich metadata and some table structure) are discarded or simplified. Inline math is emitted as literal source, and links/attributes are simplified. These are explicit output limitations, not a claim of round-trip fidelity.

The compatibility fixture `crates/folio-formats/tests/compat/muse/writer/independent-probe.md` is original text created by Folioforge contributors, licensed CC0-1.0. Its JSON AST is derived from that fixture with the pinned Pandoc 3.14 executable; the source fixture and case metadata document its provenance.
