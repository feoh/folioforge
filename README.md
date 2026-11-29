# Folioforge

A lightweight native Rust converter targeting the built-in document conversions and observed defaults of Pandoc 3.14. The project is in specification/bootstrap; the live format registry currently implements only Pandoc JSON input/output, and no other compatibility is claimed.

The first executable slice is planned as Markdown → JSON, JSON → HTML, and Markdown → HTML through one registry. This project does not invoke Pandoc, a shell, or a network service during conversion. See [the design contract](docs/design.md), the [resource policy](docs/resources.md), the [frozen benchmark contract](benchmarks/README.md), and the [differential conformance runner](compat/3.14/CONFORMANCE.md).

## Build

Requires stable Rust (MSRV 1.85). The Rust workspace's dependencies are locked in `Cargo.lock`; benchmark tooling is isolated in the uv-locked Python environment:

```sh
cargo build --release --locked --offline
cargo fmt --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
```

The current live registry implements Pandoc JSON as both a reader and writer; other formats in the pinned compatibility inventory are not advertised as working. For example, `folioforge -f json -t json input.json -o output.json` performs an AST-validated JSON round trip. See `folioforge --list-input-formats` / `--list-output-formats` for direction-specific availability.
