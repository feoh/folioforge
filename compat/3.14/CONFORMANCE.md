# Differential conformance runner

## Finding and finishing work

```sh
cargo run -q --locked --offline -p xtask -- next              # open gaps per task
cargo run -q --locked --offline -p xtask -- next --task SLUG  # one gap: reproduction and check
cargo run -q --locked --offline -p xtask -- variants CASE                        # does a fix hold for similar documents?
cargo run -q --locked --offline -p xtask -- sweep --check --writers A,B          # did a change break something?
cargo run -q --locked --offline -p xtask -- sweep --writers A,B --report R.json  # differences no case holds
cargo run -q --locked --offline -p xtask -- sweep --pin R.json                   # make them cases
cargo run -q --locked --offline -p xtask -- gate              # format, lint and tests before a merge
```

`next` builds the CLI, runs the cases with `known_gap`, removes the field from those that match and
prints the first of the others. When a task has none left, it runs the matrix once per build and case
set (reports are kept in `target/xtask`) and prints what else the ledger holds. `gate` runs the same
matrix and fails if any case does. `--skip GAP` moves on to another. `--pandoc` and
`--archive` default to the cached pinned copies under `~/.cache` in every `compat` command, and
their SHA-256 is always checked.

A difference that is not fixed yet is a case with `"known_gap": "why"`. It does not fail the runner,
but the ledger counts it as `candidate_gap` until it is fixed. A case that starts to match fails
with a request to remove the field, so a closed gap cannot stay on the list. A text that starts with
`deliberate: ` says why the difference is to stay; `next` does not offer it. A failure of Pandoc
itself is never a known gap.

`next` knows only recorded gaps. `sweep` looks for others: it compares both programs on every
document fixture and every writer, and on the input of every reader case. It shrinks each differing
document to the nodes that show the difference and groups equal shapes. Without filters it takes
about half an hour; one writer takes a few minutes. `--standalone` adds that option. `--pin` writes one case per
shape to `cases/`, most frequent first, with its input in `crates/folio-formats/tests/compat/sweep`.
Formats that share an adapter get one case, for the main name. Sweep a task's formats before closing it.

Two documents of one shape can differ for two reasons. A document that no case names, and that only the
shape of another case holds, is therefore counted apart (`held only by the shape of another case`) and
listed as `SHAPE ONLY` with that case. Compare its whole output with the cause the case records, not
only the first line. If the cause explains all of it, enter the document in `sweep-same-cause.json`
under its writer, with the ids of the cases that explain it; the case of the shape is not always the
right one. If not, fix the rest or pin a small case for it. The sweep refuses an entry whose case is
gone or has no `known_gap`, and one whose document matches now.

`sweep --check` is the quick form for a change: it does not shrink, compares with
`sweep-baseline.json`, which lists the documents that already differed, and fails if a document that
matched before differs now. `sweep --update-baseline` also removes from that file what matches now;
run it when a branch is merged, not on the branch.

Both `sweep --check` and `variants` print `TEXT LOST` with the words of the document that Pandoc writes
and Folioforge does not. `variants` fails on a loss that the change caused. `variants` passes the
`writer_options` of the case to both programs and prints them after `OPTIONS`. `sweep --check` lists every
loss, old ones too, without failing: fix those before differences in layout.

What a sweep does not count as a gap:

- shapes in `sweep-deliberate.json`, each with its reason;
- highlighted code that matches with `--syntax-highlighting=none`, because token boundaries are the
  highlighter's own choice;
- documents with an infinite column width, which JSON writes as null. Pandoc reads null as NaN and
  hangs or fails in many writers; Folioforge refuses such a document with exit status 64;
- conversions on which Pandoc gives no answer within 10 seconds.

The pinned text of a new case says only how many fixtures differ. Replace it with the cause once you
know it. A shrunk document can show another difference than its fixture did, so when you fix a case,
sweep that writer again.

## Running a route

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

Pandoc's reference document and EPUB stylesheet may not be shipped, so for the Office formats and the EPUB formats both tools get the same Folioforge-authored file (`shared_style` in the report). Only those rows apply a named exception, for values generated per run: `docx-core-created-modified-timestamps` and `epub-generated-identity`. No row has an expected-difference list. A difference gives the pair status `diff` but does **not** fail the command: the matrix is a partial report, and most pairs differ today. The command fails when a hand-written case breaks, or when pinned Pandoc cannot answer (it times out, for example). A pair where both programs exit with the same error is `observed_both_failed`, never `match`. PDF pairs stay `conditional_unavailable` until an engine and inspection tools are selected.

`compat matrix` and `xtask gate` fail on a failed case, on a pair without an adapter or a fixture, and on any difference of a reader fixture except four on record: the fixtures of `json`, `latex`, `native` and `xml` hold raw TeX, which Folioforge refuses to hand to a PDF engine.

Every converter and comparison process is killed after 120 seconds. Fixtures reference only local media, so no network is needed. Fixture pairs run on `--jobs N` threads (default: up to four). To list the differences for some formats only:

```sh
target/debug/xtask compat matrix --readers rst,org --writers rst,org --either \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

`--readers` and `--writers` together select the pairs on both lists; with `--either`, a pair on one list is enough. Each difference is printed as one `DIFF reader→writer: detail` line, and a filtered run also prints a `MISSING_ADAPTER` line for each pair Folioforge does not register.


### Extension sweeps

`cases/extensions.reader.json` and `extensions.writer.json` hold `extension_sweep` rows instead of single cases. A row names its formats and passage files; the runner expands it into two cases for every extension `manifest.json` lists for each format, one with the bare name (the default) and one with the extension flipped (the override), with IDs `ext-{reader|writer}-FORMAT-EXTENSION-{default|override}`. Each case is compared live with the reference. Default cases are `invocation_only`. On the declared route, each override also runs Pandoc with the default spec on the same named input in the same working directory. If the normalized oracle outputs differ and Folioforge matches both, the report records `effect_verified`. If the oracle outputs are indistinguishable on this input it records `no_effect_observed`, which is smoke coverage, not proof the extension has no effect. Both labels count as a match in the ledger, because many extensions change nothing in some formats. The ledger counts these labels under `results.extension_evidence_counts`. A unit test fails if a listed extension lacks either case. See `crates/folio-formats/tests/compat/extensions/README.md`. Cases of a `reader`, `writer` or `matrix` run use the same `--jobs` threads as matrix fixtures (`reader` and `writer` use the default).

`compare_as` values `zip-default-look` and `xml-default-look` are for the one case per Office format that runs without a shared reference document. They leave out the parts and elements that hold the look (`tools/xtask/src/default_look.rs` lists them), compare all other members, content and relationships exactly, and fail if Pandoc defines a style name that Folioforge does not.

The archive must match `manifest.json`'s Linux amd64 SHA-256 and the executable must report exactly `pandoc 3.14`. An optional `--folioforge /absolute/path/to/folioforge` selects a non-default candidate; otherwise the runner uses `target/debug/folioforge`. The reference process has an isolated temporary `HOME`/`XDG_DATA_HOME`, `C.UTF-8`, UTC and a PATH containing only the reference binary directory; `PANDOC_DATA_DIR` points to an isolated empty directory inside that temporary home, so caller-installed templates/data cannot affect the run; the reference's built-in defaults remain the pinned executable's embedded data. The candidate receives the same locale/timezone and isolated home but an empty PATH, so it cannot find the reference by accident. Inputs run from their fixture directory. No expected files are updated or written by the runner.

Cases live in `cases/`, one JSON array per format and direction: `cases/<format>.reader.json` holds the cases whose reader is that format (reader-only and pair cases), and `cases/<format>.writer.json` holds its JSON→writer cases. A new adapter adds its own file, so parallel branches do not edit a shared list; the runner reads every file in the directory in name order and rejects a case id that appears twice. `conformance-cases.json` keeps the reference digests and the normalization notes. Each case records its ID, feature IDs, source/document fixture paths, compare kind, expected exit/error/warning behavior, and named normalization exceptions. An empty `expected_warnings` list checks no warning text; `expect_empty_stderr: true` asserts actual silence. `expected_output_contains` pins stdout substrings on the declared route. Writer cases may include `writer_spec` to exercise format-extension overrides, plus `writer_options` for standalone/custom-template and other CLI settings; the same arguments are passed to Pandoc and Folioforge. A bare writer or pair selector includes its overrides; a signed selector matches the effective writer spec exactly. Cases may also specify `pandoc_data_dirs` as repo-relative directories; the runner resolves them and sets `PANDOC_DATA_DIRS` identically for both processes. `writer NAME` selects JSON→writer probes; use `pair FROM TO` for an end-to-end reader→writer route. A reader or writer given as `NAME+ext` or `NAME-ext` belongs to `NAME`: `reader rst` also runs the `rst+ascii_identifiers` cases, and `matrix` matches cases to the live registry by format name. Reader-only cases use `writer: "json"`; `matrix` executes each selected case as its declared reader→writer pair. `matrix` intersects cases with the candidate's live `--list-input-formats` and `--list-output-formats`; it does not infer support from the pinned inventory. Empty selection is an error, never a fallback adapter.

Comparison is loss-sensitive: JSON object key order is ignored as JSON semantics, but arrays, table cells, attributes, references and every value are preserved and compared with a JSON-pointer diff. Text output is byte-exact. HTML/XML are parsed into ordered trees and attribute order is sorted. For HTML only, whitespace-only text nodes at the fragment root or directly under known flow containers (`html`, `head`, `body`, `blockquote`, `div`, `section`, lists/items, definition lists, table sections/rows, and `figure`) are ignored to normalize pretty-print layout. ASCII collapsible whitespace in ordinary text nodes is reduced to one space to account for HTML rendering semantics; text inside `pre`, `code`, `textarea`, `script`, and `style` is preserved exactly. ZIP comparison ignores central-directory ordering and archive timestamps/compression fields, but compares every member name and payload (XML payloads structurally, all other bytes exactly), so omitted media is reported. PDF comparison extracts text with `pdftotext -layout`, normalizes whitespace (layout varies by engine), removes isolated trailing page-number footers, and compares document text in page order plus page count, page size, and ordered link URLs from `pdfinfo -url`. It deliberately does not compare PDF bytes or file size. For a PDF case, pass `--pdf-engine /absolute/path/to/engine` and `--pdf-tools-dir /directory/with/pdftotext-and-pdfinfo`. The runner requires those files and records their SHA-256 hashes; the engine and inspection-tool directories are the only additions to the isolated conversion PATH. Engine-dependent failures are not silently treated as passing. The `pdf-raster` comparison additionally requires `pdfimages` in that directory and compares the ordered, nonempty list of raster draws (page, type, and pixel dimensions), including repeated images. It ignores PDF object numbers and encodings.

`compat ledger` emits a machine-readable reader/writer/feature/option report to stdout and the outstanding rows per owning task to stderr. It includes the candidate binary SHA, checks every pinned format's owner and case references, expands the complete directed format-pair matrix, and links fixture paths and any adjacent fixture README. It runs no conversions itself; it needs results from `--results PATH`, which can be repeated and takes a report file or a directory of `*.json` reports:

```sh
mkdir -p results
cargo run --locked --offline -p xtask -- compat matrix \
  --pandoc PANDOC --archive TAR --report results/matrix.json
cargo run --locked --offline -p xtask -- compat reader rst \
  --pandoc PANDOC --archive TAR --report results/reader-rst.json
cargo run --locked --offline -p xtask -- compat ledger \
  --pandoc PANDOC --archive TAR --results results > parity-report.json
```

`--report` works for `reader`, `writer`, `pair` and `matrix`. Those commands run every selected case, write the report, and then fail if any case did. The ledger uses a report only if its Folioforge and Pandoc binary SHA-256 both equal the ledger run's. Any other report, including one without a SHA (older shards and the aggregated `matrix-report` output), is rejected, named with its reason on stderr and counted under `results.rejected`. If none is left, the ledger stops with an error. Rerun the reports after editing a case or fixture: the SHA check covers the binaries, not the inputs.

### Ledger statuses

| Status | Meaning |
| --- | --- |
| `matched` | Every case behind the row matched the reference. |
| `reference_loss` | As `matched`, and at least one case proves that Pandoc loses the same content (see below). |
| `inapplicable` | Not a conversion feature. |
| `candidate_gap` | A case differs, a name is not registered, or the manifest declares the option unsupported or partial. |
| `observed_lossy` | The outputs match on a fixture that probes a loss; the case does not say which text Pandoc drops. |
| `observed_empty` | Both programs produced empty output for every fixture, as Pandoc does for a bibliography without references. |
| `observed_both_failed` | Both programs exited with the same failure on a crossed fixture, so no output was compared. A route is `matched` all the same if a passing case pins that failure (the same input without options, its exit status and its message in `expected_errors`) and another passing case of the route compared an output. |
| `conditional_unmeasured` | The row needs an engine that no accepted result used. |
| `untested` | At least one case has no accepted result, or no case or fixture covers the row. |

The first three, `observed_lossy` and `observed_empty` count as complete: the output is what Pandoc writes. Each row has one owning task. JSON is the neutral side of a route, so `json`→X belongs to X; between two other formats the writer owns the route. A difference outranks everything else, and one untested case keeps a direction, feature, option or route from being `matched`. Rows carry `status_detail`, and `cause` where many rows share one difference:

- A case whose `candidate_exit` differs from `expected_exit` still passes the runner, but the ledger records it as `candidate_gap`, including the deliberately refused extensions.
- A result counts only on the route its case declares. `compat reader json` also runs JSON-to-writer cases with bare JSON output; the ledger ignores those projections, including writer cases with a signed `json` spec.
- A crossed matrix fixture sets its route's status alongside any registered cases. It sets a direction's status only when the other side is JSON, because otherwise it cannot show which side differs.
- An option is `matched` only when its cases pass, each of its flags is used by some case, and the manifest declares no remaining limitation. The `+EXTENSION/-EXTENSION` row uses the sweep instead of flag coverage: a passing override without `effect_verified` does not establish behavioral parity. Those smoke results still count as actual route comparisons.

A loss becomes `reference_loss` only when its case pins `reference_loss_text`: plain ASCII words that are in the source fixture and that Pandoc drops. On every run, the runner checks that each text is in the source and absent from the pinned reference's output, and fails the case otherwise. Punctuation is not allowed because it may only have been escaped, and ZIP and PDF cases cannot use the field because their bytes are compressed. A feature ID with the word `loss` or `lossy` between its hyphens says that its fixture probes a loss; the name, like a report's `observed_lossy` status, is not evidence.

The report is `complete: false` until every in-scope row is complete. CI feeds a matrix run from the same job into the ledger, requires every case to have a result, and checks that no passing row hides a case that did not pass. The required constructor case is also a negative control: removing it makes ledger validation fail.

The JSON route includes the complete modeled pandoc-types 1.23.1.2 constructor fixture. Markdown reader cases now cover each registered Markdown profile using an independently authored operations checklist with metadata, nested tables, citations, notes, fenced Divs, raw HTML, embedded media, plus a malformed-YAML recovery case. Their complete AST outputs are recorded under `crates/folio-formats/tests/compat/md/reader/`. A format pair runs in `matrix` once both adapters are registered. Unit tests plant a deleted sentinel, reordered table cells, a wrong output dialect and a missing named media asset; each produces a readable failure, while identical JSON succeeds.
