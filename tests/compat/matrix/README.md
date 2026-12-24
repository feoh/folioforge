# Conversion-matrix fixtures

One representative document per registered reader. `xtask compat matrix` crosses each one with every registered writer under default options; `compat/3.14/matrix-fixtures.json` maps reader names to files.

## Provenance

Every file here was written for Folioforge. None is copied or adapted from Pandoc's test suite, a standards document, or a third-party project. Prose formats tell the same story, a tidepool survey handbook, using the constructs each format can express: headings, inline styles, nested lists, links, notes, tables, an image, code, math and metadata. Record, sheet and slide formats carry equivalent survey data.

- `limpet.png` is a 12×8 RGB gradient produced from a formula. It is the only media file, and no fixture names a remote image or include, so a matrix run needs no network. `https://example.org` addresses are link targets only.
- `docx`, `odt`, `fodt`, `epub`, `pptx` and `xlsx` are written by `build_packages.py`, which spells out every package part. Members are stored uncompressed with a fixed timestamp, so a rebuild is byte-identical. Run `python3 tests/compat/matrix/build_packages.py --check` (Python 3.12 or later) to compare the checked-in files with their source. Their SHA-256 digests are in `matrix-fixtures.json` and an `xtask` test verifies them; update both together.
- `native.native` was written by hand. `json.json` and `xml.xml` are that same document serialized by pinned Pandoc 3.14 (executable SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`), with the JSON re-indented:

```sh
pandoc --from=native --to=json tests/compat/matrix/native.native |
  python3 -c 'import json,sys; json.dump(json.load(sys.stdin), sys.stdout, ensure_ascii=False, indent=1); print()' \
  > tests/compat/matrix/json.json
pandoc --from=native --to=xml --standalone tests/compat/matrix/native.native > tests/compat/matrix/xml.xml
```

`gfm.md`, `commonmark_x.md` and `native.native` (and so `json.json` and `xml.xml`) carry one invented `references` entry, so that the `biblatex`, `bibtex` and `csljson` writers have something to compare. Among the readers that are not bibliography formats, only these, `markdown`, `jats` and `bits` can express a reference under their default extensions; the other formats' bibliography outputs are empty for any input.

The `features` in `matrix-fixtures.json` list what pinned Pandoc 3.14 finds in each file, so a construct Pandoc drops while reading (an FB2 table, for example) is not claimed. No expected output is stored: both programs run on every matrix run.
