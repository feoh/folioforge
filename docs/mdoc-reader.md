# mdoc reader

`folioforge -f mdoc` reads BSD mdoc manual pages into the Pandoc-compatible document model. It targets the observed behaviour of Pandoc 3.14's `mdoc` reader. The code is a native implementation in `crates/folio-formats/src/mdoc/` and never invokes Pandoc. It handles mdoc's semantic macros itself and shares no code with the `man` macro handling.

## Layout

- `mdoc/mod.rs` is the `Reader` adapter. It handles UTF-8 decoding, prepares input the way the reference CLI does (BOM and carriage returns removed, tabs expanded at a configurable width with a four-column default or preserved literally), bounds source and normalized input to 32 MiB, and handles extensions.
- `mdoc/lex.rs` splits the source into text, blank and control lines. It splits control-line arguments on unescaped blanks, honouring `"..."` quoting, and strips `\"` comments. A single-character argument is a delimiter: `(` and `[` open, `. , : ; ) ] ? !` close, and `|` is a middle delimiter. An argument naming a callable macro is a macro call. Quoting does not change either rule, but `\&` does.
- `mdoc/escape.rs` handles roff escapes: glyph names (`\(em`, `\[u00E9]`, ...), `\e`, `\-`, the space escapes, and the font, size, motion and string escapes that the reference drops. Unknown glyphs become U+FFFD, as in the reference.
- `mdoc/macros.rs` parses the inline macros on one control line, using the spacing rules described below.
- `mdoc/blocks.rs` builds blocks: the `Dd`/`Dt`/`Os` prologue, `Sh`/`Ss`, paragraphs, NAME and SYNOPSIS conventions, `Bl` lists and `-column` tables, `Bd`/`Dl`/`D1` displays, `Fo`/`Fc`, `Rs`/`Re`, `Ex`/`Rv`/`Lb`, `Bf`/`Ef` and `Sm`.
- `mdoc/markers.rs` pairs the halves of multi-line enclosures (`Do`/`Dc`, `So`/`Sc`, `Bf`/`Ef`) after parsing.
- `mdoc/inlines.rs` melds inline sequences the same way as the pandoc-types `Inlines` monoid.

## Mapping

| mdoc | Document model |
| --- | --- |
| `Dd`, `Dt TITLE SECTION [ARCH]`, `Os` at the start | `date`, `title`, `section`, `architecture` metadata (`MetaInlines`). Without a leading `Dd` they are ignored. A `Dd` that is not followed by `Dt` and an argument-less `Os` is an error |
| `Sh`, `Ss` | `Header` 1/2 with an empty `Attr` |
| NAME: `Nm` lines and `Nd` | One `Para`: unclassed `Code` names, each followed by its delimiter `Str`, then ` — ` and the description |
| SYNOPSIS: `Nm`, `In`, `Fd`, `Vt`, `Ft` + `Fn`/`Fo` | `LineBlock`s. Each `Nm` starts a line, `In`/`Fd`/`Vt` lines group, and an `Ft` line and the function after it form one block, with `;` after the function |
| `Fl`, `Ar`/`Fa`/`Ft`/`Va`/`Vt`, `Cm`/`Dv`/`Er`/`Ev`/`Ic`/`Li`/`Cd`/`Nm`/`In`/`Fd`/`Fn`/`Ql` | `Code`. `Fl` adds a `-` prefix. The class is `variable` for `Ar`, `Fa`, `Ft`, `Va` and `Vt`, and the macro name otherwise |
| `Em`, `Sy` | `Emph`, `Strong` |
| `Ad`, `An`, `Ms`, `Pa`, `Sx`, `Xr` | `Span` with the macro name as its class. `Xr` renders `name(section)` |
| `Lk`, `Mt` | `Link` (`Mt` adds `mailto:`) |
| `Dq`/`Do`, `Sq`/`So` | `Quoted` |
| `Op`/`Oo`, `Aq`/`Ao`, `Bq`/`Bo`, `Brq`/`Bro`, `Pq`/`Po`, `Qq`/`Qo`, `Eo`/`Ec` | Bracket characters as `Str` |
| `Bl -tag`/`-diag`/`-hang`/`-ohang`/`-inset`, `-bullet`/`-dash`/`-hyphen`/`-item`, `-enum`, `-column` | `DefinitionList`, `BulletList`, `OrderedList (1, DefaultStyle, DefaultDelim)`, `Table` |
| `Bd -literal`, `-unfilled`, `-filled`/`-ragged`/`-centered`; `Dl`; `D1` | `CodeBlock`, `LineBlock`, `Div ("", ["display"], [])`; `CodeBlock`; `Div` with `Plain`. Literal-display tabs honor `tab_stop` (default 4) and `preserve_tabs` |
| `Bf Em`/`Sy`/`Li` ... `Ef` | `Emph`, `Strong`, unclassed `Code` |
| `Ex -std`, `Rv -std`, `St`, `Lb`, `At`, `Bx`, `Ox`, ... | The reference's fixed English text |
| `Rs` ... `Re` | One comma-separated sentence in the fixed field order `%A %T %B %I %J %R %N %V %U %P %Q %C %D %O`, with repeated fields in reverse source order. In SEE ALSO it is a `Para` of its own |
| Unknown macros and roff requests | They end the paragraph and produce nothing. `Bk`, `Ek`, `.` and comments are transparent |

Text and control lines are joined with `Space`, never `SoftBreak`. Opening delimiters attach to what follows them, and closing delimiters attach to what precedes them. `|` has a space on each side. Semantic macros re-apply to the words after a delimiter. Enclosures and headings keep their leading opening delimiters and their trailing closing delimiters outside. Inside an enclosure or heading, an opening delimiter attaches only to words that are closed again. `Ns`, `Pf` and `Ap` at the end of a line glue that line to the next macro line, but not to a following text line.

## Extensions

Pandoc 3.14 lists only `east_asian_line_breaks` (off) for `mdoc`. Folioforge accepts it on and off, and it has no observable effect because the reader emits no soft breaks. Both settings are pinned by the cases `mdoc-reader-east-asian-line-breaks-on` and `mdoc-reader-east-asian-line-breaks-off`, and by `tests/mdoc_reader.rs`. Any other extension is rejected.

## Probes

The pinned differential cases and their expected outcomes are listed in `crates/folio-formats/tests/compat/mdoc/reader/README.md`. Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader mdoc \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

Add `mdoc+east_asian_line_breaks` and `mdoc-east_asian_line_breaks` as reader names to run the extension cases. Every case matches the reference AST exactly. For the truncated and malformed-prologue cases the match is the reference's failure: Folioforge exits 2 where the reference exits 64, as the other readers do.

## Known limitations

- Input must be UTF-8. The reference falls back to Latin-1 with a warning, while Folioforge reports an error.
- The reference crashes (exit 1, a Parsec `many` error) when SYNOPSIS is the last section and has content. Folioforge reads such a page normally.
- Error positions and messages differ from the reference. Both report `unexpected ...`, but the reference sometimes reports the line after the one Folioforge names, and it also gives a column.
- The reference starts a new SYNOPSIS line when `Nm` appears in the middle of a SYNOPSIS control line. Folioforge keeps it on the same line. A few other delimiter-heavy constructs are also unpinned, such as `Pf` followed by a macro name and `Ns` followed by an escaped delimiter.
- `St` knows the standards listed in `macros.rs`, which are the names verified against the reference. Other names produce nothing, as unknown names do in the reference.
- Roff requests (`.ds`, `.de`, `.if`, `.nr`, ...) are not interpreted. Like any unknown macro they end the paragraph, which matches the probed behaviour.
- `Bl`/`Bd` nesting is limited to 64 levels to protect the native stack. Deeper input is an error, whereas the reference has no limit.
- Only the probes above are claimed as parity. A randomized differential run of realistic pages (the scratch fuzzer, not committed) matched the reference on 250 of 250 documents, but other constructs are not separately pinned.
