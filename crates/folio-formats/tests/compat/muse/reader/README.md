# Muse reader fixtures

The `.muse` fixtures in this directory are original, independently authored
compatibility probes released under CC0-1.0. They are not copied from Pandoc,
Muse documentation, or another upstream test suite. `ordinary.muse` is an
original representative volunteer-handbook document composed for this
repository; the focused fixtures isolate specific grammar and recovery
behaviors.

Each `*.expected.json` file records the observed Pandoc 3.14 JSON result for
the matching source. The ordinary-document outcome is exercised by the
`muse-reader-independent` case in `compat/3.14/conformance-cases.json` and can
be rechecked using the checksum-pinned reference binary as described in
`compat/3.14/README.md`.
