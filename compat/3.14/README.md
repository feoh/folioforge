# Pandoc 3.14 compatibility inventory

This directory records the compatibility baseline for the official Pandoc 3.14 Linux amd64 release. `manifest.json` includes the observed reader/writer inventories, per-format extension defaults, aliases documented by the tagged manual, output shape categories, PDF engine routes, and conversion-option ownership. `raw/` preserves stdout and stderr for the version, format lists, and each distinct `--list-extensions=NAME` query. Unsupported extension queries are retained with their exit status; in this pin `pdf` is an output name but is not recognized by `--list-extensions=pdf`.

The reference archive is **not checked in**. Download it from the official release URL in `manifest.json`, and verify the fixed SHA-256 recorded there. Extract the executable, then run from the repository root:

```sh
cargo run --locked --offline -p folio-pandoc-inventory -- \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz --write

cargo run --locked --offline -p folio-pandoc-inventory -- \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz --check
```

The tool fixes `HOME` and `XDG_DATA_HOME` for every Pandoc subprocess so `pandoc --version` reports a stable user-data path independent of the operator's home directory. `--check` reruns all queries and requires byte-identical recorded stdout/stderr and manifest output. It rejects a changed archive hash/version, changed input/output names, reversed XLSX/PDF direction, duplicate names/owners, count drift, or stale captured results. `--write` is an explicit regeneration and is still bound to the pinned archive checksum and frozen format-name lists; review any manifest diff before accepting it.

The tagged Pandoc 3.14 `MANUAL.txt` remains the source for semantics not inferable from these list commands, including aliases, standalone/package/bundle output behavior, engine routes and option defaults. The manifest names an owner for each adapter and for shared conversion-affecting options; option behavior should be implemented and tested by the indicated registry, reader, writer, resource, template, math, citation or PDF component. See [the differential conformance runner](CONFORMANCE.md) and [its registered cases](conformance-cases.json) for the reference-based test contract.
