# CSL JSON reader

`folioforge -f csljson -t json refs.json` reads a CSL JSON bibliography into the document model the way Pandoc 3.14 does. The implementation is in `crates/folio-formats/src/csl/` (`reader.rs`, `json.rs`, `markup.rs`, `date.rs`). It sits next to the existing CSL JSON writer in the same module. Citation rendering is a separate opt-in offline pass described below; neither path invokes Pandoc, a shell or the network.

## Output shape

- The blocks are empty. Metadata has exactly two keys. `nocite` is the `[@*]` wildcard `Cite`. `references` is a `MetaList` of `MetaMap`s, one per CSL item, in input order. Duplicate `id`s are kept.
- Every item has `id` and `type` as `MetaString`, defaulting to `""`.
- Name variables (`author`, `editor`, `container-author`, … 27 roles) become lists of maps. Each map has `family`, `given`, `dropping-particle`, `non-dropping-particle`, `suffix` and `literal` as `MetaString`, plus `comma-suffix`/`static-ordering` as `MetaBool true` when set (`true`, `"true"` or `1`). Name parts are not parsed further, except that `'` becomes `’`. A plain string in a name list becomes `{family: …}`.
- Date variables (`issued`, `accessed`, `original-date`, `event-date`, `submitted`, `available-date`, `container`) become a `MetaString` in EDTF-like form: `2004-07-09`, ranges joined with `/`, `~` for circa, years shifted so that year 0 is `-001`, and a `y` prefix for years outside four digits. A `raw` string takes precedence over `literal`, which takes precedence over `date-parts`. A raw or bare string is parsed as EDTF first, then with the reference's legacy month-name/season/`m/d/y` heuristics, and is otherwise kept verbatim.
- `DOI`, `ISBN`, `ISSN`, `PMCID`, `PMID` and `URL` given as strings stay `MetaString`. Every other string variable, known or unknown, is CSL rich text and becomes `MetaInlines`: `<i>`, `<b>`, `<u>`, `<sub>`, `<sup>`, `<sc>`, the small-caps/`nocase`/`nodecor` spans, straight and curly quotes (all become `Quoted DoubleQuote`), smart apostrophes, and French narrow no-break spaces. Unclosed or unknown markup stays literal text.
- Numbers that are exact integers become `MetaString` (`2e0` → `"2"`). Unknown variables holding objects, arrays, Booleans or `null` are dropped. Known variables of the wrong JSON type are an error.
- Keys are case-insensitive. Among spellings of one key, the first in code-point order is kept, along with its spelling. `journalAbbreviation`/`shortTitle` are stored as `container-title-short`.
- Leading `name: value` lines and `{:name: value}` fields in `note` are parsed as variables, and the rest stays in `note`. They are applied at the note's position in key order, so they override keys that sort before `note` (such as `author`, `DOI`, `id`, `issued`) but not keys after it (such as `title`, `type`, `URL`).

## Input handling and errors

As in the reference's text-input preparation, a byte-order mark and every carriage return are removed, and raw tabs are expanded to four-column stops before JSON parsing. The top level must be an array or an object with an `items` array. A repeated JSON object key keeps its first value. Non-UTF-8 input is rejected (the reference falls back to Latin-1 with a warning).

Malformed input is an error, never a panic. Folioforge exits 2, where the reference exits 64, and its message contains the reference's text for the pinned cases (`Unexpected end-of-input, expecting …`, `Error in $: key "items" not found`, `Error in $[1]: parsing Map failed, …`, `expected String or Number, but encountered Boolean`). JSON nested more than 512 levels deep and rich-text markup nested more than 256 levels deep are rejected with explicit messages. The rich-text parser is linear-time even for long runs of unclosed openers.

## Extensions

The reference lists only `east_asian_line_breaks` (off by default) for `csljson`, and it is accepted here. When enabled, a `SoftBreak` between two East Asian wide characters is removed from every `MetaInlines` in the metadata. The default (off) is a pinned differential case (`csljson-reader-east-asian`). The runner passes no reader extensions, so the on state is pinned by `east-asian-extension-on.expected.json` and checked in `crates/folio-formats/tests/csljson_reader.rs`. Any other extension is rejected.

## Evidence

The fixtures, the reference outcomes and their provenance are in `crates/folio-formats/tests/compat/csl/reader/README.md`. The pinned cases are the `csljson-reader-*` entries in `compat/3.14/conformance-cases.json`, and the command below runs all 18 of them:

```sh
cargo run --locked --offline -p xtask -- compat reader csljson \
  --pandoc /path/to/pandoc-3.14/bin/pandoc --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

## Offline citeproc subset

Citeproc is opt-in; without `--citeproc`, citation nodes pass through unchanged. The supported CLI form is `--citeproc --csl FILE`, where `FILE` is a local independent CSL in-text style. No network lookup or implicit style selection occurs. Author-date and numeric output are determined by the supplied style; the tests pin both against Pandoc 3.14.

The bounded pass resolves ordinary citation groups from document `references`, preserves repeated citations, warns on missing keys and emits the style-shaped `missing?` marker. It supports simple textual prefixes, page locators in `p. N` suffixes, `SuppressAuthor` in-text citations for author-date styles, and bibliography selection through `nocite` (including `@*`). The CLI loads local `.bib`, `.bibtex`, `.biblatex`, `.json`, `.yaml`, `.yml` and `.ris` bibliography files via repeatable `--bibliography` options. Files are opened through `ConversionContext`, which restricts access to explicitly granted local roots and enforces resource quotas; there is no network lookup. It appends a `Div#refs` containing rendered bibliography entries. Pandoc 3.14 plain-output reference cases and their source/style provenance are in `crates/folio-formats/tests/fixtures/citeproc-*` and are exercised in `crates/folio-formats/tests/citeproc.rs`.

Unsupported features are rejected or intentionally omitted: dependent/note styles, citations inside inline notes, `AuthorInText` mode, multi-item groups with affixes, groups mixing resolved and missing keys, suffix locators other than `p. N`, non-in-text styles, locale syntax not accepted by Hayagriva's CSL parser, locale identifiers absent from both the style's embedded locale data and the offline archive, and general CSL parity. The locally authored `citeproc-range.csl` fixture pins CSL `collapse="citation-number"` output for four consecutive citation numbers against Pandoc 3.14; `citeproc-year-suffix.csl` pins year-suffix disambiguation for two same-author/same-year references. These cases demonstrate the tested configurations only, not the full numeric-collapsing or CSL disambiguation rule sets. Bibliography formats are parsed by existing local readers, but their complete feature-specific parity has not been established. A style's `default-locale` is case-insensitively normalized against available locale identifiers and honored using matching embedded terms and the matching archived locale, then Hayagriva's mapped regional fallback, language fallback, and English fallback; malformed identifiers and valid-but-unavailable locales are rejected. No locale is fetched over the network. The output format adapters still decide how the rendered AST is represented.

The Pandoc 3.14 oracle binary used to author and recheck the fixtures was `/tmp/pandoc-3.14/bin/pandoc` (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The checked oracle commands (run from the repository root) were:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=json crates/folio-formats/tests/fixtures/citeproc-slice.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-slice.json
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=plain --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-author-date.csl crates/folio-formats/tests/fixtures/citeproc-slice.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-author-date.expected.txt
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=plain --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-numeric.csl crates/folio-formats/tests/fixtures/citeproc-slice.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-numeric.expected.txt
```

The additional local probes use the corresponding `citeproc-range.md` and `citeproc-year-suffix.md` sources and CSL styles:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=json crates/folio-formats/tests/fixtures/citeproc-range.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-range.json
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=json crates/folio-formats/tests/fixtures/citeproc-year-suffix.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-year-suffix.json
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=plain --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-range.csl crates/folio-formats/tests/fixtures/citeproc-range.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-range.expected.txt
/tmp/pandoc-3.14/bin/pandoc --from=markdown --to=plain --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-year-suffix.csl crates/folio-formats/tests/fixtures/citeproc-year-suffix.md --wrap=none > crates/folio-formats/tests/fixtures/citeproc-year-suffix.expected.txt
```

The range oracle prints `Consecutive [1–4].`; the author-date oracle prints `Same author and year (Doe 2020a; Doe 2020b).` Both outputs include their generated bibliography. The exact outputs are asserted after processing the oracle-generated Pandoc JSON through Folioforge's citeproc integration path. All sources and styles are local. The Pandoc binary SHA-256 is `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`.

The Hayagriva dependency has its `archive` feature enabled for offline locale data. Hayagriva's `NOTICE` identifies archived CSL styles and locales as Creative Commons BY-SA 3.0; the condition is documented here and must be respected for redistribution. The citeproc pass supplies only the requested locale, Hayagriva's mapped regional fallback, its language fallback, and English fallback to the renderer. It does not fetch locale data over the network. No upstream CSL style or locale file has been copied into this repository. The small CSL XML styles in the citeproc fixtures are locally authored test styles.

## Limitations

- Error messages for JSON syntax errors other than the pinned ones (for example invalid escapes, or the exact snippet the reference quotes after `Unexpected`) are close to the reference but not byte-identical. Exit codes differ by design: 2 versus 64.
- Non-UTF-8 input is rejected instead of being decoded as Latin-1.
- Behavior was surveyed over several hundred ad-hoc oracle probes, all of which match. Combinations outside the pinned fixtures (for example unusual mixes of quotes and tags) are not guaranteed.
