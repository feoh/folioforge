# Differential conformance runner

The `xtask` command is test infrastructure. It may launch the checksum-verified Pandoc reference; Folioforge conversion itself never invokes Pandoc, a shell, engines, or a network service.

Build both executables and run a registered route from the repository root:

```sh
cargo build --locked --offline -p folio-cli -p xtask
cargo run --locked --offline -p xtask -- compat reader json \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat writer json \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat pair json json \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat matrix \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat ledger \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz \
  > parity-report.json
```

The `Partial compatibility matrix` CI workflow runs four deterministic matrix shards and uploads their partial results. To combine local shard reports into the complete 4,004-pair inventory and a human-readable table, use `cargo run --locked --offline -p xtask -- compat matrix-report --reports-dir DIR --report compat/report.json --markdown compat/report.md`. Pair rows distinguish matches, observed empty/lossy fixtures (with case IDs and reasons), missing adapters, missing fixtures, unavailable conditional engines, diffs and shards that did not report. The final status remains `partial` while any pair is not a verified match. The report also groups differing pairs by reader, by writer and by likely shared cause; causes are inferred and labelled so.

### Per-reader matrix fixtures

`matrix-fixtures.json` names one representative input for each reader, kept in `tests/compat/matrix/`. `compat matrix` crosses it with every registered writer, using only `--from` and `--to`, and compares exit status first and then output. Hand-written cases for the same pair still run. Report rows from these fixtures carry `source: "matrix_fixture"`, both exit codes and the SHA-256 of both outputs; package rows also list `differing_members`.

These rows apply no normalization exception and have no expected-difference list, so a timestamp or UUID that Pandoc generates per run shows up as a difference. A difference gives the pair status `diff` but does **not** fail the command: the matrix is a partial report, and most pairs differ today. The command fails when a hand-written case breaks, or when pinned Pandoc cannot answer (it times out, for example). A pair where both programs exit with the same error is `observed_both_failed`, never `match`. PDF pairs stay `conditional_unavailable` until an engine and inspection tools are selected.

Every converter and comparison process is killed after 120 seconds. Fixtures reference only local media, so no network is needed. Fixture pairs run on `--jobs N` threads (default: up to four). To list the differences for some formats only:

```sh
target/debug/xtask compat matrix --readers rst,org --writers rst,org --either \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

`--readers` and `--writers` together select the pairs on both lists; with `--either`, a pair on one list is enough. Each difference is printed as one `DIFF reader→writer: detail` line, and a filtered run also prints a `MISSING_ADAPTER` line for each pair Folioforge does not register.


The archive must match `manifest.json`'s Linux amd64 SHA-256 and the executable must report exactly `pandoc 3.14`. An optional `--folioforge /absolute/path/to/folioforge` selects a non-default candidate; otherwise the runner uses `target/debug/folioforge`. The reference process has an isolated temporary `HOME`/`XDG_DATA_HOME`, `C.UTF-8`, UTC and a PATH containing only the reference binary directory; `PANDOC_DATA_DIR` points to an isolated empty directory inside that temporary home, so caller-installed templates/data cannot affect the run; the reference's built-in defaults remain the pinned executable's embedded data. The candidate receives the same locale/timezone and isolated home but an empty PATH, so it cannot find the reference by accident. Inputs run from their fixture directory. No expected files are updated or written by the runner.

Cases live in `cases/`, one JSON array per format and direction: `cases/<format>.reader.json` holds the cases whose reader is that format (reader-only and pair cases), and `cases/<format>.writer.json` holds its JSON→writer cases. A new adapter adds its own file, so parallel branches do not edit a shared list; the runner reads every file in the directory in name order and rejects a case id that appears twice. `conformance-cases.json` keeps the reference digests and the normalization notes. Each case records its ID, feature IDs, source/document fixture paths, compare kind, expected exit/error/warning behavior, and named normalization exceptions. Writer cases may include `writer_spec` to exercise format-extension overrides while remaining selected by the base writer name, plus `writer_options` for standalone/custom-template and other CLI settings; the same arguments are passed to Pandoc and Folioforge. Cases may also specify `pandoc_data_dirs` as repo-relative directories; the runner resolves them and sets `PANDOC_DATA_DIRS` identically for both processes. `writer NAME` selects JSON→writer probes; use `pair FROM TO` for an end-to-end reader→writer route. A reader or writer given as `NAME+ext` or `NAME-ext` belongs to `NAME`: `reader rst` also runs the `rst+ascii_identifiers` cases, and `matrix` matches cases to the live registry by format name. Reader-only cases use `writer: "json"`; `matrix` executes each selected case as its declared reader→writer pair. `matrix` intersects cases with the candidate's live `--list-input-formats` and `--list-output-formats`; it does not infer support from the pinned inventory. Empty selection is an error, never a fallback adapter.

Comparison is loss-sensitive: JSON object key order is ignored as JSON semantics, but arrays, table cells, attributes, references and every value are preserved and compared with a JSON-pointer diff. Text output is byte-exact. HTML/XML are parsed into ordered trees and attribute order is sorted. For HTML only, whitespace-only text nodes at the fragment root or directly under known flow containers (`html`, `head`, `body`, `blockquote`, `div`, `section`, lists/items, definition lists, table sections/rows, and `figure`) are ignored to normalize pretty-print layout. ASCII collapsible whitespace in ordinary text nodes is reduced to one space to account for HTML rendering semantics; text inside `pre`, `code`, `textarea`, `script`, and `style` is preserved exactly. ZIP comparison ignores central-directory ordering and archive timestamps/compression fields, but compares every member name and payload (XML payloads structurally, all other bytes exactly), so omitted media is reported. PDF comparison extracts text with `pdftotext -layout`, normalizes whitespace (layout varies by engine), removes isolated trailing page-number footers, and compares document text in page order plus page count, page size, and ordered link URLs from `pdfinfo -url`. It deliberately does not compare PDF bytes or file size. For a PDF case, pass `--pdf-engine /absolute/path/to/engine` and `--pdf-tools-dir /directory/with/pdftotext-and-pdfinfo`. The runner requires those files and records their SHA-256 hashes; the engine and inspection-tool directories are the only additions to the isolated conversion PATH. Engine-dependent failures are not silently treated as passing.

`compat ledger` emits a machine-readable reader/writer/feature/option report to stdout. It includes the candidate binary SHA, checks every pinned format's owner and case references, expands the complete directed format-pair matrix, and links fixture paths and any adjacent fixture README. As this command only inventories evidence, all fixture cases remain `untested`; missing candidate names and explicitly rejected in-scope options are `candidate_gap`, and PDF routes are `conditional_unmeasured` because they need an explicitly selected external engine. The report is deliberately `complete: false` until a reference-driven result ledger proves every in-scope row. CI explicitly accepts only a valid schema-version-1 partial report, requires a nonempty partial reason, and verifies that every evidence row is bound to the candidate binary SHA; the report is uploaded as an artifact rather than treating missing evidence as success. The required constructor case is also a negative control: removing it makes ledger validation fail.

The JSON route includes the complete modeled pandoc-types 1.23.1.2 constructor fixture. Markdown reader cases now cover each registered Markdown profile using an independently authored operations checklist with metadata, nested tables, citations, notes, fenced Divs, raw HTML, embedded media, plus a malformed-YAML recovery case. Their complete AST outputs are recorded under `crates/folio-formats/tests/compat/md/reader/`. A format pair runs in `matrix` once both adapters are registered. Unit tests plant a deleted sentinel, reordered table cells, a wrong output dialect and a missing named media asset; each produces a readable failure, while identical JSON succeeds.
