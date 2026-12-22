# AsciiDoc reader

Folioforge registers a native `asciidoc` reader backed by `acdc-parser` (parser
only; Folioforge does not invoke Asciidoctor or Pandoc). This is a bounded
compatibility subset, not a claim of full AsciiDoc or Pandoc parity.

The current subset covers document title/author and declared attributes,
sections and identifiers, paragraphs, common inline formatting and links,
source/listing/literal blocks, example/sidebar/quote blocks, admonitions,
ordered and unordered lists, tables, image references, and ordinary `include::`
directives. Escaped attribute references are protected from parser
substitution. Selected Pandoc extensions for generated identifiers and
East-Asian line breaks are accepted. Fixtures under
`crates/folio-formats/tests/compat/asciidoc/reader/` and `compat/3.14/cases/`
record the tested behavior.

Local includes are read only through `ConversionContext::read_source_file` and
therefore require a granted root. Include cycles, conditional or option-bearing
includes, unsupported preprocessor directives, malformed includes, and access
outside the grant fail explicitly. Limits are 1 MiB for the original source,
16 MiB for expanded source, 16 include levels, 64 nested blocks, and a
30-second include-expansion budget. The parsed input is never evaluated as an
Asciidoctor program. Local images use the normal bounded resource resolver and
are embedded in the document model; remote images remain references and are
not fetched.

The adapter rejects unknown extensions and unsupported block or inline nodes
rather than silently discarding them. Paragraph, non-table delimited-block,
and list titles are represented as Pandoc's title-class `Div` preceding the
titled content, matching pinned Pandoc 3.14 probes. A titled
AsciiDoc table uses Pandoc's table caption (`Caption.long`); untitled tables
retain an empty caption. Passthrough semantics beyond the modeled raw-inline
form, callout lists, audio/video, conditional preprocessing, and full attribute
substitution are not claimed.

## Verified probes

| Feature | Evidence | Result |
| --- | --- | --- |
| Metadata, escaped attributes, anchored heading/xref, source attributes, and table | `reader/ordinary.adoc` | Pandoc 3.14 JSON differential passes |
| Source blocks, example/quote/admonition block styles | `reader/blocks.adoc` | Pandoc 3.14 JSON differential passes |
| Paragraph and source-block titles | `reader/block-title.adoc`, `reader/titled-source.adoc` | Pandoc 3.14 JSON differentials pass; titles are a `Div` with class `title` before the block |
| Table titles | `reader/titled-table.adoc`; untitled table in `reader/ordinary.adoc` | Pinned Pandoc 3.14 differential passes; a table title is `Caption.long`, while untitled tables retain an empty caption |
| Ordered, unordered, and description-list titles | `reader/titled-list.adoc`, `reader/titled-description.adoc` | Pandoc 3.14 JSON differential passes; titles are a `Div` with class `title` before the list |
| Empty and minimal input | `reader/empty.adoc`, `reader/minimal.adoc` | Pandoc 3.14 JSON differentials pass |
| Granted local include | `reader/include.adoc` and nested fragment | Pandoc 3.14 JSON differential passes; include `path` is the canonical absolute file path in the AST |
| Included source tabs and source blocks | `reader/include-tabs/`, `reader/include-source/` | Included source-block tabs are retained in a `CodeBlock`; default, `--tab-stop=8`, `--preserve-tabs`, and the included source-block `--tab-stop=2` case pass against Pandoc 3.14 |
| Local image media and digest side table | `reader/image.adoc`, `reader/diagram.svg` | Offline test confirms retained bytes, digest reference, and logical path |
| Identifier and East-Asian extension matrix | `reader/identifiers.adoc`, `reader/east-asian.adoc` | Pinned on/off snapshots pass; Pandoc 3.14 still generates AsciiDoc section IDs with `-auto_identifiers`, and `ascii_identifiers` does not alter this probe |
| Path traversal denial, malformed include, unknown extension, and source-size quota | `asciidoc_reader.rs` | Explicit errors checked; denied include does not alter/read the outside sentinel |
| Modern/legacy writer distinction and deprecated `asciidoctor` alias | existing `asciidoc_conformance` and writer fixtures | Modern and alias outputs match; legacy output differs |

The include path is intentionally absolute in the Pandoc AST when the input is
passed by absolute path; the differential runner launches both readers from the
same fixture directory. These pinned cases are evidence only for the checked
fixtures; they do not imply general compatibility.

Run the reader oracle suite with:

```sh
cargo run --locked --offline -p xtask -- compat reader asciidoc \
  --pandoc /path/to/pinned/pandoc --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```
