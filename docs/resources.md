# Resource resolution contract

`folio_core::resource::ConversionContext` is created per conversion with an input base, explicit allowed roots, optional search paths, a diagnostic source identity, and `ResourceQuotas`. A conversion should create one context and share it across all reader/package resource lookups, then call `context.validate_document(&document)` so that node, depth and table limits follow the same conversion policy.

- Relative media references search the input base, then configured search paths. Local file references are canonicalized and accepted only if the resolved path stays under a granted root; this rejects absolute paths outside roots and symlink escapes.
- `read_source_file` provides the same canonical-root and quota checks for source expansion (for example, RST includes and Sphinx toctrees); it returns the canonical path and bounded bytes without registering document media. The CLI grants the input file's directory by default, so source readers must not use unbounded filesystem reads for directives.
- Percent escapes are decoded for local paths. Fragments are returned separately and are not included in the stored path. Query components are not interpreted as local path names.
- `data:` URIs support percent-encoded and standard Base64 payloads. Decoded media is content-addressed with SHA-256.
- Non-file URI schemes are returned as `RemoteReference` values unchanged. The resolver never opens a network connection; keeping a link is not fetching it. Pathless fragments are preserved as references.
- `register_internal` sends package/archive-extracted bytes through the same safe-name checks, byte/resource quotas, digest deduplication, and `MediaAsset` representation.
- Every stored media output name must pass `validate_media_name`; absolute names, drive/colon syntax, empty components and traversal components are rejected.
- Per-resource and total retained-byte ceilings and resource-count limits are enforced. Elapsed time is cooperative: checked before lookups and after file reads, not a preemptive cancellation of a blocked filesystem call.
- Diagnostics carry the source identity and underlying I/O/parsing cause when available. The library does not print diagnostics; the CLI should send formatted diagnostics to stderr.

The CLI's `--resource-path` adds path-separator-delimited local search roots, and YAML defaults can add relative `resource-path` entries resolved against the defaults file. These paths are explicit capabilities granted to the conversion; they do not enable network access. `--extract-media DIR` resolves referenced images offline, stages their bytes in a new directory, and rewrites image targets to the extracted paths; the directory must not already exist. For file outputs, media is installed before the atomic output write and removed if that write fails. For stdout, output-kind validation happens first and, when assets were extracted, the media directory is installed before output is streamed; installation failure therefore produces no stdout. If stdout writing fails, the new media directory is removed, although already-streamed stdout bytes cannot be rolled back. `--embed-resources` rewrites resolved image targets to Base64 data URIs; `--self-contained` is its deprecated alias and also enables standalone output. Embedding and extraction are mutually exclusive in this CLI, and neither option fetches network resources. Missing images are reported as warnings: extraction replaces them with image-description placeholders, while embedding leaves the original image target in place.

## Trust boundaries

These controls bound native conversion work and constrain resource reads; they are not an operating-system sandbox. The process retains the permissions of its caller, and the current working directory is not a sandbox boundary. A reader or writer that bypasses `ConversionContext` or performs its own I/O is outside the resource resolver's guarantees. Elapsed-time checks are cooperative and cannot interrupt a blocked filesystem call.

Raw TeX and similar active content remains content, not a safe or inert representation. Writing it does not make the output safe to compile or render. Renderer selection and renderer flags are execution configuration: callers must treat them as trusted, validate executable paths and options, and apply operating-system isolation when processing hostile content. Do not infer that configured tool flags, an empty `HOME`, or resource roots provide a sandbox.

The registered-adapter safety probes in `crates/folio-formats/tests/adapter_safety.rs` exercise bounded deterministic malformed input through native adapters. They are regression tests, not proof against all inputs or a substitute for operating-system isolation. External PDF renderer execution is deliberately not part of those probes.

Default limits are deliberately bounded: 128 MiB for one input document, 32 MiB per resource, 128 MiB of resources in total, 4,096 unique resources, depth 512, 30 seconds elapsed, and a number of document nodes that follows from the size of the input. Callers can tighten these for untrusted inputs.

## Limits that follow the input

A fixed number of nodes cannot tell a large document from a small one that expands. `ResourceQuotas::max_nodes` (1,000,000) is therefore what an input of up to 1,000,000 bytes may have, and larger inputs get proportionally more. `ConversionContext::node_allowance` computes it, and `validation_limits` returns the current value to readers and to validation.

| Content | Nodes allowed by default |
| --- | --- |
| Text input | one for each byte supplied, at least 1,000,000 and at most 32,000,000 |
| Included source files | count as supplied bytes, once for each file |
| Parts of a DOCX, ODT, EPUB, PPTX or XLSX package | one for each inflated byte, at least 1,000,000, and at most 4,000,000 or one for each byte of the archive, whichever is more |
| Cells of tables, with those that fill up short rows | 5,000,000, or three for each byte supplied if that is more; one for each byte of an archive |
| Values of an XLSX workbook, with the block of each cell | 5,000,000, or two for each byte of the archive if that is more |
| Weight of the finished document | 8,000,000, or twice the nodes that the input may have if that is more (for an archive: twice its bytes) |

Nodes do not all cost the same. The weight of a document counts a heading or a table as 33 nodes, a row as 3 and a cell as 1 on top of the blocks in it, because a heading can become a chapter or slide with a file of its own, and an empty table still has a head, a body and column styles. `validate_document` checks it before any writer runs. While the parts of a package are read, before the document is built, a table (and a heading of an ODT or EPUB) already counts as 16 nodes, a row as 3 and a cell as 2. A small package can therefore hold about 235,000 headings, 190,000 tables, 800,000 rows or 2,000,000 cells. Padding an archive with data that is not read does not raise these numbers until it is larger than 4 MB.

Elements, attributes and words of DOCX, ODT and PPTX parts all count while the part is read, before the document is built. EPUB chapters are counted by tags and words before they are parsed. Repeated notes and comments in DOCX count each time.

Pandoc fills every row of a table up to the widest one. Readers ask `table_fill` before they do so, and `validate_document` checks rows times columns of every table before any writer runs.

In supported expansion paths, readers estimate the memory used to copy definitions such as notes, link targets, substitutions, attributes, roff strings and macros, and to parse repeated includes. The allowance is 256 MiB plus 16 bytes for each byte of input, reset for every call through a registered reader. With `--file-scope`, each input parsed separately has its own allowance. The first inclusion of a file does not spend this allowance; the file still counts toward the applicable source-read limits. Exhaustion is an error, with reader-specific context when available. YAML alias expansion (including Markdown and CommonMark metadata) is not covered: the YAML library's public API does not expose parser events before alias expansion. CLI defaults and separate metadata-file loading also occur outside the reader allowance.

A package may inflate to 64 MiB whatever its compression ratio, because deflate shrinks repetitive but ordinary XML up to a thousandfold. Beyond that it may inflate to 200 times the size of the archive, and never to more than the size of the archive plus 128 MiB. The limit is on everything read, not on each member.

Nesting has limits as well. Blocks and inlines may be 512 levels deep (`max_depth`), which readers check while they read when the input could be deeper, and so may roff conditions, macro definitions and tables inside each other. The Muse reader, whose grammar tries again after each failure, stops with an error after 5,000,000 steps and 150 for each character; ordinary text takes one or two, and text full of delimiters about ten. For a code block highlighted with a `--syntax-definition`, the time that it takes to make patterns from captured text counts, so that at most about three seconds go into it.

A few readers have lower byte limits of their own: AsciiDoc and Typst 1 MiB, LaTeX and Org 8 MiB.

### Peak memory

These are measurements, not a guarantee. A release build on x86-64 Linux converted each input under `ulimit -v 4000000` with a limit of 60 seconds, and `wait4` reported the peak resident memory and the time. The inputs were packages that repeat one piece of markup as often as the limits accept (57 of them: DOCX, ODT, EPUB, PPTX and XLSX with headings, tables, rows, cells, lists, paragraphs, words, images, slides and mixtures of these), each written in 49 output formats, and 19 of them again in 15 formats after random bytes had filled the archive up to 4 MB. No conversion was aborted or took more than 60 seconds.

Most conversions of packages up to 4 MB stay below 2 GiB. These went above it, or took longest:

| Input | Output | Peak | Time |
| --- | --- | --- | --- |
| XLSX of 1.1 KB, two columns with a value in row 1,141,101 | CommonMark, `markdown_strict` or FB2 | 2,660 MiB | 2.6 s |
| The same | FODT, `man`, `ms`, ICML or PPTX | 2,050 to 2,310 MiB | up to 10 s |
| XLSX of 1.1 KB, one column with a value in row 1,595,822 | FB2, CommonMark or `markdown_strict` | 2,170 to 2,350 MiB | 1.8 s |
| XLSX of 1.1 KB, 16,384 columns and 152 rows | FB2, CommonMark or `markdown_strict` | 2,180 to 2,270 MiB | 1.9 s |
| PPTX with 3,998,370 empty paragraphs | FB2 or OPML | 2,350 MiB | 1.9 s |
| DOCX or EPUB table of 2,000 columns and 2,495 short rows | ConTeXt, CommonMark, `markdown_strict` or FODT | 2,080 to 2,260 MiB | up to 13 s |
| DOCX or ODT table with a row of 1,997,196 cells | ODT or FODT | 2,200 MiB | 4 to 10 s |
| DOCX with 234,857 headings, a page for each | chunked HTML | 1,600 MiB | 27 s |

Larger inputs may have more nodes, so their peak grows with their size. Among the readers of text, 4 MB of one-letter words in `man` markup took the most, 1,525 MiB or 400 bytes for each byte; TWiki, TikiWiki, Muse, Creole and txt2tags take about 170. Text of more than about 8 MB that consists only of such words can pass 4 GB in `man`, and of more than about 20 MB in the others.

The elapsed-time limit is checked only around resource access. In a debug build the largest benchmark conversion took about four seconds, but a conversion that needs an image after 30 seconds, on a much slower machine or for an input near 128 MiB, fails with a timeout.

The depth limit also has a thread-stack requirement. Some recursive readers and writers use several kilobytes of stack per nesting level in unoptimized builds. The CLI therefore performs each conversion on an 8 MiB thread, and repository tests request the same stack size. Applications using the library APIs must run conversions on threads with at least an 8 MiB stack; `ConversionContext` does not configure or enforce thread stack size, and smaller custom stacks can overflow before the structured nesting limit is returned. This requirement is not a substitute for OS resource isolation.
