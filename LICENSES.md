# Licensing and provenance

Folioforge is free software under the GNU General Public License, version 3 or any later version (`GPL-3.0-or-later`); see `LICENSE`. New contributions must be original or have documented provenance and a license that is compatible with it. Record third-party components and their license/attribution before adding them; retain required notices. Do not add code from Pandoc or its libraries, copied or ported, without naming it under "Code based on Pandoc and related projects" below. Do not redistribute the Pandoc program with application artifacts.

Until 2026-12-29 the code was offered under MIT or Apache-2.0. Those terms still hold for the revisions published under them, except for the parts that were not Folioforge's to offer (see "Earlier revisions" in the two sections on Pandoc below), and for test fixtures whose README names them; their texts stay in `LICENSE-MIT` and `LICENSE-APACHE`. Version 3 is needed because some linked crates are under Apache-2.0 only, which version 2 does not allow.

Pandoc 3.14 may be downloaded by test tooling from its official release for oracle comparisons, with checksum verification and GPL terms recorded in the test environment. It is not a runtime dependency. Reference output fixtures, templates, fonts, media, and slide assets require individual provenance and license review; do not add them merely because they are available in Pandoc's distribution.

## Code based on Pandoc and related projects

Parts of Folioforge's source are based on the source code of Pandoc and of libraries that Pandoc uses. The session logs of the AI agents that worked on Folioforge show that, for many formats, they worked from what they remembered of that source code and then compared the results with the Pandoc 3.14 program. Some comments in the code call it a port. In other places the logs state the intent to write independent code. The logs do not show how close any part is to the original.

This notice therefore covers all of Folioforge's format code: every reader and writer, and the code that they share, such as citations, templates, formulas and text layout. Any of it may be based on the projects below. The logs have such remarks about most of the readers, among them those for Markdown and CommonMark, the wiki formats, Org, reStructuredText, man, mdoc, BibTeX and CSL JSON.

A keyword search of the logs found no command that opened source files of Pandoc's readers or writers. For DokuWiki, an agent did list names and strings from the compiled interface file of that reader in Pandoc 3.11, and other logs mention such files. The log for Vimwiki speaks of reading that reader's source, but shows no command that did so. The search can have missed something.

**Pandoc**, <https://github.com/jgm/pandoc>. Copyright (C) 2006-2024 John MacFarlane. GNU General Public License, version 2 or any later version; Folioforge uses it under version 3 (`LICENSE`), without any warranty. Pandoc's `COPYRIGHT` names these holders for single modules, all under the same license:

| Modules | Copyright |
| --- | --- |
| Muse writer | 2017-2020 Alexander Krotov |
| Texinfo writer | 2008-2024 John MacFarlane and Peter Wang |
| OpenDocument writer | 2008-2024 Andrea Rossato and John MacFarlane |
| Org writer | 2010-2024 Puneeth Chaganti, John MacFarlane, and Albert Krewinkel |
| ZimWiki writer | 2017 Alex Ivkin |
| Docx reader | 2014-2020 Jesse Rosenthal |
| Textile reader | 2010-2024 Paul Rivier and John MacFarlane |
| TikiWiki reader | 2017 Robin Lee Powell |
| JATS reader | 2017-2018 Hamish Mackenzie |
| EPUB reader | 2014-2024 Matthew Pickering and John MacFarlane |
| Org reader | 2014-2024 Albert Krewinkel |
| Jira reader and writer | 2019-2024 Albert Krewinkel |
| FB2 reader | 2018-2019 Alexander Krotov |

**Libraries** that Folioforge's code may be based on (for `skylighting` see "Embedded syntax definitions" and "Embedded stylesheet rules"):

| Library | Used for | Copyright | License |
| --- | --- | --- | --- |
| `asciidoc` | AsciiDoc | 2025 John MacFarlane | BSD 3-clause |
| `citeproc` | citations, BibTeX and CSL JSON | 2020 John MacFarlane | BSD 2-clause, below |
| `commonmark`, `commonmark-extensions` | CommonMark | 2018-2021 John MacFarlane | BSD 3-clause |
| `djot` | Djot | 2023-2024 John MacFarlane | MIT |
| `doclayout` | text layout | 2016-2024 John MacFarlane | BSD 3-clause |
| `doctemplates` | templates | 2009-2019 John MacFarlane | BSD 3-clause |
| `haddock-library` | Haddock | 2002-2010 Simon Marlow | BSD 2-clause, below |
| `jira-wiki-markup` | Jira | 2019-2023 Albert Krewinkel | MIT |
| `pandoc-types` | the document model | 2006-2023 John MacFarlane | BSD 3-clause |
| `parsec` | the rules by which many readers go back and try again | 1999-2000 Daan Leijen, 2007 Paolo Martini | BSD 2-clause, below |
| `tagsoup` | scanning of HTML tags | 2006-2019 Neil Mitchell | BSD 3-clause |
| `texmath` | formulas | 2009-2012 John MacFarlane, 2014 Jesse Rosenthal, 2014 Matthew Pickering | GPL, see below |
| `typst` | Typst | 2023 John MacFarlane | BSD 3-clause |

The text of the BSD 3-clause license stands under "Embedded stylesheet rules", and that of the MIT License under "Embedded syntax definitions". They apply here with the copyright lines of this table. The third clause differs in who it names: Neil Mitchell for `tagsoup`, and "the copyright holder" and "its contributors" for `asciidoc`. The license files of `commonmark`, `commonmark-extensions`, `doclayout` and `doctemplates` have the unfilled words "Author name here" in that place.

`texmath` states its license as `GPL-2` in its package description and includes the text of version 2. The copyright file of Debian's package `haskell-texmath`, from which the copyright line above is taken, gives it as version 2 or any later version. Folioforge relies on the later-version terms.

The BSD 2-clause license, for `citeproc`:

```text
BSD 2-Clause License

Copyright (c) 2020, John MacFarlane
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

The BSD 2-clause license, for `haddock-library`:

```text
Copyright (c) 2002-2010, Simon Marlow
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the
   distribution.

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

The BSD 2-clause license, for `parsec`:

```text
Copyright 1999-2000, Daan Leijen; 2007, Paolo Martini. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice,
  this list of conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright
  notice, this list of conditions and the following disclaimer in the
  documentation and/or other materials provided with the distribution.

This software is provided by the copyright holders "as is" and any express or
implied warranties, including, but not limited to, the implied warranties of
merchantability and fitness for a particular purpose are disclaimed. In no
event shall the copyright holders be liable for any direct, indirect,
incidental, special, exemplary, or consequential damages (including, but not
limited to, procurement of substitute goods or services; loss of use, data,
or profits; or business interruption) however caused and on any theory of
liability, whether in contract, strict liability, or tort (including
negligence or otherwise) arising in any way out of the use of this software,
even if advised of the possibility of such damage.
```

**Earlier revisions.** Folioforge's revisions before 2026-12-29 were offered under MIT or Apache-2.0 and did not name these sources. For any part that is based on Pandoc or `texmath`, that offer was not Folioforge's to make: those parts are under the GPL in those revisions too.

## Embedded data tables

- `crates/folio-formats/src/common/entities.rs`: HTML5 named character references from the WHATWG HTML Living Standard (CC BY 4.0, © WHATWG), generated from Python's `html.entities.html5` copy of that list.
- `crates/folio-formats/src/common/emoji.rs`: emoji alias to code point pairs from GitHub's gemoji database (MIT License, © GitHub, Inc.), restricted to the aliases the pinned Pandoc 3.14 CommonMark reader recognizes.
- `crates/folio-formats/src/layout/punctuation.rs`: the code points of the general categories P* from the Unicode Character Database 15.0 (Unicode-3.0, © Unicode, Inc.), generated with Perl's copy of that database. The text of the license stands under `icu_normalizer` below.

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

## Embedded syntax definitions

- `crates/folio-formats/data/syntax/`: 176 syntax definitions in the format of KDE's KSyntaxHighlighting, from the package `skylighting-core` 0.15.0.1, which Pandoc 3.14 uses. Source: <https://github.com/jgm/skylighting>, tag `0.15.0.1`, directory `skylighting-core/xml` (archive <https://github.com/jgm/skylighting/archive/refs/tags/0.15.0.1.tar.gz>, SHA-256 `9851b4e4e111f6cfb31d4583c1b0c962d352dc375703364055ebee58d9ef00e9`). Their authors are named in the files. The files are unmodified, stay under their own licenses and are embedded in the binary with all their notices, in one compressed archive that `crates/folio-formats/build.rs` makes.

The table says for each file which license it states and where: in the attribute `license` of its `language` element, in a comment, or not in the file itself. "Debian" means that `debian/copyright` of Debian's source package of KF6 `syntax-highlighting` names the license for this very file (as `data/syntax/FILE`); its entry for all other files was not used.

All of them can be part of a work under version 3 of the GPL. A file that says GPL or LGPL without a version may be used under any version. Version 2 of the Library GPL (section 3) and version 2.1 of the Lesser GPL allow the terms of the GPL, version 2 or any newer one, instead of their own; that is how the files under these versions alone are combined with Folioforge. `LICENSE-LGPL-2.0` and `LICENSE-LGPL-2.1` hold these two licenses.

These 19 files of the package are left out. Folioforge's own lexers, written from observed output, stand for them, also where rules of other files refer to them:

- `jira.xml`: GNU Free Documentation License (attribute)
- `mediawiki.xml`: GNU Free Documentation License (attribute)
- `r.xml`: GPL, version 2 (attribute and comment), with no later version
- `ada.xml`, `c.xml`, `coldfusion.xml`, `cs.xml`, `debiancontrol.xml`, `desktop.xml`, `diff.xml`, `idl.xml`, `lua.xml`, `objectivec.xml`, `opencl.xml`, `php.xml`, `postscript.xml`, `rest.xml`, `sci.xml`, `sgml.xml`: no license is stated, neither in the file nor for it by Debian.

| File | License | Stated in | SHA-256 |
| --- | --- | --- | --- |
| `abc.xml` | LGPL | attribute | `b4283871aa41e3efbf8975c4bc96d517b1df30a343d6fcb6b3b47c4e3121b167` |
| `abnf.xml` | MIT | attribute; comment | `a0335e70534584cb0e71b14ea13a9330ef52d0c4a46aa3be6686748a8ceeadf4` |
| `actionscript.xml` | LGPL | attribute | `4e9216cad4283e0bfd2fadf61dad450f894cfe5fbc0d3f1657d68a1ef51bbf3b` |
| `agda.xml` | LGPL | attribute | `4b71792f47b8f65a0535e1a2e42d1c853755f53b686cb3117259469b60ef61f5` |
| `alert.xml` | MIT | attribute | `77de7e15df538164a501fe9e44cc58653cd74300ff42d101e618f8314457ecaa` |
| `apache.xml` | LGPL | attribute | `5c79553716f924fd870ebd9aee7c477301d58f26efe6ba8d157be3db4b27c9bd` |
| `asciidoc.xml` | MIT | attribute | `b1f9d497984ddef7ca4f084511354e59499f4bc4ad7b969abfbf0b069f713de2` |
| `asn1.xml` | GPL | attribute | `0746adaadc946d56f46931b8c0ba58c6a9421ac9ab302d552dabd0d9c93060a2` |
| `asp.xml` | LGPL | attribute | `9ce689e3553a50274937960f4799b42ac4b275f1a5c74596ec4e80ec1dbc6e7e` |
| `ats.xml` | LGPL | attribute | `1949545e089643fdb2139dc66d95645f180a9864f5d74a45ff805ead080298bd` |
| `awk.xml` | LGPL | attribute | `734e087a0d58fb22455f1f12c99f9fd4aa24ea568c6385caef3f6336ff31396d` |
| `bash.xml` | LGPL | attribute; comment | `88ac0563489206bb8f6f036c11bedd75f3ec2da95f18b70edd0978796278579a` |
| `bibtex.xml` | LGPL | attribute | `04ef9458201931ed2a8d2ab59903ee36d82ffce9459cd4fe69ff9d5f72c95038` |
| `boo.xml` | LGPL | attribute | `7c90a38406b28cdd42680d91948850cb919dfd92de10cbe8227c08def987a955` |
| `cabal.xml` | MIT | attribute | `74848401799b97d225c9ac148be7a9adbb213c59708d63284ab5d67cb5753605` |
| `changelog.xml` | MIT | attribute | `5a2fd751ad40d991a9e4e78c9fc515f70ece63f4419ef626be47bb4363bb2079` |
| `clojure.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `6024984c88d9a762975dc66b44e695af3462a960c5775cd61a5a84ff62743c7d` |
| `cmake.xml` | LGPLv2+ | attribute; comment: LGPL-2.0-or-later (SPDX) | `9b2c6126bf1cae82fbd22ed5410538512efbe1b951f41475b80c81983be2b33e` |
| `cobol.xml` | MIT | attribute | `dd3ea6ff6fccd894e250e3ca631a681c93e64ea70e287400da2b3244f99d192b` |
| `coffee.xml` | MIT | attribute | `e2a540dbb1c7b199ec296b2f4027b92b64d544042133a2f2b1ff90163dd36548` |
| `comments.xml` | MIT | attribute | `7662719e40c5d618b9c03bd937fb55da17b91d9c777dff06197db112f01e58fb` |
| `commonlisp.xml` | MIT | attribute | `a02a71d04a5c18b52a24e8689c65680820e51513979143a4d1c2b53031fddb1b` |
| `context.xml` | GPL | attribute | `052d2ee82636834221d4c34c08457cd1616f4d0033963d8d1d744d51b57c2b13` |
| `cpp.xml` | LGPL | attribute | `0d71ac17c1f9442bf1ccbd3224d1079fddf62a1ed9ef325660c9b3f9ac76c27f` |
| `crystal.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `5ec0e3631df85bef4fdc44e2ad4b42a23a8d9a5d108a058bcc60f3c251cb66ef` |
| `css.xml` | LGPL | attribute | `fefc666388fd0a9ebf57ee889c33296bf940ee16b7d453d7a582fc3b6763c995` |
| `csv.xml` | MIT | attribute | `b6f43ea5ef2733c74da2b874944dbcd344a027771c2e0a0e6ab93a3a26608d2f` |
| `curry.xml` | LGPL | attribute | `de3c9e49bcd82c283c9f70331f00937aeeb1ce10725d84bae85056d69bd1c7d8` |
| `d.xml` | LGPL | attribute; comment | `8ba0ae22af9e8116b842266447b0d5bf78646e22b962d5cf96fa38420d13be1b` |
| `dart.xml` | MIT | attribute | `2cc28f146e8c4349234815cbfb703eec0dff4c362fb8d761f6e4f4b9a3641e13` |
| `default.xml` | MIT | attribute | `8cfab1b7dda0c2263910e1e28b7b4b281467c3b2944dbd65214c93ac5c42c3d5` |
| `djangotemplate.xml` | LGPL | attribute | `5fa783d8b7d1670377f2497e9336faaf12688cb3095c99fadae6142641520e2e` |
| `dockerfile.xml` | MIT | attribute; comment | `b22f001034f34eaa2bc49c300b9ac868b9b177887425e2b1ef91b5b99be24624` |
| `dosbat.xml` | LGPL | attribute; comment | `ee2ea0531664664efdcf0042a41a42d12a6dd53d3072d7c5c689761d8f87bab5` |
| `dot.xml` | MIT | Debian | `aedf4acb3df21697786ff9c1bd39633dc5d423082cf8884dee5bfe813c8aa9a3` |
| `doxygen.xml` | MIT | attribute | `8f3fe469a33f4ed1eab33414d26e7ec2a1b6d869bf07bd5183cd63d6954e563d` |
| `doxygenlua.xml` | MIT | attribute | `ec03580e57d69dbc8b95fb4a3fa54e5b396cd9c7060d672567e8b3f1599113e4` |
| `dtd.xml` | LGPL | attribute | `8fb7e468a165e4a1ba9187762240a48544e3a306cda920e8929fed83329ce199` |
| `eiffel.xml` | MIT | Debian | `777e32c3425777d713e3cd1ae06dbaf1d0f04588d857b80d8259ea514ba42bee` |
| `elixir-eex.xml` | MIT | attribute | `d26205653906e8f90b7377468e5c6ca8fe346f341a76f461ea36853769e30849` |
| `elixir-heex.xml` | MIT | attribute | `2689d032af4bdaf5f488ff3c7db6c25c81db4ee7615d0d0f7907f845951402bf` |
| `elixir.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `b7919dd076eeeee054fe4e337235e6d4d7351bf9c8885e836ce5ddfd3e337687` |
| `elm.xml` | MIT | attribute | `0a34b0dd06d4a5b55f47828d355a654f2db325f5c85a939c9c9783fbd50eb035` |
| `email.xml` | MIT | attribute | `cb292567b826d8c8cd026038b1d6ebb390a434449a03fc220851b948aaccdc2c` |
| `erlang.xml` | LGPLv2 | attribute; comment: Library GPL 2 | `c2e0c23d350d259446d630d334bbce106b37f1287f2f0efada940ef56c32d635` |
| `fasm.xml` | GPL | attribute | `bee2acead377d9375decbdd837f2cda3c66360e6b964d1a4d55e437204d9fffe` |
| `fortran-fixed.xml` | MIT | attribute | `7a00814cade098ce9725db5272394fdee09d62e7a3917b8b06ff1cefd03a5f05` |
| `fortran-free.xml` | MIT | attribute | `6db23ef1e535dcc23210b164ad50d16329bd3ee09f9b6d624b1e9eb3a48df459` |
| `fsharp.xml` | LGPL | attribute | `f81960676c4dfa57bbef80740b88d3bdb7db182616b141744609fa45737bf97b` |
| `gap.xml` | GPL | attribute | `ceaa7e5a68d2ddff84b0808060d7b692411e6614820c848d32dac2da4826a53e` |
| `gcc.xml` | LGPL | attribute | `85104271e119db352414716cdf88466415937178793464b302b1d616ce769fb8` |
| `gd-script.xml` | MIT | Debian; comment: that of python.xml, own changes MIT | `85d5f0f37bef41b97a6f6d2907e16efbf1a714ba656ad7379e8dfa453062d2b8` |
| `gleam.xml` | MIT | attribute; comment | `6b97f7b0c8c2a469f56a78063c16dd94781523bc031a8dcf0a9f578db05c6a14` |
| `glsl.xml` | LGPL | attribute | `d8eac3ecd99d6d42ab051a402c1b44324dca2bd495967358048a39c18e7bfd43` |
| `gnuassembler.xml` | GPLv2+ | attribute; comment: GPL 2 or later | `d62674a527a85883279d64f20207ade8029665f4ed0aa04306456ff10067bd3a` |
| `go.xml` | GPLv2+ | attribute; comment: GPL 2 or later | `ad87d19b6951ff0b20af264485376e1b760759b8ff2990790b9115ad772df763` |
| `gpr.xml` | MIT | attribute | `3fbd47d0a8e95deab4356bc99fc548d28cfa3f88c2297eb7f2eb709ae967ad87` |
| `graphql.xml` | MIT | attribute | `083894eb6932a21c975ca4a15824f67cde73970889f6ae407e0ab7d6a442d236` |
| `groovy.xml` | LGPL | attribute | `247aa7a27e822a67481112fdd9ddaee710ffa37f95d8872f3c9f9f0eebfbd295` |
| `haml.xml` | LGPL | attribute | `8d5cf1658ea3af4a6d859617ccc07a66ca6a613a9370a8dcac2be32ddc2af8dc` |
| `hamlet.xml` | LGPL | attribute | `823494b72bfe34ded3c4eced33a6c77e270b86694e520f6568217323ea9a2b99` |
| `haskell.xml` | LGPL | attribute | `be422350577cc0e8051162fa882e42c271cd41fce57ae67d01eb9207486134ca` |
| `haxe.xml` | MIT | attribute | `083d46e3b4e0815a12d0cc8b226eab690f7b56f285ec653893f5ff77d7ff9dc1` |
| `html.xml` | LGPL | attribute | `4c2a1fd9adc4277fcef72191c737a3b04d0dd5e4eee397262235e15e0f0a5c56` |
| `idris.xml` | LGPL | attribute | `bac25490a7f21943121e809b460e3f755b00eb2106529beb43187393e07647df` |
| `ini.xml` | LGPL | attribute | `d31c7cc9aaabfb1d43c2457dfff2723084cc3728b567d632c27909f8ffdebf67` |
| `isocpp.xml` | LGPL | attribute | `e7e0fa8c4640c7b25efbe6c22c64f3fd76f0b52d369ebb522a164f1759b1438b` |
| `j.xml` | GPL | attribute; comment: GPL-3.0-or-later (SPDX) | `6336df17ad0ceaada5556e00c2e7c730192054b6e1a279ad869bda5424cae8a5` |
| `java.xml` | LGPL | attribute | `146d4459917657e403f1d8f463f38541717e3706ae0d3000687cb93cf7557ff6` |
| `javadoc.xml` | LGPL | attribute | `8746c8af3c511d55ed789692ffb658fa18a8b662640cdefa1288d79270c00fa2` |
| `javascript-react.xml` | MIT | attribute; comment | `60573ac0bdc420942af3008273f1f0a161058bb75c159f9ecf1277a85020846c` |
| `javascript.xml` | MIT | Debian | `557dd24a0e3525ea069a976b60b0c6e858c2a2cb77a94dc90c331ba4407d45bf` |
| `jinja.xml` | MIT | attribute | `dad56c1d3b7baf019c092153f4014301a0efda7b8c03a80e08daf3ada37f29ca` |
| `json.xml` | GPL | attribute | `16af3055ae961ef45354cb896d5684ac801cf984269102d7dc3bfff829dd61e6` |
| `jsp.xml` | LGPL | attribute | `2df07d8c45f8253a004165fd8a612bbfccaa932f6789b782a5389396834084f9` |
| `julia.xml` | MIT | attribute | `7d9496a62c96850cde1fc2fc0c876dc7903d90cbec714978543d4ab02030fb7d` |
| `k.xml` | LGPLv2+ | attribute | `9b73fd162230c77b4736d78dfacdfeecbfa40f5bb0d719c2c3573bc2040b0643` |
| `kotlin.xml` | LGPLv2+ | attribute | `6f3915625c56458cfaba71c8f3ff285dde49e19811e8c499ed6e26cf8604d16b` |
| `latex.xml` | LGPL | attribute | `bef083730fc283a6e1a42775e4439b0d981c0d9689c269fbe4d12171679a2eeb` |
| `lex.xml` | LGPL | attribute; comment | `27f06677011bbb9f32e098c5af9b93f280af9364d9d99c86abbaedcd993d2803` |
| `lilypond.xml` | LGPL | attribute | `49a6a51590e571a6a212453b93a07eb671a81fa90458275b8d1809ae392830d6` |
| `literate-curry.xml` | LGPL | attribute | `0b0503982719da3882941f384cfa55d2feafb18b471849f0c2362817c1a35bf9` |
| `literate-haskell.xml` | LGPL | attribute | `63c774d01a90cf36c05eb66745d2dc14432b3d5fc92088f0ab3dabe86c5b1753` |
| `llvm.xml` | LLVM Release License | attribute | `d0d8efcfb26acefebd7ce5ffcdc1902da49f94bc58171cc66a8bd75bfbb8d316` |
| `logfile.xml` | MIT | attribute | `876fcef7210b7811d367038fbc9a193bdeaecc1864b146eb3310d81e24519638` |
| `m4.xml` | New BSD License | attribute; comment: BSD, three clauses, full text | `bd68f84f524c1cd2d78bbc51c8728591351c7a6bfd436a7b61b7988f011f6722` |
| `makefile.xml` | MIT | Debian | `4b6b4d1fe6669a9f2d8269e99a0e19e0034700da094c552c2ad5c7a8a7abe30b` |
| `mandoc.xml` | GPL | attribute | `7d76b5cc8c57cb4104db0f45eac4c2887da30dee67c044c9e1dd0b45d05ad00b` |
| `markdown.xml` | GPL,BSD | attribute; comment: GPL and BSD; later changes MIT | `40acd91accfba2074c19f9467493c55fa0d3dfee02d36938d71bafc83811c788` |
| `mathematica.xml` | LGPL | attribute | `97a9eb320a58f850d70eda156d6f49e0e7386d4f9d474b47c97c553c9866c860` |
| `matlab.xml` | MIT | Debian | `7f24db17389464dc882789a60d0943b4380fdd483f0d5bc7da36814fef2c69ea` |
| `maxima.xml` | LGPLv2.1+ | attribute; comment: LGPL 2.1 or later | `8ad5ce813307d2d1c01339528b50d58a405f75a21ccbcc6eecb3a5ee3169bf29` |
| `mermaid.xml` | MIT | attribute | `0c35e513c2478a90855109cfb46e64dda05d3cf2218941511525ecb6331fca10` |
| `meson.xml` | LGPL | attribute | `06eaf2ff69cff2b54261834c0ad47b45d233755188fa8e4e73a0f26567a919ef` |
| `metafont.xml` | LGPL | attribute | `e0da474df62ca34f0f14c49f1a7ebf2ca50da5c39ec6b391ebf6f30d82c65165` |
| `mips.xml` | MIT | attribute | `3fd0a8a0570e66190a056c5604aeab67e36ccb288500990fa60e6c4acdb942eb` |
| `modelines.xml` | MIT | attribute | `f122959f0514666d28c5f99e235c11c076a8245f078759558a79930b090eed00` |
| `modula-2.xml` | MIT | attribute; comment | `9488288223cd2bd035049942facd76b5a6890e4f46b51c0ff7b1c825de794fa5` |
| `modula-3.xml` | LGPL | attribute | `c02d7b8b788dde1f65a5b2ad69a1f14e86599525305fd9cc35cda9cde13f65e0` |
| `monobasic.xml` | GPL | attribute; comment | `a53407fdeb90e75effc8357c4333f34d3486691d4688d8769ca7ed01c171fd9d` |
| `mustache.xml` | MIT | attribute | `798f213faed1dc042cd37310d55b454757f49e414d733321d06a0fe37d78d429` |
| `nasm.xml` | GPLv2+ | attribute; comment: GPL 2 or later | `b294b04cfe5fe9d4f06b73c351b2950c9639f444a801ec4e4aa2dfed5aa07d7d` |
| `nginx.xml` | MIT | attribute | `137cb1089ce0d0408d9e594822660ba2320551577e985822a26c2c11b30307ac` |
| `nim.xml` | WTFPL | attribute | `8e63fbcad3238719d22e0d76c314f219c39219d7d224fc43f74451a93666c397` |
| `ninja.xml` | MIT | attribute | `fe25bc148ed007957bab8d5f5f7e2a348a4816a0e210f94cb834ee1e5d204bf6` |
| `nix.xml` | MIT | attribute; comment | `e78174bd6cc7830b417c015fea450d983f71ebf775a1b78b17ff26969f7a497c` |
| `noweb.xml` | MIT | Debian | `c03c6d8ce2a3e941d9dae543192736bb7aedef8d110e1f288624d16244445ce0` |
| `objectivecpp.xml` | MIT | Debian | `f91c6beefd304c0893ae9721455dc4f3b278eeae598e8052d1beccd8ee9c12cc` |
| `ocaml.xml` | LGPL | attribute | `d866fb6f1436580c1489b9f5580197ae6d67d8fbfc19200f04d09a5d47250979` |
| `ocamllex.xml` | LGPL | attribute | `a517386039f2beddd749a8c81b271da228cc249ee90aceafdbcdd8e6e7dfed42` |
| `ocamlyacc.xml` | LGPL | attribute | `05849a51dfaef946c6ad6da300bed41d097c6dc70b24f34f177828a1d456355f` |
| `octave.xml` | GPL | attribute | `420c76889549c3cdc45ea80f0be4b409101cbb04b20b9139fbd4034804d6bd0f` |
| `odin.xml` | MIT | attribute | `6112140d967c8ddf94f310166a5378a9ff83fc30bdb1d6b04cbdd9d3913cbfbe` |
| `orgmode.xml` | MIT | attribute | `9ef1d737efcd338d467a71626c884476b9de2e82bf64916743a30b73decba7c3` |
| `pascal.xml` | MIT | Debian | `052b15d6dae2c67569094efc49f51ddd2fed41be33ed4b6421ee78534718d514` |
| `perl.xml` | LGPLv2 | attribute; comment: Library GPL 2 | `0dc071d946f1b57037da22aa86b89a5ba1310feac98f6083abf41d5d5769fc04` |
| `pike.xml` | MIT | Debian | `ed77d0fd4d9ca98fbd841fc55ec64624ffe0bf42b660749810bf5535a5630547` |
| `povray.xml` | LGPL | attribute | `e0562892f51a7fa8e06cd268bbaea284241ed38cf3f3f8948a1955232c30efc4` |
| `powershell.xml` | MIT | attribute | `388bc247dd854a8b553231d0a2dccdc4275f2a8e6902505650e0b6413e8eb074` |
| `prolog.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `fd633834a1bd8bd2f2b78fe611082f5ebc822ed676ca13ecb767beecae9ed3c6` |
| `protobuf.xml` | LGPL | attribute | `cbe987311f2862e13c4a238cfc400218190bd564ba6464beab0e35eda4fbd459` |
| `pure.xml` | LGPL, version 2 or later (Library GPL) | comment | `a0ac38999259e41b2dbda862a857d3f325df69c1bfb75dd6d5b671ebe07da839` |
| `purebasic.xml` | LGPL | attribute | `67cd1ee7ce346a4831b8c356454763034c9ba83213aed9215f875f9e00d66822` |
| `purescript.xml` | BSD3 | attribute | `2a83a3c8671c6dd21f841d8e3df021592e4a407422cd740347cfd88acd9d5b33` |
| `python.xml` | MIT | Debian | `bf4a1107d097d6e54def341d33f1f50eee102c7f4959734ae40e737e36e2da0a` |
| `q.xml` | LGPLv2+ | attribute | `e3b48f71fe32361fbae38c7a4fe04b5ce70a650d3e77b1b3be1096699c4c4103` |
| `qml.xml` | MIT | attribute | `5ee1852854d3dffada872c23f1874064288b2c9c542d7bedd4d92ad45ab4387c` |
| `quarto.xml` | GPL | attribute | `48fd08afefc29392073389fce786fd3531751e57f2147dd14e2a6b5731a0329b` |
| `racket.xml` | MIT | attribute | `d40f0c10bdc9683d494cfab8d3fc48190f9822c2c36f27685985605a2aaae314` |
| `raku.xml` | MIT | attribute | `d061baff5c5257e8ec11ea4e9489b77ea2e2fbf49774e031e1e0f57ef66d47a7` |
| `rdoc.xml` | MIT | attribute | `eb86bc8f18622f29457926c64b18c73e1e57f89f1769dc449c9da201c10b4148` |
| `relaxng.xml` | LGPL | attribute; comment | `86e60868b263d340ae8902eee347720cfac52cb2d3f1ab2161ec34221c59143e` |
| `relaxngcompact.xml` | LGPL | attribute | `9341331a88cc5a9ed2de6263edf8797cc200cd0ca8a1b8f467cd48660a942e3c` |
| `rhtml.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `83ba2795d6baf332c3489e59d8c3bbf05a8c3e77caa0d5790fae63d6558b037a` |
| `rmarkdown.xml` | GPL | attribute | `e38ac974bc310287df25ca1a4b13b347dd08fadac4ef691d7eecf20afffea7ba` |
| `roff.xml` | GPL | attribute | `26309aec4dc376b0f5ed484ec3cb0bab96cd95a6ed50065d623ab730bdb1b46d` |
| `rtf.xml` | LGPL version 2.1, or version 3 or later versions approved by the membership of KDE e.V.; or any other license appoved by the emembership of KDE e.V. | attribute | `71d329f4038cb5ad9ea908146a7287c56946d419f02e995f2a629d80d4e31f9b` |
| `ruby.xml` | LGPLv2+ | attribute; comment: Library GPL 2 or later | `9f8d4714966c1b5bc17490bec34e817322b441c6b10a3eba65a87824b7797e10` |
| `rust.xml` | MIT | attribute; comment: MIT, full text | `7a3351e0e471ab63f1dc6006baa575ea32ae95e560b65c394a4562e8554337be` |
| `sas.xml` | MIT | attribute; comment | `8d64009ee702c3860b15cbe3db3baea79d8245f68bcf822f00ece553ee644ed0` |
| `sass.xml` | MIT | attribute | `11c08309fb312f373568384d1e37b74d6cbc380530b4d3888f9763ee330b4494` |
| `scala.xml` | LGPL | attribute | `9115aee0684b1ad82feb3894f49f16f87bbef94438447e69688e96089140e2ec` |
| `scheme.xml` | MIT | attribute | `e8d806d212560b65b79006d3235171be72d3dfc243067073b5932a1c1482d91c` |
| `scss.xml` | LGPL | attribute | `9cd5912f21966723cd967daa9f98c5d63925fa68a466b58cbe4abd245576ec48` |
| `sed.xml` | GPL | attribute | `57c959c64771736c6775687496a8319f97827d96191df2de349489d4912c8669` |
| `sml.xml` | MIT | attribute | `3920bd47f3f93cf8f81c9fae5005af1b8cb9904e2f2c5e77f99b9cc0f3780756` |
| `sparql.xml` | MIT | attribute | `97b400c462841b5fdf636cd4399ccbcb66f42ef07b999713e310e790c1aa7709` |
| `spdx-comments.xml` | MIT | attribute | `7df1b9d68ce977f5693efdb5357d801841072d1fe095476f90e254337a8b224b` |
| `sql-mysql.xml` | LGPL-2.0-only | Debian | `7f11cc6f07ce8cc8cdabd66fd9bc4516787c1bc2fe0cf9a142624cac0f7c93e9` |
| `sql-postgresql.xml` | LGPL-2.0-only | Debian; comment: later changes MIT | `b147dcc8a77396c1bc58ace4e53e64bd050bdcce18d57667654c5021d76da6f8` |
| `sql.xml` | LGPL | attribute | `b5286d7277ad01eec6fd9255abf1935e8ef68fea611bb5db43593b1c73f5978f` |
| `stan.xml` | MIT | attribute | `01ac3fe31bc39b5fd75bc77aba5f0b31fb1e94d082e1bb79415f251a963ac048` |
| `stata.xml` | LGPL | attribute | `d154ff33fab70c5e20402fa567028edf901a22fb225aa40613733313d6939cac` |
| `swift.xml` | MIT | attribute | `29f5116404abe3535d20ee171770aac84024ad54966bbd539365c1138274be4c` |
| `systemverilog.xml` | GPLv3+ | attribute; comment: GPL 3 or later | `820bed99593f9154021ee3dc13ea6d31ce7ebf3a907bab699bab72db3dd0bcea` |
| `tcl.xml` | BSD | attribute; comment | `1a0e538646e3491406d2d895c5be5c6e8ce3e34ca2bcb897670c9c11bb26a30a` |
| `tcsh.xml` | LGPL | attribute; comment | `dae15d9a48c99f48cbff164728f26d527d78f738a35e8c921ac9df7c48dbb6a7` |
| `terraform.xml` | MIT | attribute | `644d6fb72bbf9cae9f53a3736a2dc71d564b251985c4f7b97fbba6ce40fce497` |
| `texinfo.xml` | LGPL | attribute | `f9d43141f98857817baaebca7a7ee27897886050d32ea79711f5dc3cde05a8ad` |
| `textile.xml` | LGPL | attribute; comment: GPL | `86ea9fd14d614c08ef91812430d9a23895f929ee2af1f2f6c2e9016b1c4b0cdd` |
| `tlaplus.xml` | MIT (SPDX) | comment | `4c93bfcb9049e6a513002598d93834e4b987634b9abd26a98d078b89e76e7164` |
| `todo.xml` | MIT | attribute | `c192e0be6a67ed2676c1082fbccfde54272eb1e9f256fc0681e79b444d3973f0` |
| `toml.xml` | LGPLv2+ | attribute | `dca55561e0d678c509defc0d4115f8f62afd6db80c03ce72711463f4e1fd8bb3` |
| `typescript.xml` | MIT | attribute; comment | `4a6a9b25538df9709b6048f5bc3414638d5ea8b29b3c39e06fe4750b2427f655` |
| `typst.xml` | MIT | attribute; comment | `e082807b09e3182de4e7a597068bc67360d76e6846b5b407474a3bcd5bb8e511` |
| `verilog.xml` | MIT | Debian | `9964b32ea64dd5a4f0bb268d086ee80a4a3b6512a5a8c8cb4822063970b5f58e` |
| `vhdl.xml` | MIT | Debian | `5df96ab7362d9ae05008ff130836f10cafb433b3ca7323cf0dc2f197762d1c4e` |
| `vue.xml` | LGPL | attribute | `a4fb7c4422347a751ee1858fcd0e46aa4e4fb3c0c41864e6a1b4f6c9b2157cb3` |
| `xml.xml` | LGPL | attribute | `f46465435b564bcef6d458e1885dd0e2103450984a9e30f3ede44a8ffa1e5ca3` |
| `xorg.xml` | LGPL | attribute | `79a853826501a8423b515945efd0b739873053f150472ed117ef41109e8896db` |
| `xslt.xml` | LGPL | attribute; comment | `6c9732684f89cb37ad9d20fea685e1b5b99c8eb884caec898d4fcf53b636cd65` |
| `xul.xml` | LGPL | attribute | `0b8cadd72a65956850d7a9a63a3c1aaf7c9a9a5bb32b5b19894b5a850da41b3e` |
| `yacc.xml` | LGPL | attribute; comment | `0d70c486f9b86c6d7da84ccede2d908582ccec9075b60054a414aeb717e75b5a` |
| `yaml.xml` | LGPL | attribute; comment: later changes MIT | `e45edb8db191773f405376f2fbb94761925015640bd912a9a78cf5dc57682a16` |
| `zig.xml` | MIT | attribute | `cf47fa718ef1c2d1d3e0be0abc8a3e2a06ca29c4e1a7ea0384e59d4c5e63cfd7` |
| `zsh.xml` | MIT | attribute | `0e7cd630693cc48e94b555086726c718ec91eab717ba80db55a6e77a1aed6a92` |

The MIT License, for the files above that name it:

```text
Permission is hereby granted, free of charge, to any person
obtaining a copy of this software and associated documentation files
(the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of the Software,
and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS
BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN
ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

The three-clause BSD license, for `m4.xml` (Copyright 2011, Cybernetica AS), `purescript.xml` (Gleb Popov) and `tcl.xml` (Irsid - Arcelor Innovation R&D):

```text
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in
   the documentation and/or other materials provided with the
   distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived
   from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS
FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING,
BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN
ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
```

The LLVM Release License, for `llvm.xml` (LLVM Team):

```text
University of Illinois/NCSA
Open Source License

Copyright (c) 2003-2019 University of Illinois at Urbana-Champaign.
All rights reserved.

Developed by:

    LLVM Team

    University of Illinois at Urbana-Champaign

    http://llvm.org

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal with
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies
of the Software, and to permit persons to whom the Software is furnished to do
so, subject to the following conditions:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimers.

    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimers in the
      documentation and/or other materials provided with the distribution.

    * Neither the names of the LLVM Team, University of Illinois at
      Urbana-Champaign, nor the names of its contributors may be used to
      endorse or promote products derived from this Software without specific
      prior written permission.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL THE
CONTRIBUTORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS WITH THE
SOFTWARE.
```

`nim.xml` is under the WTFPL, whose text stands below with the DZSlides template.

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

## Data from Pandoc under the GPL

These parts are from Pandoc 3.14, Copyright (C) 2006-2024 John MacFarlane, <https://github.com/jgm/pandoc/tree/3.14>. Pandoc's `COPYRIGHT` offers them under the GNU General Public License, version 2 or any later version; Folioforge uses them under version 3, whose text is in `LICENSE`. They come without any warranty.

| File | Pandoc's data file | SHA-256 |
| --- | --- | --- |
| `crates/folio-formats/reference/epub.css` | `epub.css`, unmodified | `932ab19ee3371838c3dd65eb770a6515e2730fc1c4bdd5a533984f2e355c8b24` |
| `crates/folio-formats/reference/odt-manifest.rdf` | `odt/manifest.rdf`, unmodified | `aeb297984b26a30bd9a26f304b39bc7d91a2645749b35e7bf3f44c4b9511dc75` |

- EPUB output contains the stylesheet unless `--css` names another; `odt` output contains the package description. `--print-default-data-file` prints both.
- `ABBREVIATIONS` in `crates/folio-formats/src/md/parser/inlines.rs` holds the same 80 words as Pandoc's data file `abbreviations`, in another order. `NOTE_ABBREVIATIONS` in `crates/folio-formats/src/opml.rs` is a shorter list of such words.

**Earlier revisions.** Revisions before 2026-12-29 were offered under MIT or Apache-2.0 and did not name this origin. That offer never covered these parts: the abbreviations and the package description (in the repository since 2026-12-22) and the stylesheet (since commit `c1b554df`, 2026-12-25) were under Pandoc's license in those revisions too.

## Default PowerPoint parts

`tests/compat/pptx/writer/build_reference.py` writes the parts in `crates/folio-formats/src/pptx/reference/`. Their wording and theme colors are Folioforge's. Most positions, sizes and shape names in the slide layouts and masters are the same as in Pandoc's `reference.pptx`. They may be PowerPoint's usual defaults, but where Folioforge took them from is not on record, so Pandoc (copyright and license as above) is named here as a possible source.

Three kinds of small parts are equal to Pandoc's apart from white space. They hold only what the file format asks for:

| Part | SHA-256 |
| --- | --- |
| `ppt-notesMasters-rels-notesMaster1.xml.rels` | `a8f9f9d3bb19a7c2b8848b9108b282597d8962781eb1971d4c50bd13ce7b2ebf` |
| `ppt-slideLayouts-rels-slideLayout1.xml.rels` to `slideLayout11.xml.rels` | `661facc4260c5e3dced3f8f470814019803454684902d6fc7a1f33b90c28be3d` |
| `ppt-tableStyles.xml` | `725acba2a910ac79f676c0ed4e94b1a274484de816b4a175ee3a92202a36e484` |

A test (`tools/xtask/src/provenance.rs`) fails when a file below `crates/`, other than Rust source and test data, equals one of Pandoc's data files apart from white space, and its SHA-256 is neither here nor in the `README.md` of the templates. It does not find partial or edited copies, or data inside Rust source.

## Macros in `ms` output

- `crates/folio-formats/src/roff/writer.rs`: bibliographies in `ms` output define the macros `CSLENTRY` and `CSLP`, as Pandoc's output does. They correspond to macros in Pandoc's `ms` writer, so the notice for Pandoc above covers them. The logs say that they were written from the output of the Pandoc 3.14 program.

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
