# txt2tags reader

`folioforge -f t2t` reads txt2tags markup into the Pandoc-compatible document model, targeting the observed behaviour of Pandoc 3.14's `t2t` reader. It is a native port of the reference grammar in `crates/folio-formats/src/t2t/` (beside the existing `t2t` writer); it never invokes Pandoc.

## Layout

- `t2t/reader.rs` — the `Reader` adapter: UTF-8 decoding, input preparation as done by the reference (BOM and carriage returns removed, tabs kept because a leading tab starts a quote, a final newline ensured and one more newline appended), macro values and the `east_asian_line_breaks` extension. Pandoc 3.14 accepts tab options as no-ops for the pinned fenced-code tab fixture; the CLI passes them without preprocessing.
- `t2t/parser.rs` — the header, block and inline grammar. The reference is a backtracking Parsec parser whose output depends on Parsec's commit rule (an alternative runs only if the previous one failed without consuming input; only `try` rewinds). The port keeps that rule, so recoveries and hard errors match the reference. List items, quotes and the bodies of inline marks are re-parsed from extracted text as the reference does; each such chunk starts at column 1.
- `t2t/uri.rs` — bare URL recognition (the reader's transcription of the txt2tags URL definition) and e-mail addresses, including the `?key=value` query form.
- `t2t/builder.rs` — inline melding identical to pandoc-types' `Inlines` monoid, `Builder.text`, and Pandoc's list compaction rules.

## Header and settings

As in the reference, the three header lines (title; `;`-separated authors; date) and the `%!keyword: value` settings are only read in standalone mode. On the command line that is `-s`/`--standalone`, which Folioforge now passes to the reader as Pandoc does (`readerStandalone`); in the library it is `FormatOptions::standalone`. A blank first line means "no header". Settings become lower-cased `MetaString`s; the first setting of a key wins; `target` selects the format of tagged (`'''`/`''`) content (default `html`). Without `-s`, the header lines are an ordinary paragraph and `%!` lines are comments. A header that ends the input before its date line is an error, as in the reference.

## Macros

| Macro | Folioforge | Reference |
| --- | --- | --- |
| `%%infile` | the input path as given, `-` for stdin | same |
| `%%outfile` | always empty | the `-o` path, empty for stdout |
| `%%date` | today's date (`%F`) in UTC | today's date in the local time zone |
| `%%mtime` | always empty | the input file's modification time (`%T`, UTC) |

Macro names match case-insensitively, but only the lower-case spellings expand; other spellings expand to nothing. An optional `(format)` argument is consumed but not applied, as in the reference. `%%date` and `%%mtime` depend on the clock or file system and are not pinned in conformance cases; a unit test checks the date's shape.

## Extensions

Pandoc 3.14 lists only `east_asian_line_breaks` (off) for `t2t`.

| Extension | Folioforge | Evidence |
| --- | --- | --- |
| `east_asian_line_breaks` | drops soft breaks between two East Asian wide characters | `east-asian.expected.json`, `east-asian-breaks.expected.json` (`tests/t2t_reader.rs`) |

Other extension names are rejected.

## Probes

The pinned differential cases and their expected outcomes are listed in `crates/folio-formats/tests/compat/t2t/reader/README.md`; run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader t2t \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

All seventeen cases match the reference AST exactly (the truncated-header case matches the reference's failure; Folioforge exits 2 rather than 64, like the other readers). During development the port was also compared with the reference on several thousand random token sequences, with and without `-s`, with no differences other than the clock-dependent macros.

## Known limitations

- Input must be UTF-8. Pandoc falls back to Latin-1 (with a warning) at the CLI layer; Folioforge reports an error, like its other readers.
- `%%outfile`, `%%mtime` and the time zone of `%%date` differ from the reference as described above (the reader receives neither the output path nor input-file metadata).
- With `-s -t json`, Folioforge omits the final newline as Pandoc does, but JSON object keys are written in sorted order rather than Pandoc's order; the AST is identical.
- Nesting of re-parsed chunks (list items, quotes, inline marks) is limited to 256 levels to protect the native stack. The reference has no limit.
- The reference re-parses list items and quotes once per line ending as look-ahead, which is exponential in nesting depth; Folioforge memoizes those results (a transparent optimization), so deep lists stay fast where the reference may not finish.
- Haskell's `isAlphaNum` is approximated by Rust's `char::is_alphanumeric`; the two differ for a few Unicode categories (for example some combining marks), which could change URL, e-mail, label and setting-keyword boundaries for such characters.
- Only the probes above are claimed as parity; other constructs follow the ported grammar but are not separately pinned.
