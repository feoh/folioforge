# Pandoc oracle test utilities

The GPL-licensed, checksum-pinned Pandoc 3.14 executable belongs in test infrastructure only. It is not a runtime dependency, fallback or subprocess backend, and it is not shipped. `LICENSES.md` names the code, templates and data in Folioforge that come from Pandoc.

Future comparison harnesses should record the binary checksum and invocation, normalize only explicitly nondeterministic output, and compare structure/semantics as well as direction-specific fixtures. Missing optional engines (including PDF engines) are reported as unavailable—not as passing conversions. Keep any reference downloads/caches out of the distributed crates and release artifacts.
