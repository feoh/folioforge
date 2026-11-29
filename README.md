# Folioforge

A lightweight native Rust converter targeting the built-in document conversions and observed defaults of Pandoc 3.14. The project is in specification/bootstrap; format coverage is not implemented yet.

The first executable slice is planned as Markdown → JSON, JSON → HTML, and Markdown → HTML through one registry. This project does not invoke Pandoc, a shell, or a network service during conversion. See [the design contract](docs/design.md).

## Build

Requires stable Rust (MSRV 1.85). The workspace currently has no third-party dependencies:

```sh
cargo build --release --locked --offline
cargo fmt --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
```

The binary supports `--help` and `--version`; conversion commands are not implemented yet.
