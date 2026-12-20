# Frozen conversion benchmark contract

These workloads establish a reproducible Pandoc 3.14 reference baseline before optimization. They are not a speed claim and do not imply that Folioforge supports these routes yet.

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

## Run baseline or candidate

```sh
uv run --locked python bin/benchmark run \
  --reference /tmp/pandoc-3.14/pandoc-3.14/bin/pandoc
```

The runner verifies all fixture hashes before measuring, requires at least ten measured samples and one warmup, alternates workload order, isolates `HOME`/`XDG_DATA_HOME`, uses a fixed output path per implementation on the same filesystem, and records command arguments, output sizes, wall/CPU time, per-process peak RSS (`wait4` `ru_maxrss` on Linux), environment/CPU data, reference binary/archive hashes and sizes, and every raw sample. Input, manifest, result, and binary paths are resolved before the runner changes the child process working directory, so relative CLI paths work as written above. `results/baseline.json` records the runner source commit, frozen manifest digest, exact reproduction argv/shell command and working directory. Add `--candidate /path/to/folioforge` only when a release candidate implements every route; implementations are interleaved in alternating order. A missing candidate is represented as `unmeasured` with null speed and RSS ratios, never as zero.

Comparison uses the geometric mean of per-route median throughput ratios (actual input bytes / elapsed time) and the worst candidate/reference peak-RSS ratio among the 10 MiB routes. Acceptance targets from `docs/design.md` are ≥2× throughput and ≤0.60 RSS. Raw samples and spread remain in the artifact; do not report the targets as results. Binary and extracted distribution bytes are recorded separately, so reference data/install overhead is not hidden. Fonts/data, cache, host and CPU affinity belong in the artifact because changes to them invalidate a comparison.
