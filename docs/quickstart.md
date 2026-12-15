# Quickstart: native Markdown → HTML

Folioforge can read Markdown, serialize the shared document model as Pandoc JSON, and write HTML without invoking Pandoc at runtime. The fixture below includes a Unicode heading, nested list, titled link, inline code containing `<`, and an HTML code block containing literal `<`.

From the repository root:

```sh
cargo build --locked --offline -p folio-cli --bin folioforge
target/debug/folioforge -f markdown -t json crates/folio-cli/tests/fixtures/markdown-html-roundtrip.md -o /tmp/folioforge-document.json
target/debug/folioforge -f json -t html /tmp/folioforge-document.json
target/debug/folioforge -f markdown -t html crates/folio-cli/tests/fixtures/markdown-html-roundtrip.md
```

The first command writes JSON to `/tmp/folioforge-document.json`; it prints no stdout and emits no warnings. The second and third commands produce the same HTML fragment:

```html
<h1 id="café-notes">Café notes</h1><ul><li>outer <ul><li>nested with <a href="https://example.org/map" title="field map">the map</a></li><li>literal code: <code>&lt;tag&gt;</code></li></ul></li><li>finish</li></ul><pre><code>&lt;div&gt;literal &lt; stays code&lt;/div&gt;</code></pre>
```

Both HTML commands emit no warnings. The commands also work with stdin/stdout by replacing the input filename and output path with `-`, for example:

```sh
target/debug/folioforge -f markdown -t json - < crates/folio-cli/tests/fixtures/markdown-html-roundtrip.md \
  | target/debug/folioforge -f json -t html -
```

The CLI writes ordinary output through an artifact sink rather than collecting another full output buffer. File destinations are staged beside the target and renamed into place only after the writer succeeds; a failed conversion leaves the prior destination untouched. If a writer emits named artifacts, the destination is installed as a directory bundle by default, with the main document at `index.<format>` and named files at their validated relative paths. A destination ending in `.zip` (case-insensitive) instead installs the same entries as a ZIP archive. Bundle destinations must not already exist; duplicate paths and unsafe paths are rejected. This archive selection is Folioforge CLI packaging behavior, not a Pandoc compatibility claim. Stdout is streamed directly, so an I/O failure or writer error after writing begins can leave a partial stream that cannot be rolled back. Binary stdout remains rejected when it is a terminal.

`cargo test --workspace` exercises both file and stdin/stdout forms with an empty `HOME` and empty `PATH`, so the integration test cannot fall back to a system Pandoc executable. The pinned Pandoc 3.14 AST oracle is used only by tests. This slice demonstrates one supported route; it is not a claim of broad Markdown or HTML parity.

`--defaults FILE` loads a bounded YAML subset before format resolution. Repeated files merge in order; explicit CLI values override scalar and map entries, while list-valued include options append. Relative templates, data directories, input files, includes, `metadata-files` entries, and resource search paths are resolved against the defaults file's location. Nested defaults are cycle-checked and bounded; malformed files and unsupported keys fail before output is opened. Local `--metadata-file FILE` inputs (repeatable) accept bounded YAML mappings containing strings, numbers, booleans, lists, and nested maps; defaults-file `metadata` entries and `-M` override metadata-file values independent of argument order. YAML scalar strings are parsed with Markdown inline syntax, and newline-containing strings become metadata blocks. Because the YAML value model does not retain scalar style, quoted multiline strings and single-line block scalars may differ from Pandoc; additional YAML-compatible types remain unsupported. This implementation is intentionally a subset: filters, engine options, and other unsupported Pandoc defaults keys are rejected rather than ignored. Defaults and metadata-file behavior are compared with pinned Pandoc 3.14 for the covered cases; untested behavior remains provisional.

For Markdown, CommonMark-family, primary AsciiDoc, RST, and HTML input, tabs are expanded at four-column stops by default. Use `--tab-stop N` to select another positive width, or `--preserve-tabs` to pass tabs through without expansion (the reader may still interpret them as whitespace). Both settings can also be supplied in defaults files as `tab-stop` and `preserve-tabs`; the explicit CLI width overrides the defaults-file width, and preservation takes precedence over width. RST input accepts `--tab-stop N` and `--preserve-tabs` (including in defaults files); preserved tabs inside literal code blocks remain literal, while leading indentation tabs still expand for block parsing. HTML accepts `--preserve-tabs`; `--tab-stop` is accepted but its expansion remains fixed at four columns. Other input formats reject these options rather than silently ignoring them. AsciiDoc and RST files loaded by an include are not preprocessed by the CLI.

`--shift-heading-level-by N` is supported after reading; pinned cases exercise both positive and negative offsets. Built-in syntax-highlighting modes and `--no-highlight` are supported by registered writers with native renderers. `--toc` and `--toc-depth` are accepted for HTML, but standalone HTML's default shell is still a partial Pandoc match; the option ledger records that gap. `--ipynb-output=best|all|none` selects notebook output representations. `best` prefers `text/plain` for JSON and HTML for HTML/Markdown targets; `all` emits supported MIME representations in a deterministic order; `none` retains output containers but removes their contents. Pinned cases cover the HTML-plus-plain MIME bundle for all/none; ordering and selection for other MIME types remain partial. Many other Pandoc conversion flags are deliberately not accepted yet: reference documents, tracked changes, math-rendering modes, section/slide numbering switches, custom highlight definitions, and `--pdf-engine-opt` are explicitly rejected and have named follow-up owners. Metadata files are supported as a bounded YAML subset; see the limitations above. Check `compat/3.14/manifest.json` for the tested scope; a recognized option name in Pandoc does not imply Folioforge support.
