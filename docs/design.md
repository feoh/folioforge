# Folioforge design contract

Folioforge is a lightweight native Rust converter for Pandoc's built-in document formats. This document records the implementation contract for the project; it is not evidence that the specified coverage or performance has been achieved.

## Compatibility target

Match the built-in conversions of checksum-pinned official Pandoc 3.14 (release: <https://github.com/jgm/pandoc/releases/tag/3.14>; manual: <https://github.com/jgm/pandoc/blob/3.14/MANUAL.txt>). The reference binary reports 52 input names and 77 output names: 4,004 directed name pairs, aliases included, including lossy routes and conditional PDF output. This matrix is necessary but insufficient: each direction needs syntax-specific fixtures and feature evidence. Pin extensions and defaults per format name, standalone behavior, templates/data/engine dependencies, and output shape. Version upgrades require deliberate inventory diffs. Share alias implementations only when reference evidence supports it.

Parity means observed defaults and representable semantics, including expected empty output and warnings—not lossless preservation for every pair. XLSX is an input, PDF is an output, bibliography writers need reference metadata, and plain text cannot retain slide layout. The compatibility report must state known losses and conditional routes. Built-in readers/writers and conversion-affecting dialects/options are in scope. Exact PDF bytes, arbitrary plugins/Lua custom formats, every CLI switch, server mode, and full script drop-in compatibility are out of scope. Missing optional PDF engines are unavailable, never a passing route. Parsing alone cannot launch programs; no shell invocation. Ordinary conversion is offline; host resources require explicit capabilities.

## Architecture

One stable Rust workspace contains a library and CLI. The hypothesis is compact deployable machine code without a tracing GC/runtime installation, memory safety, and allocation control; this requires benchmarking, not assertion. No Haskell library, Pandoc process, service, or network fallback.

The pipeline is input bytes plus source identity → reader resolution and ordered extension overrides → `Document` + `MediaStore` + diagnostics → ordered document passes → writer resolution → byte stream or named artifact bundle. `Document` is typed, versioned against pandoc-types JSON, and preserves block/inline hierarchy, attributes/order, metadata variants, raw nodes, notes, citations, table spans, and figures. The initial schema reference is `pandoc-types` 1.23.1.2, the version range used by Pandoc 3.14; its tagged AST definition is documented at <https://hackage-content.haskell.org/package/pandoc-types-1.23.1.2/docs/Text-Pandoc-Definition.html>. Source locations are attached separately. Binary media is stored once by digest with logical paths, MIME and bounded reads. Own the document where cross references need a second pass; buffer packages to seekable storage under quotas; stream output otherwise. Constant-memory behavior is not claimed.

Directions are implemented once per syntax, not once per pair. The import direction is `folio-cli` → `folio-formats` → `folio-core`.

## Delivery and evidence

First executable slice: Markdown → JSON, JSON → HTML, then Markdown → HTML through the same registry. Expand reader and writer coverage independently; reference output is authoritative over a crate's defaults. CI should compare normalized structure/semantics rather than fragile container bytes, cover the full positive pair matrix, malformed input, and feature-level behavior.

Keep the GPL reference binary in test infrastructure only. Do not copy or port code, fixtures, templates, fonts, or slide assets without compatible terms and a notice in `LICENSES.md`, which also names the code that is based on Pandoc. Normal builds and conversions must not require Pandoc or engines on PATH.

Performance acceptance compares the same optimized host/tool versions/inputs, separately measuring cold process time, throughput, peak RSS, stripped download/install sizes, and engine overhead. Targets are ≥2× geometric-mean throughput and ≤60% reference peak RSS on a frozen native workload. These are targets, not results; no speed claim without reproducible measurements.

## Adding an adapter without colliding with other branches

Adapter work runs on parallel branches, so an adapter keeps to its own files wherever the layout allows:

- **Conformance cases:** `compat/3.14/cases/<format>.reader.json` or `<format>.writer.json` (see `compat/3.14/CONFORMANCE.md`).
- **Registered names:** one line in `crates/folio-formats/tests/registered-readers.txt` or `registered-writers.txt`. Both are marked `merge=union`, and the tests sort them.
- **CLI tests:** a new `crates/folio-cli/tests/<format>.rs` that starts with `mod common;`. `conversion.rs` is for behavior that is not specific to one format.
- **`--help`:** one entry in `OPTION_HELP` per new option.

Registration contributions live in `crates/folio-formats/src/registry/registration_entries.rs`, one isolated module/function per entry. The file is marked `merge=union`; `FormatRegistry::builtins()` calls its function-pointer table, so adding a registration does not edit `registry.rs`. A new top-level adapter module still needs one `pub mod` line in `crates/folio-formats/src/lib.rs`, and adding a dependency still changes `Cargo.lock`. Keep both sides' module and registry-contribution lines when branches collide. For `Cargo.lock`, take either side and run `cargo check --workspace --all-targets --offline`, then confirm with `--locked`.

A branch merges into the release line only when `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` and `cargo test --workspace --locked --offline` pass on the merge result; `cargo run -p xtask -- gate` runs all three. A task closes once its commit is on the release line.
