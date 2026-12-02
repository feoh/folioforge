# mdoc reader fixtures and reference probes

Every `.mdoc` file here was written by hand for Folioforge by the mdoc-reader contributor. None is copied or adapted from a BSD, mandoc or groff manual page, from the Pandoc test suite or from another corpus. The utilities, functions, people, addresses and publications are fictional. The files are CC0-1.0.

Each `NAME.expected.json` is the exact stdout of the checksum-pinned Pandoc 3.14 Linux x86-64 reference (`compat/3.14/manifest.json`, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). Capture command, run from this directory:

```sh
pandoc -f mdoc -t json NAME.mdoc > NAME.expected.json
```

`east-asian.extension-on.expected.json` was captured with `-f mdoc+east_asian_line_breaks`. The differential runner (`compat reader mdoc`, `compat reader mdoc+east_asian_line_breaks`, `compat reader mdoc-east_asian_line_breaks`) re-runs the reference for the cases in `compat/3.14/conformance-cases.json`. `tests/mdoc_reader.rs` compares every snapshot offline.

| Fixture | What it probes | Reference outcome |
| --- | --- | --- |
| `empty.mdoc` | Zero-byte input | Empty document, no metadata |
| `minimal.mdoc` | One text line | One `Para` |
| `synopsis.mdoc` | A NAME section with two `Nm` names, then a SYNOPSIS with `Nm`, `Op Fl`, `Op Fl Ar`, `Ns`, nested `Op`, `\|`, `Ar file ...` and a second `Nm` after `Pp`. The DESCRIPTION uses `Fl`/`Ar` with closing delimiters, `Po`/`Pc`, `Pq`, `Xr`, delimiter-only `Ar`/`Fl`, `Fl -`, `Ap` and `Ns` | NAME is one `Para` of unclassed `Code` names, each followed by its delimiter `Str` (empty when there is none), then ` — ` and the description. Each SYNOPSIS `Nm` begins a `LineBlock` line, and `Pp` ends the block. `Fl` prefixes `-`, `Ar` is `Code` with class `variable`, and an `Ar` with only delimiters becomes `file ...`. Opening delimiters attach to the right, closing ones to the left, and `\|` has a space on each side |
| `header.mdoc` | `Dd $Mdocdate$`, `Dt` with an architecture, `Os`, an `Nd` with quotes and escapes, and an `Ss` heading with delimiters | `date`, `title`, `section` and `architecture` metadata as `MetaInlines`. Headers carry no identifiers |
| `header-minimal.mdoc` | `Dd` with no date | `date` is an empty `MetaInlines` |
| `nested-lists.mdoc` | `Bl -tag` with `Fl`/`Ar` heads, `Xo`/`Xc` heads, `Ns =`, a nested `-tag` list with `-compact` holding a nested `-bullet` list, `Pq` in a head, `Dq`/`Sq`/`Ql`, an empty item body, a nested `-enum` list holding a `-dash` list, and an item with two paragraphs | Tag lists become `DefinitionList`, `-bullet`/`-dash` become `BulletList`, and `-enum` becomes `OrderedList (1, DefaultStyle, DefaultDelim)`. An empty body is `[[]]` |
| `punctuation.mdoc` | Delimiter spacing in headings and paragraphs: semantic macros (`Em`, `Sy`, `Cm`, `Dv`, `Ar`, `Pa`, `Fl`, `Li`, `Er`, `Ic`, `Sx`, `Ad`, `An`, `Ms`, `Cd`, `Tn`, `Va`, `Ev`), the enclosures `Op`, `Dq`, `Sq`, `Pq`, `Aq`, `Bq`, `Brq` and `Qq`, empty enclosures, `Xr`, `Lk`, `Mt`, `Ox`, `Bx`, `At`, `Ux`, `Ql`, `In`, `Fn`, `Ns`, `Ap`, `Pf` and `\&` | Exact match. Enclosures and headings keep leading opening and trailing closing delimiters outside. Inside them, an opening delimiter attaches only to words that are closed again |
| `displays.mdoc` | `Bd -literal` with spacing, tabs, macro lines and font escapes. Also `Bd -unfilled`, `Bd -ragged`, `Dl`, `D1`, glyph escapes (`\(em`, `\[u00E9]`, unknown `\(zz`), font and size escapes, comments and `br` | The literal display is a `CodeBlock` with tabs expanded to four-column stops and macros rendered as text. The unfilled display is a `LineBlock`, and the ragged one is `Div ("", ["display"], [])`. Unknown glyphs become U+FFFD |
| `recovery.mdoc` | `Dt`/`Dd`/`Os Linux` out of order, an unknown macro, a stray `El`, roff requests (`ad`), `Bk`/`Ek`, a lone `.`, a comment, an empty `Ar` and `Em "Ar"` | No metadata. Unknown macros, `El` and `ad` end the paragraph and produce nothing. `Bk`/`Ek`, `.` and comments are transparent. A paragraph holding only empty macros is `Para []` |
| `library.mdoc` | A section 3 page with `Lb`, a SYNOPSIS of `In`, `Ft`/`Fn`, `Ft`/`Fo`/`Fa`/`Fc`, `Vt` and `Fd`, an inline `Fo` block, `Do`/`Dc`, `So`/`Sc`, `Bf -symbolic`, `Sm off`/`Sm on`, `Eo`/`Ec`, a `Bl -column` table with continuation lines and short rows, `Rv -std`, `St`, an `Rs` reference in SEE ALSO, and `Ox`/`At`/`Bx` | `In`, `Fd` and `Vt` lines group into line blocks. An `Ft` line and the function after it form one line block, with `;` after the function. The column list is a `Table` as wide as its widest row. The reference fields are in the reference's fixed order (`%A`, `%T`, `%J`, `%V`, `%D`) in their own paragraph, as SEE ALSO requires |
| `ordinary.mdoc` | An independently authored, realistic section 8 page for a fictional `spoolchk` utility: prologue, NAME, two-line SYNOPSIS, options in a tag list with a nested tag list, ENVIRONMENT, FILES with `-compact`, `Ex -std`, EXAMPLES with `Bd -literal` and `Dl`, DIAGNOSTICS bullets with `Dq`/`Sq`/`Xr`, SEE ALSO, AUTHORS with `An`/`Aq`/`Mt`, and BUGS | Exact match, including metadata |
| `east-asian.mdoc` | CJK text across lines and next to `Em` | Lines are joined with `Space`, never `SoftBreak`, so `east_asian_line_breaks` has nothing to remove. The output is the same with the extension on and off |
| `truncated.mdoc` | A file that stops inside an open `Bl` item, with no final newline | Reference: exit 64, `unexpected end of input`. Folioforge: exit 2, `unexpected end of input`, and it never panics |
| `malformed-prologue.mdoc` | `Dd` and `Dt` followed by text where `Os` is required | Reference: exit 64, `unexpected Str ...`. Folioforge: exit 2 with an `unexpected` diagnostic |

The error cases point `json_document` at `empty.expected.json` because the runner needs a path. No output is compared when the exit status is non-zero. Known gaps beyond these probes are listed in `docs/mdoc-reader.md`.
