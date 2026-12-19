# HTML math-method parity gap

The pinned Pandoc 3.14 executable and archive were verified against `conformance-cases.json` before these probes. This records the bounded plain-math renderer and the standalone Katex/MathJax bootstrap behavior; it is not a comparison normalization.

| Route and input | Pandoc 3.14 | Folioforge | Owner follow-up |
| --- | --- | --- | --- |
| `-f json -t html5 --math-method=plain`, `crates/folio-formats/tests/compat/html/writer/math-method.json` (`InlineMath` source `x^2`) | `<p><span class="math inline"><em>x</em><sup>2</sup></span></p>` | Now matches via the bounded semantic renderer. Oracle-backed cases also cover subscript and binary operators; unsupported TeX falls back to literal TeX with a diagnostic. | The previous `x^2` mismatch is closed. The supported subset is intentionally bounded; unsupported commands are explicit fallbacks, not claimed semantic parity. |

The standalone bootstrap behavior was probed with the same JSON fixture using Pandoc 3.14. Its default KaTeX output includes `https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.js` and `https://cdn.jsdelivr.net/npm/katex@latest/dist/katex.min.css`; the default MathJax output includes `https://cdn.jsdelivr.net/npm/mathjax@4/tex-chtml.js`. For custom bases, Pandoc appends `katex.min.js` / `katex.min.css` to a KaTeX base ending in `/`, and preserves MathJax URL query parameters. Folioforge unit tests pin these resource strings and verify attribute escaping; conversion does not fetch resources. The full standalone comparison remains blocked by the already-recorded standalone-template parity gap, so these resource-focused checks do not normalize or waive the other document differences.
