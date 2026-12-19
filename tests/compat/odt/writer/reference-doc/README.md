# ODT writer reference-document cases

These two locally authored ODT reference packages pin the reference-style pass-through behavior implemented for ODT. They contain a stored `mimetype` member followed by a minimal authored manifest, content document, and `styles.xml`; no Pandoc distribution data is used. SHA-256: `reference-a.odt` is `603385d7ddcd24d5fef85017ad653496431ae5c462b3874a648f29e561958ebe`; `reference-b.odt` is `b0ae7f49810c2d13f419ac4ab890d93e5952bf5c0b40a89cc5d4ebdc967c4b23`. Each case converts the same independently authored JSON document using the same `--reference-doc=reference-doc/reference-{a,b}.odt` argument for Pandoc 3.14 and Folioforge. The candidate and oracle receive the same case `writer_options`; the runner sets both subprocess working directories to the JSON fixture's parent, so these relative paths resolve identically. The behavior check is whether the selected custom paragraph style survives into output `styles.xml`, verified separately for both outputs as recorded below.

| Case | Authored reference style | Pandoc 3.14 | Folioforge |
|---|---|---|---|
| `reference-a.odt` | `StandardA` | `StandardA` present; `StandardB` absent | `StandardA` present; `StandardB` absent |
| `reference-b.odt` | `StandardB` | `StandardA` absent; `StandardB` present | `StandardA` absent; `StandardB` present |

Both runs were made with the explicitly selected executable `/home/feoh/.cache/pandoc-3.14-unpacked/pandoc-3.14/bin/pandoc`; its verified executable SHA-256 is `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. The output `styles.xml` SHA-256 values were:

| Case | Pandoc | Folioforge |
|---|---|---|
| `reference-a.odt` | `1c5fcfcccd23b23bb6ef193d20229de283f7038abf1d71e4bd0151b5721d6a8f` | `1858decdad3b79b078ceb81ba05ae6ef3802ebb1de88a114e57198e66c2804af` |
| `reference-b.odt` | `4f3a2749b24c4440e35c6afaaa7d7e469b1d280f999e7ab3604a63b02dd6270b` | `fa855f4ae175d9f06122e8fa91ab47cdc8532d23b208dbb9413262c68bf3e7ed` |

The different full-part hashes are expected: the writers emit different generated styles around the selected styles. The pinned parity observation is selective pass-through of the selected reference's `styles.xml`, not byte-identical package output. The integration test consumes the same committed fixtures and verifies the selected style in Folioforge output.

Runnable matrix cases are `odt-writer-reference-doc-style-a` and `odt-writer-reference-doc-style-b` in `compat/3.14/cases/odt.writer.json`. Run `cargo build --locked --offline -p folio-cli -p xtask`, then `cargo run --locked --offline -p xtask -- compat matrix --shard-index 1826 --shard-count 4004 --pandoc "$PANDOC" --archive "$PANDOC_ARCHIVE" --folioforge target/debug/folioforge`, with `PANDOC` set to the checksum-verified executable and `PANDOC_ARCHIVE` to its verified archive. The matrix records the exact expected whole-package diffs at `/META-INF~1manifest.xml/9/2/0/1` (reference `styles.xml`, Folioforge `manifest.rdf`) rather than claiming a passing package comparison. The base ODT writer case separately retains its known `styles.xml` mismatch.

DOCX and PPTX are not currently registered as output writers, so this slice does not claim oracle coverage for those output formats. `--reference-doc` is diagnosed as unsupported for all outputs other than ODT. `--track-changes` remains unsupported.
