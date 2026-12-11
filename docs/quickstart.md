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

`cargo test --workspace` exercises both file and stdin/stdout forms with an empty `HOME` and empty `PATH`, so the integration test cannot fall back to a system Pandoc executable. The pinned Pandoc 3.14 AST oracle is used only by tests. This slice demonstrates one supported route; it is not a claim of broad Markdown or HTML parity.

`--defaults FILE` loads a bounded YAML subset before format resolution. Repeated files merge in order; explicit CLI values override scalar and map entries, while list-valued include options append. Relative templates, data directories, input files, includes, and resource search paths are resolved against the defaults file's location and granted as explicit local-resource roots. Nested defaults are cycle-checked and bounded; malformed files and unsupported keys fail before output is opened. This implementation is intentionally a subset: filters, metadata files, engine options, and other unsupported Pandoc defaults keys are rejected rather than ignored. The available system Pandoc is 3.11, so behavior beyond the current tests remains provisional pending comparison with the pinned 3.14 oracle.
