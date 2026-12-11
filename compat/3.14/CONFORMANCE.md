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

The archive must match `manifest.json`'s Linux amd64 SHA-256 and the executable must report exactly `pandoc 3.14`. An optional `--folioforge /absolute/path/to/folioforge` selects a non-default candidate; otherwise the runner uses `target/debug/folioforge`. The reference process has an isolated temporary `HOME`/`XDG_DATA_HOME`, `C.UTF-8`, UTC and a PATH containing only the reference binary directory; `PANDOC_DATA_DIR` points to an isolated empty directory inside that temporary home, so caller-installed templates/data cannot affect the run; the reference's built-in defaults remain the pinned executable's embedded data. The candidate receives the same locale/timezone and isolated home but an empty PATH, so it cannot find the reference by accident. Inputs run from their fixture directory. No expected files are updated or written by the runner.

`conformance-cases.json` records case IDs, feature IDs, source/document fixture paths, compare kind, expected exit/error/warning behavior, and named normalization exceptions. Writer cases may include `writer_spec` to exercise format-extension overrides while remaining selected by the base writer name, plus `writer_options` for standalone/custom-template and other CLI settings; the same arguments are passed to Pandoc and Folioforge. Cases may also specify `pandoc_data_dirs` as repo-relative directories; the runner resolves them and sets `PANDOC_DATA_DIRS` identically for both processes. `writer NAME` selects JSON→writer probes; use `pair FROM TO` for an end-to-end reader→writer route. Reader-only cases use `writer: "json"`; `matrix` executes each selected case as its declared reader→writer pair. `matrix` intersects cases with the candidate's live `--list-input-formats` and `--list-output-formats`; it does not infer support from the pinned inventory. Empty selection is an error, never a fallback adapter.

Comparison is loss-sensitive: JSON object key order is ignored as JSON semantics, but arrays, table cells, attributes, references and every value are preserved and compared with a JSON-pointer diff. Text output is byte-exact. HTML/XML are parsed into ordered trees and attribute order is sorted. For HTML only, whitespace-only text nodes at the fragment root or directly under known flow containers (`html`, `head`, `body`, `blockquote`, `div`, `section`, lists/items, definition lists, table sections/rows, and `figure`) are ignored to normalize pretty-print layout. ASCII collapsible whitespace in ordinary text nodes is reduced to one space to account for HTML rendering semantics; text inside `pre`, `code`, `textarea`, `script`, and `style` is preserved exactly. ZIP comparison ignores central-directory ordering and archive timestamps/compression fields, but compares every member name and payload (XML payloads structurally, all other bytes exactly), so omitted media is reported. PDF comparison extracts text with `pdftotext -layout`, normalizes whitespace (layout varies by engine), removes isolated trailing page-number footers, and compares document text in page order plus page count, page size, and ordered link URLs from `pdfinfo -url`. It deliberately does not compare PDF bytes or file size. For a PDF case, pass `--pdf-engine /absolute/path/to/engine` and `--pdf-tools-dir /directory/with/pdftotext-and-pdfinfo`. The runner requires those files and records their SHA-256 hashes; the engine and inspection-tool directories are the only additions to the isolated conversion PATH. Engine-dependent failures are not silently treated as passing.

`compat ledger` emits a machine-readable reader/writer/feature/option report to stdout. It includes the candidate binary SHA, checks every pinned format's owner and case references, expands the complete directed format-pair matrix, and links fixture paths and any adjacent fixture README. As this command only inventories evidence, all fixture cases remain `untested`; missing candidate names and explicitly rejected in-scope options are `candidate_gap`, and PDF routes are `conditional_unmeasured` because they need an explicitly selected external engine. The report is deliberately `complete: false` until a reference-driven result ledger proves every in-scope row. CI explicitly accepts only a valid schema-version-1 partial report, requires a nonempty partial reason, and verifies that every evidence row is bound to the candidate binary SHA; the report is uploaded as an artifact rather than treating missing evidence as success. The required constructor case is also a negative control: removing it makes ledger validation fail.

The JSON route includes the complete modeled pandoc-types 1.23.1.2 constructor fixture. Markdown reader cases now cover each registered Markdown profile using an independently authored operations checklist with metadata, nested tables, citations, notes, fenced Divs, raw HTML, embedded media, plus a malformed-YAML recovery case. Their complete AST outputs are recorded under `crates/folio-formats/tests/compat/md/reader/`. Other formats appear in `matrix` only after both a case fixture and live adapter registration exist. Unit tests plant a deleted sentinel, reordered table cells, a wrong output dialect and a missing named media asset; each produces a readable failure, while identical JSON succeeds.
