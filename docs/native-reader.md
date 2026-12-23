# Native reader

`native` is registered for input and for a bounded output subset. The writer in `crates/folio-formats/src/native.rs` rejects unverified output shapes explicitly; see `docs/native-writer.md` for its tested coverage and limitations. The reader lives in `crates/folio-formats/src/native/` and does not invoke Pandoc, GHC or any other process. It treats input as data. Nothing is evaluated.

Pandoc 3.14 reads native input with Haskell's derived `Read` instances of the pandoc-types 1.23.1.2 types. Folioforge follows the same steps:

1. **Decoding and normalization.** UTF-8, falling back to Latin-1 for invalid input. A byte-order mark and every carriage return are removed, and tabs are expanded to a tab stop of 4. Pandoc does this to every text input before a reader runs, so it applies inside string literals too: `"a\tb"` written with a literal tab reads as spaces.
2. **Lexing** (`native/haskell.rs`). This covers the parts of GHC's `Text.Read.Lex` that the pandoc-types instances reach:
   - identifiers, punctuation, and symbol runs (`-`, `=`);
   - decimal, `0x`/`0X` and `0o`/`0O` integers, and decimal fractions and exponents;
   - character literals, and string literals with every escape form: `\n`-style, `\\ \" \'`, decimal/`\x`/`\o` code points, `\^A` control escapes, and the `\NUL`…`\DEL` names with `SOH` winning over `SO`;
   - the `\&` empty escape and `\   \` string gaps.

   Whitespace is Haskell's `isSpace`: ASCII whitespace, U+00A0 and category Zs. U+0085 and U+2028 are not whitespace, so both are errors. A surrogate code point such as `\55296` becomes U+FFFD, as `Data.Text.pack` does. Escapes above U+10FFFF are errors.
3. **Untyped parsing.** Tokens become applications, records, lists, tuples and literals. Derived `Read` precedence is followed:
   - an unparenthesized constructor application is allowed only at the top level and directly inside a list, tuple, parentheses or record field;
   - a constructor argument must be atomic, so `Emph Str "x"` is an error;
   - any number of parentheses may wrap a value;
   - a negative number may appear as `-1` or `- 1` anywhere, but not as `-(1)`.

   Open brackets are kept on an explicit stack, not the call stack.
4. **Typed conversion** (`native/reader.rs`). The value is tried as `Pandoc`, then `[Block]`, `Block`, `[Inline]` and `Inline`, in Pandoc's order. Inline results are wrapped in one `Plain` block. Specific rules:
   - Records (`Meta { unMeta = … }`, `Citation { … }`) must list every field, in declaration order.
   - `fromList` keeps the last value for a duplicate key, at every `MetaMap` level.
   - `Text` accepts a string literal or a list of character literals.
   - `Int` literals wrap modulo 2^64, like `fromInteger`.
   - `ColWidth` accepts any number literal and `NaN`, which becomes JSON `null`.
   - `Format`, `RowSpan`, `ColSpan` and `RowHeadColumns` are newtype constructors and must be written out.

   Anything that does not convert is an error.

Errors start with `couldn't read native`, Pandoc's whole message, followed by the line and column of the furthest failure and what was expected there. Pandoc exits 64. Folioforge's CLI exits 64.

## Extensions

`pandoc --list-extensions=native` reports only `east_asian_line_breaks` (default off).

| Extension | Default | Status |
| --- | --- | --- |
| `east_asian_line_breaks` | off | implemented, on/off tested. After reading, Pandoc's `eastAsianLineBreakFilter` runs bottom-up over every inline list, including metadata, captions, notes and citation prefixes and suffixes. It removes a `SoftBreak` when the `stringify`d text on each side ends and begins with a double-width character |

Overrides apply in the order given. Every other extension name is rejected, as Pandoc rejects it (`The extension 'smart' is not supported for native`).

## Evidence

The fixtures, oracle provenance and per-feature results are in `crates/folio-formats/tests/compat/native/reader/README.md`. To run the pinned differential cases:

```sh
cargo run --locked --offline -p xtask -- compat reader native \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo test --locked --offline -p folio-formats --test native_reader
```

During development, about 2,500 other inputs were compared with the pinned Pandoc 3.14 binary, with no remaining differences in exit status or JSON output:

- 156 hand-written edge cases;
- 676 documents: the `-t native` and `-t native -s` renderings of every JSON fixture in the repository, plus the native writer's pinned `.expected` outputs;
- 1,400 randomly truncated and mutated variants of those documents;
- 325 `east_asian_line_breaks` combinations.

That harness is not checked in. The checked-in cases are the regression contract.

## Robustness

- Brackets, parentheses and braces may nest up to twice the conversion context's depth limit (1,024 with the default limit of 512). Deeper input fails with `nesting limit 1024 exceeded` instead of exhausting the stack. Pandoc reads such input, or fails, without a comparable limit. The parser does not recurse. The typed conversion recurses once per model level, and a test checks it stays within a 2 MiB thread stack at the limit in debug builds.
- Truncated input, unterminated literals, wrong arities, unknown constructors and trailing input are all errors and never panics. A test reads every prefix of three fixtures.

## Known limitations

- **Infinite column widths.** `ColWidth 1e400` or `ColWidth Infinity` reads in Pandoc as an infinite `Double`, which Pandoc's JSON writer emits as the string `"+inf"`. The document model's JSON codec cannot represent that, so Folioforge rejects the input with `an infinite column width is not supported`.
- **Decimal floating-point rounding.** `ColWidth` values are parsed with Rust's correctly rounded `f64` parser. The results match Pandoc for every probed literal, but other literals have not been checked exhaustively.
- **Unicode version.** Identifier characters use Rust's Unicode tables. Pandoc's identifiers are always ASCII constructor names, so this only changes which malformed inputs fail at which column.
- **Source positions.** The reader does not yet record `Document.source_spans`.
