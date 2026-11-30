# RTF writer fixtures

`field-notes.md` is an independently authored, fictional fixture licensed under the repository's MIT OR Apache-2.0 terms. It exercises escaped braces, nested bold/italic formatting, a non-BMP character, hyperlinks, a footnote, a one-pixel PNG data URI, a simple aligned table, a bullet list, standalone title metadata, and a raw HTML comment. `field-notes.json` is the AST emitted by the checksum-pinned Pandoc 3.14 binary in `compat/3.14/manifest.json`; the fragment and standalone `.rtf` files are the reference outputs from `-f json -t rtf`. `empty.json` and its fragment/standalone outputs are independent minimal probes, also captured with the pinned binary.

Observed behavior and limits:

- RTF fragment output is a byte-exact stream of paragraph/table/picture groups; standalone output adds the RTF1 header, default font/color tables, optional bullet-list table, and a title paragraph.
- Unicode is emitted as RTF `\\uN ?` controls over UTF-16 code units (including surrogate pairs). Braces and backslashes in text are escaped. Hyperlinks use `HYPERLINK` fields; notes use `\\chftn` footnote destinations.
- Simple PNG data URIs and previously resolved media assets are embedded as hexadecimal `\\pict` payloads. Local paths are resolved only through the conversion context's bounded resource policy; remote images are not fetched. JPEG support is partial and image sizing, complex table spans, numbered-list profile details, custom fonts, and many RTF destinations remain unimplemented.
- Unsupported raw formats are omitted as in the pinned reference for the covered cases; the raw HTML comment in the fixture is a RawBlock in the AST and is omitted by both writers. The RTF reader, including malformed/truncated-group parsing, is not implemented; this task covers only Document → RTF output and does not claim full Pandoc parity.
