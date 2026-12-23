# Frozen conversion benchmark contract

These workloads compare Folioforge with a pinned Pandoc 3.14. Nothing here is a speed claim: that takes a `final` run, described below.

## Workload set

`manifest.json` freezes eight conversion inputs: Markdown → HTML, HTML → Markdown, DOCX → JSON, and JSON → EPUB at 1 MiB and 10 MiB logical document size. Each synthetic document includes headings, nested lists/quotes, a table, citations/footnotes and repeated references to a deterministic 512×512 PNG. The manifest records actual input size, logical text size, media size, SHA-256, route, and a successful semantic validation. DOCX and JSON physical sizes differ from logical text size and are reported separately.

The tiny-startup measurement runs a fresh `pandoc --version` process. It measures cold process startup with warmed OS file cache after warmups, not a cache-flushed machine boot. PDF/engine workloads are excluded and must be reported separately.

## Regenerate fixtures

The generator requires the official Pandoc 3.14 Linux amd64 archive. It checks the pinned SHA-256 from `compat/3.14/manifest.json` and verifies the executable version. It creates synthetic fixtures locally; the generated 78 MiB directory is ignored rather than checked in. The checked-in manifest freezes all generated input/media hashes. The DOCX ZIP/core timestamps are normalized for stable hashes.

```sh
uv sync --locked
sha256sum /path/to/pandoc-3.14-linux-amd64.tar.gz
mkdir -p /tmp/pandoc-3.14
tar -xzf /path/to/pandoc-3.14-linux-amd64.tar.gz -C /tmp/pandoc-3.14
uv run --locked python bin/benchmark generate \
  --reference /tmp/pandoc-3.14/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

The expected archive hash is `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`. Generated files are semantically checked before their hashes are recorded: writer/reader sentinel checks, table/list/image structure, DOCX media presence, pandoc-types JSON version/blocks, and EPUB ZIP/XHTML/image entries.

## Compare Folioforge with Pandoc

Linux only; needs `python3`, `tar`, `git` and, when the fixtures are not yet generated, `uv`. One command builds the stripped release binary, generates any missing fixtures under `target/benchmarks/generate/` (the checked-in manifest is not rewritten), validates every route and then measures:

```sh
cargo run --locked -p xtask -- benchmark \
  --pandoc /tmp/pandoc-3.14/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

`--smoke` runs only the 1 MiB routes with one sample; with the build and fixtures already present it takes well under two minutes. Other options: `--samples N`, `--warmups N`, `--fixtures DIR`, `--results DIR` (default `target/benchmarks`) and `--folioforge BIN` to measure an existing binary.

**Validation comes first.** Each route's exact timed argv is run once per tool and compared with the conformance runner's rules. A route is `valid`, `invalid` (the outputs differ), `failed` (Folioforge exits with an error, times out or writes nothing) or `not measured` (no reader or writer registered). Only a valid route gets a speed or memory ratio. Invalid, failed and unregistered routes leave the throughput and large-RSS targets unmet; the value over the valid routes is still shown with the missing ids. 

**One deviation from the frozen arguments.** `json-epub` with default options embeds each tool's own stylesheet. Folioforge's differs from Pandoc's by design, so that route can never be valid as written. It is still validated and reported, but the targets count its `+shared-css` row instead, which passes the conformance matrix's stylesheet (`crates/folio-formats/reference/epub.css`) to both tools. The report states this in the row's `deviation`. The inputs, the other six routes and the target values are as frozen.

**Measurement.** Per route and tool: a cold run (binary, input and resource dropped from the page cache; shared libraries stay cached) followed by a repeated run, with tool and route order reversing every other round. The results hold every sample with median, quartiles, range, a 95% order-statistic confidence interval of the median, throughput and `wait4` peak RSS. Linux counts the spawning process in a child's peak RSS, so `rss_floor_bytes` is the smallest peak that can be seen. Startup is `--version`. The manifest has no PDF route, so engine startup is not separated from rendering.

**Final or provisional.** A run is written to `final.json` only if it used at least 10 samples and 2 warmups, built the candidate itself from a clean tree whose HEAD did not move, had a one-minute load of at most 2.0 before and 3.0 after, and no environment variable or outer cargo configuration changed the release build. Otherwise it is written to `provisional.json` with the reasons, and its numbers are not results.

**Targets** (from `docs/design.md`, fixed in the code): geometric mean of repeated-run throughput ratios at least 2x over the eight cases; worst 10 MiB peak-RSS ratio at most 0.60; installed size below the pinned distribution. The distribution is the sum of the regular files in the pinned archive. `manifest.json` records a `distribution_bytes` about three times larger, because the generator counts the `pandoc-lua` and `pandoc-server` links as copies; the comparison does not use it.

## Reference-only baseline

`bin/benchmark run` produced `results/baseline.json`, a Pandoc-only baseline taken before there was a candidate. Use the `xtask` command above for comparisons.
