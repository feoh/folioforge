# RIS reader fixtures and reference probes

`mixed-records.ris` was authored specifically for Folioforge by the RIS-reader contributor (fictional records and people; no external bibliography was copied). It exercises two independently terminated records, repeated authors and keywords, a page range, identifiers, and unsupported `N1`/`CY` fields. The expected policy for unsupported tags is to ignore them. `tab-options.ris` isolates a literal tab inside a title field; Pandoc normalizes it to a single title space regardless of tab width or preservation, as captured by the no-op option cases.

Pinned behavior was probed with the official Pandoc 3.14 Linux x86-64 archive specified by `compat/3.14/manifest.json` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). Probe command:

```sh
pandoc -f ris -t json mixed-records.ris
```

`mixed-records.expected.json` is the captured stdout. In this probe Pandoc maps records to CSL `references`, emits the `nocite` wildcard, maps `ID`, repeated `AU`/`A1`, `TI`, `T2`, `PY`/`Y1`, `VL`, `IS`, `SP`+`EP`, `DO`, and `KW`, and ignores `N1` and `CY`. Repeated keywords follow the pinned reader's observed reverse order and are serialized as a CSL metadata string.

Recovery probe `recovery.ris` deliberately omits `ER` before a second `TY`; Pandoc 3.14 reads both as one record in which the first occurrence of each tag counts. `recovery.expected.json` is the captured output. The pinned reader rejects blank lines, untagged wrapped-title continuations, and a truncated final record with exit 64; the candidate rejects these without panicking and retains the diagnostic substring. `mixed-records.ris` uses CRLF line endings and includes repeated authors, an absent year, and unknown tags. Fixture content is fictional and CC0-1.0; no external bibliography was copied.

`fields.ris` is a Folioforge-authored set of small records for name forms, page parts in either order, repeated tags, dates, generated and repeated ids, type codes and tag spacing.
