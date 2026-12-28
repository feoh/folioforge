# Release packages and operating guidance

## Package contents and verification

The package smoke workflow stages three native targets:

| Artifact | Target | Archive |
| --- | --- | --- |
| `folioforge-linux-x86_64` | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| `folioforge-macos-arm64` | macOS 15, `aarch64-apple-darwin` | `.tar.gz` |
| `folioforge-windows-x64` | `x86_64-pc-windows-msvc` | `.zip` |

Each archive contains the `folioforge` executable, this README, the MIT and Apache-2.0 license texts, `LICENSES.md`, the operating documentation, and a target-filtered CycloneDX 1.6 SBOM. The workflow publishes SHA-256 files for both the archive and the standalone SBOM. It builds with the exact Rust version in `rust-toolchain.toml`, `Cargo.lock` and `--locked`; tar packages have sorted paths, fixed timestamps/ownership and deterministic gzip headers, while ZIP packages use sorted paths, fixed timestamps and stored entries. Pandoc and Haskell are not bundled and are not runtime dependencies.

These are staged CI artifacts, not signed or published releases. From the workflow run's **Artifacts** section, download the artifact for your OS and architecture. On Linux, verify and extract with:

```sh
sha256sum -c folioforge-linux-x86_64.tar.gz.sha256
tar -xzf folioforge-linux-x86_64.tar.gz
./folioforge --version
```

On macOS, use `shasum -a 256 -c folioforge-macos-arm64.tar.gz.sha256` and then extract the tar archive. On Windows PowerShell, compare `(Get-FileHash .\folioforge-windows-x64.zip -Algorithm SHA256).Hash.ToLower()` with the first field in `folioforge-windows-x64.zip.sha256`, then use `Expand-Archive`. Verify the extracted executable with `--version` and `--help` before use. No administrator privileges or installer are required; place the binary in a directory on your `PATH` if desired.

## Supported conversion directions

The live registry is directional. The following names come from `folioforge --list-input-formats` and `folioforge --list-output-formats`; names in these lists include the profile/alias names that the CLI accepts. Registration means an adapter exists, not that every Pandoc feature for that format is implemented. Per-format probes, explicit limits and known differences live under `crates/folio-formats/tests/compat/` and `compat/3.14/`.

**Readers:** `asciidoc`, `biblatex`, `bibtex`, `bits`, `commonmark`, `commonmark_x`, `creole`, `csljson`, `csv`, `djot`, `docbook`, `docx`, `dokuwiki`, `endnotexml`, `fb2`, `fodt`, `gfm`, `haddock`, `html`, `ipynb`, `jats`, `jira`, `json`, `latex`, `man`, `markdown`, `markdown_github`, `markdown_mmd`, `markdown_phpextra`, `markdown_strict`, `mdoc`, `mediawiki`, `muse`, `native`, `odt`, `opml`, `org`, `pod`, `pptx`, `ris`, `rst`, `rtf`, `t2t`, `textile`, `tikiwiki`, `tsv`, `twiki`, `typst`, `vimwiki`, `xlsx`, `xml`.

**Writers:** `ansi`, `asciidoc`, `asciidoc_legacy`, `asciidoctor`, `bbcode`, `bbcode_fluxbb`, `bbcode_hubzilla`, `bbcode_phpbb`, `bbcode_steam`, `bbcode_xenforo`, `biblatex`, `bibtex`, `commonmark`, `commonmark_x`, `context`, `csljson`, `djot`, `docbook`, `docbook4`, `docbook5`, `dokuwiki`, `fb2`, `fodt`, `gfm`, `haddock`, `html`, `html4`, `html5`, `icml`, `ipynb`, `jats`, `jats_archiving`, `jats_articleauthoring`, `jats_publishing`, `jira`, `json`, `latex`, `man`, `markdown`, `markdown_github`, `markdown_mmd`, `markdown_phpextra`, `markdown_strict`, `markua`, `mediawiki`, `ms`, `muse`, `native`, `odt`, `opendocument`, `opml`, `org`, `pdf`, `plain`, `rst`, `rtf`, `t2t`, `tei`, `texinfo`, `textile`, `typst`, `vimdoc`, `xml`, `xwiki`, `zimwiki`.

Notably, EPUB is not currently a registered output, so JSON-to-EPUB is not advertised as supported. DOCX-to-JSON is an available bounded reader route and is exercised by the package smoke test. Query the installed binary's live lists rather than assuming every input format has a matching writer.

## Examples

```sh
# Markdown to HTML
folioforge --from markdown --to html input.md --output output.html

# Read a DOCX package into the Pandoc-compatible JSON document model
folioforge --from docx --to json input.docx --output document.json

# Convert a JSON document to a text format
folioforge --from json --to plain document.json --output document.txt

# See conditional PDF engine routes
folioforge --help
```

The package workflow smoke-tests extracted binaries for `--version`, `--help`, Markdown-to-HTML, DOCX-to-JSON, and the actionable diagnostic when a PDF engine is unavailable. PDF generation requires a separately installed supported engine; see [PDF writer routes and limits](pdf-writer.md). Engine-specific PDF validation is also described there. `folioforge` does not install engines for you.

## Trust model

Conversions are offline by default. Folioforge does not invoke Pandoc, a shell, or a network service. Remote URLs remain references and are not fetched. Local resource access is constrained by canonicalized allowed roots, explicit search paths, and per-resource/total limits; symlink escapes are rejected. Default limits are 128 MiB per input document, 32 MiB per resource, 128 MiB total retained resources, 4,096 unique resources, 1,000,000 document nodes (more for inputs beyond 1,000,000 bytes), depth 512, and 30 seconds of cooperative elapsed-time checks. See [resource resolution and quotas](resources.md).

Treat input documents as untrusted. Archive and XML parsing are bounded; external PDF engines are separate programs and must be installed and trusted by the operator. The PDF route invokes them directly without a shell, in a private temporary directory, with bounded time/output and cleanup. This is not a sandbox. On Unix, the `pdflatex` and `xelatex` routes stage PNG and JPEG images from granted resource roots or embedded media under generated names. A missing image is replaced by its description, with a warning. Remote and unsupported images, and images outside the granted roots, fail conversion. Other engines and platforms still reject images. Do not point resource paths at directories whose contents should not be exposed to a conversion.

For `pdflatex` and `xelatex`, document math accepts a restricted formula syntax: ASCII letters, numbers, operators, braced groups, simple subscripts and superscripts, and a fixed set of math commands such as `\frac`, `\sqrt`, `\sum` and Greek symbols. The subset is for body math with the bundled template. Documents with customized TeX templates or language switches other than the metadata field `lang` with `en`, `en-GB` or `en-US`, or with metadata that configures the template, still refuse math. Arbitrary TeX (including raw TeX, comments and environments) is not accepted, and other TeX engines still refuse document math. The formula check is not an engine sandbox.

## Compatibility evidence and performance

The pinned Pandoc 3.14 inventory contains 4,004 possible input/output pairs. The latest recorded full matrix report (workflow run [49371656144](https://github.com/feoh/folioforge/actions/runs/49371656144)) is explicitly **partial**: 782 cases, 84 matches, 30 observed-lossy results, 689 missing adapters, 3,199 missing fixtures, one unavailable conditional engine, one known difference, and zero unexpected comparison failures. These counts are coverage accounting, not a claim of broad Pandoc parity; the report and known differences are described in [the conformance guide](../compat/3.14/CONFORMANCE.md).

The benchmark contract defines eight workloads and the acceptance targets (at least 2x geometric-mean throughput and peak-RSS ratio at most 0.60). A Folioforge candidate benchmark result has not yet been recorded, so those targets are goals, not measured performance claims. See [benchmark methodology and workload manifest](../benchmarks/README.md).

## Licensing and upgrades

Folioforge code and documentation are offered under MIT or Apache-2.0. Preserve the included `LICENSE-MIT`, `LICENSE-APACHE`, and `LICENSES.md` when redistributing a package. `LICENSES.md` records the provenance and attribution for embedded entity, emoji, and citation data. Do not bundle Pandoc or its reference data with Folioforge artifacts; the oracle is for test tooling only.

There is no in-place updater. To upgrade, download the artifact for the same OS/architecture, verify its SHA-256 file, review the accompanying CycloneDX SBOM and license notices, run `--version` and `--help`, and smoke-test representative conversions on copies of your inputs. Replace the old executable only after the new one passes those checks; keep the prior binary available for rollback. Re-read this guide and the format-specific compatibility notes for each upgrade because supported directions and limitations can change.
