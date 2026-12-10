# Resource resolution contract

`folio_core::resource::ConversionContext` is created per conversion with an input base, explicit allowed roots, optional search paths, a diagnostic source identity, and `ResourceQuotas`. A conversion should create one context and share it across all reader/package resource lookups, then pass `context.validation_limits()` to `Document::validate` so node/depth limits are applied to the same conversion policy.

- Relative media references search the input base, then configured search paths. Local file references are canonicalized and accepted only if the resolved path stays under a granted root; this rejects absolute paths outside roots and symlink escapes.
- `read_source_file` provides the same canonical-root and quota checks for source expansion (for example, RST includes and Sphinx toctrees); it returns the canonical path and bounded bytes without registering document media. The CLI grants the input file's directory by default, so source readers must not use unbounded filesystem reads for directives.
- Percent escapes are decoded for local paths. Fragments are returned separately and are not included in the stored path. Query components are not interpreted as local path names.
- `data:` URIs support percent-encoded and standard Base64 payloads. Decoded media is content-addressed with SHA-256.
- Non-file URI schemes are returned as `RemoteReference` values unchanged. The resolver never opens a network connection; keeping a link is not fetching it. Pathless fragments are preserved as references.
- `register_internal` sends package/archive-extracted bytes through the same safe-name checks, byte/resource quotas, digest deduplication, and `MediaAsset` representation.
- Every stored media output name must pass `validate_media_name`; absolute names, drive/colon syntax, empty components and traversal components are rejected.
- Per-resource and total retained-byte ceilings and resource-count limits are enforced. Elapsed time is cooperative: checked before lookups and after file reads, not a preemptive cancellation of a blocked filesystem call.
- Diagnostics carry the source identity and underlying I/O/parsing cause when available. The library does not print diagnostics; the CLI should send formatted diagnostics to stderr.

## Trust boundaries

These controls bound native conversion work and constrain resource reads; they are not an operating-system sandbox. The process retains the permissions of its caller, and the current working directory is not a sandbox boundary. A reader or writer that bypasses `ConversionContext` or performs its own I/O is outside the resource resolver's guarantees. Elapsed-time checks are cooperative and cannot interrupt a blocked filesystem call.

Raw TeX and similar active content remains content, not a safe or inert representation. Writing it does not make the output safe to compile or render. Renderer selection and renderer flags are execution configuration: callers must treat them as trusted, validate executable paths and options, and apply operating-system isolation when processing hostile content. Do not infer that configured tool flags, an empty `HOME`, or resource roots provide a sandbox.

The registered-adapter safety probes in `crates/folio-formats/tests/adapter_safety.rs` exercise bounded deterministic malformed input through native adapters. They are regression tests, not proof against all inputs or a substitute for operating-system isolation. External PDF renderer execution is deliberately not part of those probes.

Default limits are deliberately bounded (32 MiB per resource, 128 MiB total, 4,096 unique resources, 1,000,000 document nodes, depth 512, and 30 seconds elapsed). Callers can tighten these for untrusted inputs.
