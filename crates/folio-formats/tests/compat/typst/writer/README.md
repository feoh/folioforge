# Typst writer fixtures

`independent-probe.json`, `escaping-probe.json`, and `security-probe.json` are hand-authored Pandoc 1.23.1.2 ASTs, not generated from Typst output. The prose, links, code, identifiers, captions, and resource paths are original test data contributed for Folioforge and are covered by the repository's dual Apache-2.0/MIT license. They exercise the modeled constructors and security boundaries; they do not claim full Pandoc parity.

`empty.json` and `minimal.json` are the only currently registered exact Pandoc 3.14 differential cases. The broader probes check Folioforge-specific escaping, lossy projection, and non-access to raw source or image references. Raw Typst and image directives are omitted rather than forwarded to a compiler that could read files or fetch network resources. Normal Folioforge conversions do not invoke Pandoc.
