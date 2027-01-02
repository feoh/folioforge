# Folioforge

A lightweight native document converter, written in Rust, that aims to give the output of Pandoc 3.14 for Pandoc's built-in formats and options. It is a separate program: it does not contain or run Pandoc.

Folioforge has a reader for each of Pandoc's 52 input format names and a writer for each of its 77 output format names. `folioforge --list-input-formats` and `folioforge --list-output-formats` print them.

```sh
folioforge -f markdown -t html input.md -o output.html
folioforge -f docx -t markdown input.docx -o output.md
folioforge -s --toc -t epub3 book.md -o book.epub
```

`folioforge --completion=bash` prints a completion script; `zsh` and `fish` have one too, and each says how to install it. `folioforge -o reference.docx --print-default-data-file=reference.docx` writes the default reference document, whose styles you can change for `--reference-doc`.

## How close it is to Pandoc

Output is compared with a pinned Pandoc 3.14 for every pair of an input and an output format, and in many thousands of cases for single features and options. That is evidence for those documents, not a promise for every document.

Known differences are recorded beside the cases in `compat/3.14/cases/`, each with its reason:

- **Deliberate:** Pandoc's output would be broken or lose text, or following it would be unsafe. [option-gaps.md](compat/3.14/option-gaps.md) lists the limits that protect you from untrusted documents.
- **Open:** a follow-up task owns the difference. Most of them concern [syntax highlighting](docs/syntax-highlighting.md) of languages whose definitions cannot be bundled.

Folioforge does not run filters or Lua. PDF output needs a separately installed engine, and not every engine accepts every image and formula; see [PDF writer routes and limits](docs/pdf-writer.md).

## Safety

Conversions are offline: remote addresses are never fetched. The only program that Folioforge starts is a PDF engine, for PDF output; on Unix it also runs `kill` through `/bin/sh` to end that engine. If an engine or its fonts lack characters of the document, it asks `fc-list` for a font that has them. A document can only bring in files from allowed directories, and sizes, nesting and time are limited. See the [resource policy](docs/resources.md).

## Documentation

- [Quickstart](docs/quickstart.md)
- [Man page](man/man1/folioforge.1): `man ./man/man1/folioforge.1`
- [Release packages and operating guidance](docs/release-packaging.md)
- [Design contract](docs/design.md)
- [Conformance runner](compat/3.14/CONFORMANCE.md)
- [Benchmarks: method and results](benchmarks/README.md)

## Build

Requires stable Rust 1.98 or later. Dependencies are locked in `Cargo.lock`; fetch them once with `cargo fetch --locked`, and the other commands work offline:

```sh
cargo build --release --locked --offline
cargo fmt --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
```

## License

Folioforge is free software under the GNU General Public License, version 3 or any later version; see [LICENSE](LICENSE). [LICENSES.md](LICENSES.md) lists the parts that come from other projects and their licenses. Parts of the source are based on [Pandoc](https://pandoc.org) by John MacFarlane and contributors, and on libraries that Pandoc uses.
