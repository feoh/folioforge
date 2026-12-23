# Licensing and provenance

Folioforge's original code and documentation are offered under either MIT or Apache-2.0; see `LICENSE-MIT` and `LICENSE-APACHE`. New contributions must be original or have documented provenance and compatible licensing. Record third-party components and their license/attribution before adding them; retain required notices. Do not copy Pandoc source or redistribute its GPL reference binary with application artifacts.

Pandoc 3.14 may be downloaded by test tooling from its official release for oracle comparisons, with checksum verification and GPL terms recorded in the test environment. It is not a runtime dependency. Reference output fixtures, templates, fonts, media, and slide assets require individual provenance and license review; do not add them merely because they are available in Pandoc's distribution.

## Embedded data tables

- `crates/folio-formats/src/common/entities.rs`: HTML5 named character references from the WHATWG HTML Living Standard (CC BY 4.0, © WHATWG), generated from Python's `html.entities.html5` copy of that list.
- `crates/folio-formats/src/common/emoji.rs`: emoji alias to code point pairs from GitHub's gemoji database (MIT License, © GitHub, Inc.), restricted to the aliases the pinned Pandoc 3.14 CommonMark reader recognizes.

## Embedded citation data

- `crates/folio-formats/data/csl/chicago-author-date.csl`: the CSL style "Chicago Manual of Style 18th edition (author-date)", the default style of `--citeproc`. Author: Andrew Dunning (https://orcid.org/0000-0003-0464-5036); the file names no contributors. Source: https://raw.githubusercontent.com/citation-style-language/styles/416402b6d6773cd9d31c920f264760072a9539a5/chicago-author-date.csl (commit 416402b6d6773cd9d31c920f264760072a9539a5), SHA-256 `42a41c813009fcf5b3450345fda4d67464738a2379f1bb90f65f9cc267502075`. The file is unmodified and stays under the Creative Commons Attribution-ShareAlike 3.0 license (https://creativecommons.org/licenses/by-sa/3.0/), while Folioforge's own code stays under MIT or Apache-2.0. The file is embedded in the binary.
- `hayagriva` crate, `archive` feature (enabled for `folio-formats`): embeds CSL locales into the binary via `include_bytes!`. Hayagriva's `NOTICE` places its bundled styles and locales under the Creative Commons Attribution-ShareAlike 3.0 license (https://creativecommons.org/licenses/by-sa/3.0/). The `--citeproc` pass reads the terms and date formats of these locales; it does not use the styles of the archive and downloads nothing at runtime. This record supplies the attribution that the license requires when the data is redistributed in the compiled program. Apart from the default style above, the CSL styles in this repository are test fixtures written by Folioforge contributors.

## Embedded templates

- `crates/folio-formats/templates/`: the files from Pandoc listed in its `README.md` are unmodified from `data/templates` in Pandoc 3.14, offered under the BSD 3-clause license as an alternative to the GPL. Copyright (c) 2014--2024, John MacFarlane. Standalone output contains their text. They are covered by the license text below.

- `crates/folio-formats/templates/default.dzslides` also contains CSS and JavaScript from Paul Rouget's DZSlides, as Pandoc's `COPYRIGHT` states. `crates/folio-formats/templates/dzslides-core.html` is the unmodified "dzslides core" section of `template.html` in DZSlides, by Paul Rouget and contributors, from <https://github.com/paulrouget/dzslides> at commit `1538ad655574570cf6799b9f997d82d930bdcd5c` (2013-06-07); that `template.html` has the SHA-256 `828362c04c355645a5cb3d542fa7b22342944289bf6caa9cb1a1b7ad50675d64`. DZSlides output contains both. They are used under this license:

```text
                DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE
                        Version 2, December 2004

    Everyone is permitted to copy and distribute verbatim or modified
    copies of this license document, and changing it is allowed as long
    as the name is changed.

                DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE
      TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

    0. You just DO WHAT THE FUCK YOU WANT TO.
```

## Embedded stylesheet rules

- `crates/folio-formats/src/highlight/css.rs`: the fixed layout rules for highlighted code (the constants `LAYOUT` and `LINE_ANCHORS`, and the line-number and container rules around the generated colors) are from `skylighting-format-blaze-html` 0.1.3, file `src/Skylighting/Format/HTML.hs`. HTML and EPUB output contains this stylesheet when it has highlighted code. The rules for each kind of token are generated from Folioforge's own table. They are used under the license below.
- `crates/folio-formats/src/highlight/preamble.rs`: the fixed definitions that highlighted code needs in the preamble of a document. The definition of each kind of token is generated from Folioforge's own table. LaTeX, Beamer, ConTeXt and Typst output contains these definitions when it has highlighted code.
  - `LATEX`, `LATEX_FRAMED` and `LATEX_UNFRAMED` are from `skylighting-format-latex` 0.1, file `src/Skylighting/Format/LaTeX.hs` (BSD 3-clause).
  - `CONTEXT` is from `skylighting-format-context` 0.1.0.2, file `src/Skylighting/Format/ConTeXt.hs` (BSD 3-clause).
  - `TYPST` is from `skylighting-format-typst` 0.1, file `src/Skylighting/Format/Typst.hs` (BSD 3-clause).

These sources are used under the following license. In the `skylighting-format` packages its third clause reads: "The names of the contributors may not be used to endorse or promote products derived from this software without specific prior written permission."

```text
Copyright (c) 2016-2018, John MacFarlane
Copyright (c) 2022, Albert Krewinkel, John MacFarlane
Copyright (c) 2014--2024, John MacFarlane

All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright
      notice, this list of conditions and the following disclaimer.

    * Redistributions in binary form must reproduce the above
      copyright notice, this list of conditions and the following
      disclaimer in the documentation and/or other materials provided
      with the distribution.

    * Neither the name of John MacFarlane nor the names of other
      contributors may be used to endorse or promote products derived
      from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
