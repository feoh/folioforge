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

The CLI's `--resource-path` adds path-separator-delimited local search roots, and YAML defaults can add relative `resource-path` entries resolved against the defaults file. These paths are explicit capabilities granted to the conversion; they do not enable network access. CLI media extraction (`--extract-media`) and embedding (`--embed-resources` / `--self-contained`) are not yet implemented and remain explicit errors.

Default limits are deliberately bounded (32 MiB per resource, 128 MiB total, 4,096 unique resources, 1,000,000 document nodes, depth 512, and 30 seconds elapsed). Callers can tighten these for untrusted inputs.
