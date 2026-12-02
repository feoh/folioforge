# Licensing and provenance

Folioforge's original code and documentation are offered under either MIT or Apache-2.0; see `LICENSE-MIT` and `LICENSE-APACHE`. New contributions must be original or have documented provenance and compatible licensing. Record third-party components and their license/attribution before adding them; retain required notices. Do not copy Pandoc source or redistribute its GPL reference binary with application artifacts.

Pandoc 3.14 may be downloaded by test tooling from its official release for oracle comparisons, with checksum verification and GPL terms recorded in the test environment. It is not a runtime dependency. Reference output fixtures, templates, fonts, media, and slide assets require individual provenance and license review; do not add them merely because they are available in Pandoc's distribution.

## Embedded data tables

- `crates/folio-formats/src/common/entities.rs`: HTML5 named character references from the WHATWG HTML Living Standard (CC BY 4.0, © WHATWG), generated from Python's `html.entities.html5` copy of that list.
- `crates/folio-formats/src/common/emoji.rs`: emoji alias to code point pairs from GitHub's gemoji database (MIT License, © GitHub, Inc.), restricted to the aliases the pinned Pandoc 3.14 CommonMark reader recognizes.
