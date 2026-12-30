# Folioforge

A lightweight native Rust converter targeting the built-in document conversions and observed defaults of Pandoc 3.14. Folioforge is a partial implementation: registry entries indicate an available adapter, not complete Pandoc feature parity. The pinned compatibility inventory is not a claim of full parity.

The current executable slice includes those reader routes, JSON → JSON interchange, and partial `bibtex`, `biblatex`, `csljson`, `man`, `ms`, `rtf`, `plain`, `ansi`, `html`, and other output writers. Each registered adapter has focused Pandoc 3.14 probes; they do not claim full format or standalone-option parity. Normal conversions do not invoke Pandoc, a shell, or a network service. See the [native Markdown-to-HTML quickstart](docs/quickstart.md), [release package and operating guidance](docs/release-packaging.md), [the design contract](docs/design.md), the [resource policy](docs/resources.md), the [frozen benchmark contract](benchmarks/README.md), and the [differential conformance runner](compat/3.14/CONFORMANCE.md).

## Build

Requires stable Rust (1.98 or later). The Rust workspace's dependencies are locked in `Cargo.lock`; benchmark tooling is isolated in the uv-locked Python environment:

```sh
cargo build --release --locked --offline
cargo fmt --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
```

The live registry implements Pandoc JSON as both a reader and writer, plus partial Markdown-family readers for the five Pandoc Markdown profiles and `commonmark` / `commonmark_x` / `gfm`, along with Org, CSV, TSV, POD, and RIS readers. These readers have bounded compatibility scopes; their pinned probes and known gaps are recorded beside their fixtures under `crates/folio-formats/tests/compat/`. For example, `folioforge -f org -t json input.org -o output.json` reads Org into the Pandoc-compatible AST, `folioforge -f markdown -t json input.md -o output.json` reads Markdown, and `folioforge -f json -t json input.json -o output.json` performs an AST-validated JSON round trip. See `folioforge --list-input-formats` / `--list-output-formats` for direction-specific availability.

`folio_formats::writer` provides shared text-writer primitives (structured inline events, adapter-defined escaping contexts, Unicode-cell-aware wrapping, indentation, list counters and note collection). `folio_formats::template` provides a data-only template engine and resolver. The live `man`, `markua`, `plain`, `ansi`, `html`, `html4`, `html5`, `bbcode`, `bbcode_fluxbb`, `bbcode_hubzilla`, `bbcode_phpbb`, `bbcode_steam`, `bbcode_xenforo`, `dokuwiki`, `jira`, `mediawiki`, `texinfo`, `vimdoc`, `xwiki`, and `zimwiki` writers are partial output routes with per-format probes and limitations recorded under `crates/folio-formats/tests/compat/`. HTML's Pandoc 3.14 differential probes cover empty/minimal fragments, nested inline markup, titled links, pre/code whitespace, hard breaks, figures/captions, row-spanned tables, unsupported raw TeX, and a real-world field-notes document with tables and footnotes (complex cases use documented HTML whitespace normalization). Standalone HTML shells, metadata/template behavior, and many complex structures remain partial (only a minimal shell and title metadata are implemented; HTML templates are unsupported). Texinfo has exact probes for standalone nodes/menus, repeated headings, links, escaping, code, nested lists, notes, simple tables, empty output, and raw-HTML omission; other AST constructs remain partial. Plain and man have minimal independently authored standalone templates; ANSI requires an explicit template, and XWiki standalone currently matches its fragment output. These routes do not claim full Pandoc writer or template parity.

The DocBook reader resolves permitted local image files and bounded embedded data URIs into the conversion's SHA-256-deduplicated media store while preserving each Pandoc target string. Remote targets are never fetched; missing or policy-denied local images remain as target strings without adding media. The media fixture records SHA-256 `bdfa924ed58e2b79b27bb3bee02568340ae588a5e527a8fb44251ad82a18fd6e` for `media.svg` and `9f64a747e1b97f131fabb6b447296c9b6f0201e79fb3c5356e6c77e89b6a806a` for embedded bytes `01 02 03 04`. This scope does not attempt DocBook package discovery, image validation/transcoding, remote downloads, or resource resolution for every possible DocBook image representation.

## License

Folioforge is free software under the GNU General Public License, version 3 or any later version; see [LICENSE](LICENSE). [LICENSES.md](LICENSES.md) lists the parts that come from other projects and their licenses.
