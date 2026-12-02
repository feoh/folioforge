# CSL JSON reader

`folioforge -f csljson -t json refs.json` reads a CSL JSON bibliography into the document model the way Pandoc 3.14 does. The implementation is in `crates/folio-formats/src/csl/` (`reader.rs`, `json.rs`, `markup.rs`, `date.rs`). It sits next to the existing CSL JSON writer in the same module and has no new dependencies. It never renders citations and never invokes Pandoc, a shell or the network.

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

## Limitations

- Error messages for JSON syntax errors other than the pinned ones (for example invalid escapes, or the exact snippet the reference quotes after `Unexpected`) are close to the reference but not byte-identical. Exit codes differ by design: 2 versus 64.
- Non-UTF-8 input is rejected instead of being decoded as Latin-1.
- Behavior was surveyed over several hundred ad-hoc oracle probes, all of which match. Combinations outside the pinned fixtures (for example unusual mixes of quotes and tags) are not guaranteed.
