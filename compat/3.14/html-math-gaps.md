# HTML math-method parity gap

The pinned Pandoc 3.14 executable and archive were verified against `conformance-cases.json` before these probes. This row records the bounded gap left after standalone Katex/MathJax bootstrap support was implemented; it is not a comparison normalization.

| Route and input | Pandoc 3.14 | Folioforge | Owner follow-up |
| --- | --- | --- | --- |
| `-f json -t html5 --math-method=plain`, `crates/folio-formats/tests/compat/html/writer/math-method.json` (`InlineMath` source `x^2`) | `<p><span class="math inline"><em>x</em><sup>2</sup></span></p>` | `MathMethod::Plain` currently escapes and emits source text: `<p><span class="math inline">x^2</span></p>` | `folio-formats::html::math_output_html` — implement a bounded TeX-to-semantic-HTML renderer and add oracle-backed cases before claiming plain-method parity. |

The standalone Katex and MathJax paths use Pandoc 3.14's default resources, append the expected resource suffixes to supplied custom bases (Katex), and HTML-attribute-escape custom URLs. Conversion does not fetch these resources.
