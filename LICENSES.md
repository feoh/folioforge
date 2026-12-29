# Licensing and provenance

Folioforge is free software under the GNU General Public License, version 3 or any later version (`GPL-3.0-or-later`); see `LICENSE`. New contributions must be original or have documented provenance and a license that is compatible with it. Record third-party components and their license/attribution before adding them; retain required notices. Do not copy Pandoc source or redistribute its GPL reference binary with application artifacts.

Until 2026-12-29 the code was offered under MIT or Apache-2.0. Those terms still hold for the revisions published under them, and for test fixtures whose README names them; their texts stay in `LICENSE-MIT` and `LICENSE-APACHE`. Version 3 is needed because some linked crates are under Apache-2.0 only, which version 2 does not allow.

Pandoc 3.14 may be downloaded by test tooling from its official release for oracle comparisons, with checksum verification and GPL terms recorded in the test environment. It is not a runtime dependency. Reference output fixtures, templates, fonts, media, and slide assets require individual provenance and license review; do not add them merely because they are available in Pandoc's distribution.

## Embedded data tables

- `crates/folio-formats/src/common/entities.rs`: HTML5 named character references from the WHATWG HTML Living Standard (CC BY 4.0, © WHATWG), generated from Python's `html.entities.html5` copy of that list.
- `crates/folio-formats/src/common/emoji.rs`: emoji alias to code point pairs from GitHub's gemoji database (MIT License, © GitHub, Inc.), restricted to the aliases the pinned Pandoc 3.14 CommonMark reader recognizes.

## Embedded citation data

- `crates/folio-formats/data/csl/chicago-author-date.csl`: the CSL style "Chicago Manual of Style 18th edition (author-date)", the default style of `--citeproc`. Author: Andrew Dunning (https://orcid.org/0000-0003-0464-5036); the file names no contributors. Source: https://raw.githubusercontent.com/citation-style-language/styles/416402b6d6773cd9d31c920f264760072a9539a5/chicago-author-date.csl (commit 416402b6d6773cd9d31c920f264760072a9539a5), SHA-256 `42a41c813009fcf5b3450345fda4d67464738a2379f1bb90f65f9cc267502075`. The file is unmodified and stays under the Creative Commons Attribution-ShareAlike 3.0 license (https://creativecommons.org/licenses/by-sa/3.0/), while Folioforge's own code is under GPL-3.0-or-later. The file is embedded in the binary.
- `crates/folio-formats/data/csl/locales/`: the 63 locale files (`locales-*.xml`) of the [Citation Style Language](https://citationstyles.org/) (CSL) project, <https://citationstyles.org/>. Source: https://github.com/citation-style-language/locales at commit `fa0cf08906a6e714040ef7a2f7999b297b10259a` (2026-10-19). The files are unmodified, including the listings of their translators, and stay under the Creative Commons Attribution-ShareAlike 3.0 Unported license (https://creativecommons.org/licenses/by-sa/3.0/), while Folioforge's own code is under GPL-3.0-or-later. They are embedded in the binary, and `--citeproc` reads only those that a document needs. Their SHA-256 values are:

```text
c20462bef7e05b51ad1f9f246b36ed0cf9686254445299ef72ad9b898280b282  locales-af-ZA.xml
d25602b8b39497bef229b8aaa75ae92b34a529bed7f55b5367e4a26c99611319  locales-ar.xml
e7c0822879ba318f832a8b08ad7e39c2193d613b08af73848478e2c499ebe30b  locales-bal-PK.xml
7c6dd2fdf0be4f8ada9833c090becb23ebeb58157a858bb0ea00184decb230f5  locales-bg-BG.xml
c06b830ab39fcdcd184f5279239aefa16aa7091f0144a616e329ae013f4bb681  locales-brh-PK.xml
9474ed02f4535544f7225d7d3c55d8d3376f8423cfe78e9ffb8cacbd109f0377  locales-ca-AD.xml
146e942d19c150c05cf3ad6900c7ac1f1b5c122294a6212478a604186f0d35e6  locales-cs-CZ.xml
e509a2d60c2fc32e9cdd71c2a4c295ad47aaf1ff85c8486c67c6357073bf8a5a  locales-cy-GB.xml
b89e559961e0af32dd4113c65c3034812317c8630adc6fc8803b17db691586f3  locales-da-DK.xml
12f4934b58701c0cb4a59ec1389f7ba03a0341357a5789d7e9ee82210c522e09  locales-de-AT.xml
200568ef48f331585e3f7d186cfd34129f9f9ba2ceeaf28105ac5b3dc550450d  locales-de-CH.xml
befaeb7c9b4f2ce8e4b7e4ef028500c317ba4e92a5edf2125dad267b9b9951ad  locales-de-DE.xml
f3c1220eb768a6bde9189158679443d81fa6587c182c6a65fbc483cb29f37333  locales-el-GR.xml
e4a1fed9cec04b5fed5e9027b4055925cd4d8f7c9fe233eb0ceca6d4be3999f6  locales-en-GB.xml
ac864c7c21166b4390d82c31792cdc509400727fa0060b43d8aa17e07f9cb079  locales-en-US.xml
3e25e64d5f872dc139182ca71c142d97c863c0c709d58b87c8467f86b6acfe30  locales-es-CL.xml
ae4a12f612be754e54843ba88ae6641eb708647cea164b5b922bb6bf9b21c91f  locales-es-ES.xml
2287c429cb73361034d3d1dc03a6a5444c5e4cd322d08a3b1e06854aa4c35477  locales-es-MX.xml
df90c1e533e6131b43c1195798a0d7583aae1e065eeaea5e68b423df082e8a44  locales-et-EE.xml
b7a45bc0eba06d3be3507f26c3f52e2059b1d9c7b5bfe2990723e36c02736852  locales-eu.xml
7bef62d4f29b33a9e0bdd823222cbf04dc86a0af59e0d5acf697cc098be78cf6  locales-fa-IR.xml
e07b114ab23125229c1a3a9f320465fb11273cce330d0cd17178378e3846bbe4  locales-fi-FI.xml
5dfed8e5c0632a79ad95fabad22e3a84f301aab46385ac5615a91a1aab0edfbd  locales-fr-CA.xml
bd6820660e6a4dab73bfd48df7348320708263b413c06fdd2e5445bcdf788bfb  locales-fr-FR.xml
8907a8c07369566c3c595b165e2845cfa2bd52a51ad7ab858819d46d594cecaf  locales-gl-ES.xml
27b469638930ea3854728232dac3016fa3133b44cceae544db86d150d51d9264  locales-he-IL.xml
6c0bdea2834a8684a8ddad04e238adb0942e12f2ad81178cd955d4d25e93944b  locales-hi-IN.xml
7cc37b61e0c2e6ff3c15e0733dc6891bc91db88799393451d808c38a01b72237  locales-hr-HR.xml
e01306dce1d06963562d987347d36fb60bb57d37233cd03ee24bd36a1ef4ca15  locales-hu-HU.xml
7abf9fb398898921aec687006beeb90afd3f2bfc7311adaac115ba3be1fc4357  locales-hy-AM.xml
47135d3f246528535ee58f0104772e1d643799a0586737c7f428d21826bee4af  locales-id-ID.xml
fd0f6661c198b442264ccff5aa9696d7ad9d053bda6c4aa95289f907fe64b64d  locales-is-IS.xml
71ac17266a44a9054f4203d75fcf7a14588c621d06280177902bbc922f124778  locales-it-IT.xml
5167d0686946405a0531c484b61a6e0e43b652631443f06908b3396ce6ffb543  locales-ja-JP.xml
f4ef777bf40094b6b35b37983c49b8e7b0ff99909553dd58f6de66887c3a0599  locales-km-KH.xml
15098745c3b0af03b6fc420d6373fb7b00426dfbbb2bf53005b855cd0ed11e0f  locales-ko-KR.xml
babd9ba17e824df58d4f170f99491c5c43bb963775ba95badaec9c7b50f8cf4e  locales-la.xml
199d9df22efa595aaa9c33575d8019f13e7e6bc10a06a8346cd09fecc57fdc7b  locales-lij-IT.xml
3e162b21502d2951433785551d970de568e0f7b06cd3b55e8dd567a9d0b123af  locales-lt-LT.xml
01294b42627684164999649cb376bb1a694f8d816cd1db2f693361014782543b  locales-lv-LV.xml
60d3cebf7c4f5ec45fec7171bbb21604d12925e64ac2811a568f0c1927946bb7  locales-mn-MN.xml
d1df2e46b1d6fa7f3510604afed360b1463807caf809976413a656f193e343aa  locales-ms-MY.xml
148b44e4ea4dfcb9396d24c679bef734fcfd1513cedf63c694c4484f5270d39f  locales-nb-NO.xml
6e5e7f23ed696903b05e36d766b4334b6a6863653d5a1176706df23492deb6d5  locales-nl-NL.xml
16bca07435dc6461bfa52221063fe3a94cce51e022e2b9ae625b38c3b5812d76  locales-nn-NO.xml
5b22373c95d7fe571e1a3df75e6f73c71298e1c2c13e1eb4944c38c4d255f8f2  locales-pa-PK.xml
6b87b767e2b08bdd3fd18f459b0001c30fc9980c53d90dea3e3c166d6c23327f  locales-pl-PL.xml
f67d781260405ea7617d43e20eb0c363e4e3db4e420d9b017ba9c9c2b797e12b  locales-pt-BR.xml
319c2d60bd46355155f549b646078c345e492309b2347db5ea309d2469b689b3  locales-pt-PT.xml
578a95c8b3d7dac6013e0fadbb31dd8d925f27f2b9ed97fbc7e718c449ceef2b  locales-ro-RO.xml
382aaf40e674267ede7fbb5529a721a9edb5f127970f93278b2a62596c186071  locales-ru-RU.xml
51600e20de1f57ab128af5f6a8b1a79b3a65bb1c03d39f075a73a484bdf573e0  locales-sk-SK.xml
73e67a69a2105edac46742079ec42b5b06e4edc29a028506366da4429dc4161f  locales-sl-SI.xml
dd5cba7677eb65ee6c2f4b72f542430a28f8021a269728a1004b8f2c44360c49  locales-sr-Cyrl-RS.xml
08d2f2534c202ed9d6f93c35609971926e954848403d05c6004b2e3e4bb8a240  locales-sr-Latn-RS.xml
f0c6bdc4974f2df06ee250ffcec585f5665c230b3e7bc047b0b0ad6e328154ba  locales-sv-SE.xml
fc076aca10db217767fe1f5351e6cd5a41c58de069d691c5750fc96d08c5438b  locales-th-TH.xml
3aa28cf29e92ae69cfaaa433d28e8a7cb53d2955c545679d2288c355dc8e2c57  locales-tl-PH.xml
018b01a383c0e619c5366146b339f3a79cff594738f12c3012733c0f97e9680d  locales-tr-TR.xml
e967c8d1a13606d918c1074e0fc4d10add62f5eff56eadb42c25b3dad78e580d  locales-uk-UA.xml
5d06474f045a78fd15a4c7e1f9a01bd63e1bbb3b982bef5f5bc9a9d931141c2e  locales-vi-VN.xml
95cebc667f2da8fb5b9864e49941e3f867d59f79feba929bc58e8ed6bfd4d582  locales-zh-CN.xml
207f39ff0c6f287fbffbd08d48b263d6aee8053125b7db54f4ef26899f5a7912  locales-zh-TW.xml
```

Apart from the default style and these locales, the CSL styles in this repository are test fixtures written by Folioforge contributors.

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

## Macros in `ms` output

- `crates/folio-formats/src/roff/writer.rs`: bibliographies in `ms` output define the macros `CSLENTRY` and `CSLP`, as Pandoc's output does. They were written from the output of the Pandoc 3.14 binary, not from its source, and are kept to the few requests that matching output needs.

## Translated headings

- `crates/folio-formats/src/html/terms.rs`: the words for "Abstract", "List of Figures" and "List of Tables" in other languages. They are standard short phrases, chosen to agree with the captions of LaTeX's `babel` package (its `babel-*.ini` locale files, by Javier Bezos and contributors, LPPL 1.3). Dutch is written with the letters `ij` instead of the single character. They were not taken from Pandoc's translation files, which are GPL-licensed, and they differ from Pandoc's words in some languages.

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

## Notices of linked crates

These crates are compiled into the binary, and their licenses ask for the notice in copies. `sha1` 0.10.7 (RustCrypto) is used under Apache-2.0, whose text is in `LICENSE-APACHE`.

### `fancy-regex` 0.16.2 (MIT)

```text
The MIT License

Copyright 2015 The Fancy Regex Authors.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### `icu_normalizer` 2.1.1 (Unicode-3.0)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2020-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0

—

Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.
ICU 1.8.1 to ICU 57.1 © 1995-2016 International Business Machines Corporation and others.
```
