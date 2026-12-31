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

**One deviation from the frozen arguments.** For `json-epub` the targets count the `+shared-css` row, which passes the conformance matrix's stylesheet (`crates/folio-formats/reference/epub.css`) to both tools. The report states this in the row's `deviation`. The rule dates from when Folioforge's default stylesheet was its own, so that the row with the frozen arguments could not be valid. Since 2026-12-25 the default is Pandoc's stylesheet; the frozen row is validated and reported too, but the counted row stays the same so that runs can be compared. The inputs, the other six routes and the target values are as frozen.

**Measurement.** Per route and tool: a cold run (binary, input and resource dropped from the page cache; shared libraries stay cached) followed by a repeated run, with tool and route order reversing every other round. The results hold every sample with median, quartiles, range, a 95% order-statistic confidence interval of the median, throughput and `wait4` peak RSS. Linux counts the spawning process in a child's peak RSS, so `rss_floor_bytes` is the smallest peak that can be seen. Startup is `--version`. The manifest has no PDF route, so engine startup is not separated from rendering.

**Final or provisional.** A run is written to `final.json` only if it used at least 10 samples and 2 warmups, built the candidate itself from a clean tree whose HEAD did not move, had a one-minute load of at most 2.0 before and 3.0 after, and no environment variable or outer cargo configuration changed the release build. Otherwise it is written to `provisional.json` with the reasons, and its numbers are not results.

**Targets** (from `docs/design.md`, fixed in the code): geometric mean of repeated-run throughput ratios at least 2x over the eight cases; worst 10 MiB peak-RSS ratio at most 0.60; installed size below the pinned distribution. The distribution is the sum of the regular files in the pinned archive. `manifest.json` records a `distribution_bytes` about three times larger, because the generator counts the `pandoc-lua` and `pandoc-server` links as copies; the comparison does not use it.

## Published results

[`results/42c5f5f2-final.json`](results/42c5f5f2-final.json) is a `final` run of commit `42c5f5f27c1e17203d6ba8c3ac8ddeb2d9eba320` on 2026-12-30, kept as the harness wrote it: every raw sample, the host, the build settings, the artifact SHA-256 digests and the reproduction command (with that machine's paths; use the command above). The host was an Intel i9-14900K (32 logical CPUs, `powersave` governor) with 60 GiB of memory, running CachyOS with Linux 7.4.0 and Rust 1.100.1, at a one-minute load of 1.34 before and 1.04 after. Outputs were written to btrfs. Medians of ten repeated runs, Pandoc / Folioforge:

| route | status | counted by the targets | time, ms | peak RSS, MiB | speedup | RSS ratio |
| --- | --- | --- | --- | --- | --- | --- |
| markdown-html-1mib | valid | yes | 460 / 63 | 192 / 60 | 7.31 | 0.31 |
| html-markdown-1mib | valid | yes | 803 / 75 | 533 / 116 | 10.70 | 0.22 |
| docx-json-1mib | valid | yes | 382 / 48 | 201 / 55 | 7.96 | 0.27 |
| json-epub-1mib | valid | no | 710 / 93 | 249 / 74 | 7.63 | 0.30 |
| markdown-html-10mib | valid | yes | 4,250 / 544 | 958 / 497 | 7.82 | 0.52 |
| html-markdown-10mib | valid | yes | 7,744 / 705 | 4,480 / 1,053 | 10.99 | 0.23 |
| docx-json-10mib | valid | yes | 3,345 / 426 | 879 / 438 | 7.84 | 0.50 |
| json-epub-10mib | valid | no | 6,994 / 841 | 1,905 / 624 | 8.32 | 0.33 |
| json-epub-1mib+shared-css | valid | yes | 730 / 94 | 249 / 74 | 7.73 | 0.30 |
| json-epub-10mib+shared-css | valid | yes | 6,840 / 851 | 1,904 / 624 | 8.04 | 0.33 |

All three targets passed on this run: a geometric mean speedup of 8.45 (at least 2), a worst 10 MiB peak-RSS ratio of 0.52 (at most 0.60), and an installed size of 24.8 MB against 169.9 MB.

The `deviation` text in this report still says that the default stylesheets differ by design. That was out of date: the rows with the frozen arguments are valid.

An earlier `final` run, of commit `d00fe3cd` on 2026-12-23, is in [`results/d00fe3cd-final.json`](results/d00fe3cd-final.json): a speedup of 9.45, an RSS ratio of 0.52 and 20.8 MB. It wrote to a tmpfs, so the two runs do not show by themselves whether Folioforge became slower.

## Profile

The four 10 MiB routes were profiled at `1d15875d` with about 50 stack samples each (gdb, release build with debug information), then the two hotspots with a simple fix were changed. CPU time is the median of 16 alternating runs on the same host; the output stayed byte-identical.

| route | where the time went | change | CPU time, ms |
| --- | --- | --- | --- |
| docx-json | a third of the samples merged neighbouring text that was already merged | skip it for the first piece of a run | 444 to 402 |
| html-markdown | looking up the `smart` extension by name for every word | look it up once | 599 to 577 |
| markdown-html | spread over inline parsing | none | 430 to 431 |
| json-epub | spread over JSON decoding and chapter writing | none | 729 to 724 |

The results of `42c5f5f2` above include these two changes; those of `d00fe3cd` do not.

## CI

The `Benchmarks` job in [`ci.yml`](../.github/workflows/ci.yml) builds the stripped release binary, generates the fixtures with Ubuntu's Python (their hashes depend on the zlib that compresses them), and runs the frozen manifest against the checksum-pinned Pandoc. It runs on the release line, by hand (`gh workflow run ci.yml --ref BRANCH`) and for pull requests that touch `benchmarks/`, `bin/benchmark` or the benchmark harness. It **fails** when a counted route is not `valid`, when any route fails to convert, or on a harness error. It does **not** fail on the speed, memory or size targets: shared runners are too noisy for that, so a missed target is only a warning. The `benchmark-report` artifact holds the JSON report with its raw samples and the printed summary. The job takes about 35 minutes. Its numbers come from a shared runner and are not results, whether the harness calls the run `final` or `provisional`.

## Reference-only baseline

`bin/benchmark run` produced `results/baseline.json`, a Pandoc-only baseline taken before there was a candidate. Use the `xtask` command above for comparisons.
