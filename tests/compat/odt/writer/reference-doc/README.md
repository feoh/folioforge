# ODT writer reference-document cases

These two locally authored ODT reference packages pin the reference-style pass-through behavior implemented for ODT. They contain only a stored `mimetype` member followed by a small authored `styles.xml`; no Pandoc distribution data is used. Each case converts the same `source.md` (`Reference text.\n`) with the same selected reference document in Pandoc 3.14 and Folioforge. The output check is whether the custom paragraph style declared by that reference survives into output `styles.xml`.

| Case | Authored reference style | Pandoc 3.14 | Folioforge |
|---|---|---|---|
| `reference-a.odt` | `StandardA` | `StandardA` present; `StandardB` absent | `StandardA` present; `StandardB` absent |
| `reference-b.odt` | `StandardB` | `StandardA` absent; `StandardB` present | `StandardA` absent; `StandardB` present |

Both runs were made with the explicitly selected executable `/home/feoh/.cache/pandoc-3.14-unpacked/pandoc-3.14/bin/pandoc`; its verified executable SHA-256 is `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. The output `styles.xml` SHA-256 values were:

| Case | Pandoc | Folioforge |
|---|---|---|
| `reference-a.odt` | `54d97c821bc55f197d5b1eb0f7e9c3e9024145616218ea6900980fc181ffeccf` | `1961fe9f7289eb9c89780a381c1bf3d45aa18e270ad38702586b36247b465a3c` |
| `reference-b.odt` | `e028a2f9a4c06758e451bf962dfa6b59ff92594e4cbf5cb1c584700927815e06` | `5f9592ba5301ddff25261ea8f3f646685c8bf33c6bba010fe67182c54d1fb3a8` |

The different full-part hashes are expected: the writers emit different generated styles around the selected styles. The pinned parity observation is selective pass-through of the selected reference's `styles.xml`, not byte-identical package output. The integration test creates two contrasting reference archives in a temporary directory and verifies the same distinction at the CLI boundary.

DOCX and PPTX are not currently registered as output writers, so this slice does not claim oracle coverage for those output formats. `--reference-doc` is diagnosed as unsupported for all outputs other than ODT. `--track-changes` remains unsupported.
