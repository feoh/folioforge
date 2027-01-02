# Release packages and operating guidance

## Package contents and verification

The package smoke workflow stages three native targets:

| Artifact | Target | Archive |
| --- | --- | --- |
| `folioforge-linux-x86_64` | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| `folioforge-macos-arm64` | macOS 15, `aarch64-apple-darwin` | `.tar.gz` |
| `folioforge-windows-x64` | `x86_64-pc-windows-msvc` | `.zip` |

Each archive contains the `folioforge` executable, this README, the GPL, LGPL, MIT and Apache-2.0 license texts, `LICENSES.md`, the operating documentation, a man page in `man/man1`, and a target-filtered CycloneDX 1.6 SBOM. The workflow publishes SHA-256 files for both the archive and the standalone SBOM. It builds with the exact Rust version in `rust-toolchain.toml`, `Cargo.lock` and `--locked`; tar packages have sorted paths, fixed timestamps/ownership and deterministic gzip headers, while ZIP packages use sorted paths, fixed timestamps and stored entries. Pandoc and Haskell are not bundled and are not runtime dependencies.

These are staged CI artifacts, not signed or published releases. From the workflow run's **Artifacts** section, download the artifact for your OS and architecture. On Linux, verify and extract with:

```sh
sha256sum -c folioforge-linux-x86_64.tar.gz.sha256
tar -xzf folioforge-linux-x86_64.tar.gz
./folioforge --version
```

On macOS, use `shasum -a 256 -c folioforge-macos-arm64.tar.gz.sha256` and then extract the tar archive. On Windows PowerShell, compare `(Get-FileHash .\folioforge-windows-x64.zip -Algorithm SHA256).Hash.ToLower()` with the first field in `folioforge-windows-x64.zip.sha256`, then use `Expand-Archive`. Verify the extracted executable with `--version` and `--help` before use. No administrator privileges or installer are required; place the binary in a directory on your `PATH` if desired.

On Linux and macOS, `man ./man/man1/folioforge.1` shows the man page from the extracted directory. If that directory itself is on your `PATH`, `man folioforge` finds it. Otherwise copy the page to where `man` looks:

```sh
mkdir -p ~/.local/share/man/man1
cp man/man1/folioforge.1 ~/.local/share/man/man1/
```

The page is made from the table of options by `crates/folio-cli/src/man.rs`, and has the version in it. After a change of either, a test fails until `UPDATE_MAN_PAGE=1 cargo test -p folio-cli man_page` has written it anew.

## Supported conversion directions

The live registry is directional. The following names come from `folioforge --list-input-formats` and `folioforge --list-output-formats`; names in these lists include the profile/alias names that the CLI accepts. Registration means an adapter exists, not that every Pandoc feature for that format is implemented. Per-format probes, explicit limits and known differences live under `crates/folio-formats/tests/compat/` and `compat/3.14/`.

**Readers:** `asciidoc`, `biblatex`, `bibtex`, `bits`, `commonmark`, `commonmark_x`, `creole`, `csljson`, `csv`, `djot`, `docbook`, `docx`, `dokuwiki`, `endnotexml`, `epub`, `fb2`, `fodt`, `gfm`, `haddock`, `html`, `ipynb`, `jats`, `jira`, `json`, `latex`, `man`, `markdown`, `markdown_github`, `markdown_mmd`, `markdown_phpextra`, `markdown_strict`, `mdoc`, `mediawiki`, `muse`, `native`, `odt`, `opml`, `org`, `pod`, `pptx`, `ris`, `rst`, `rtf`, `t2t`, `textile`, `tikiwiki`, `tsv`, `twiki`, `typst`, `vimwiki`, `xlsx`, `xml`.

**Writers:** `ansi`, `asciidoc`, `asciidoc_legacy`, `asciidoctor`, `bbcode`, `bbcode_fluxbb`, `bbcode_hubzilla`, `bbcode_phpbb`, `bbcode_steam`, `bbcode_xenforo`, `beamer`, `biblatex`, `bibtex`, `chunkedhtml`, `commonmark`, `commonmark_x`, `context`, `csljson`, `djot`, `docbook`, `docbook4`, `docbook5`, `docx`, `dokuwiki`, `dzslides`, `epub`, `epub2`, `epub3`, `fb2`, `fodt`, `gfm`, `haddock`, `html`, `html4`, `html5`, `icml`, `ipynb`, `jats`, `jats_archiving`, `jats_articleauthoring`, `jats_publishing`, `jira`, `json`, `latex`, `man`, `markdown`, `markdown_github`, `markdown_mmd`, `markdown_phpextra`, `markdown_strict`, `markua`, `mediawiki`, `ms`, `muse`, `native`, `odt`, `opendocument`, `opml`, `org`, `pdf`, `plain`, `pptx`, `revealjs`, `rst`, `rtf`, `s5`, `slideous`, `slidy`, `t2t`, `tei`, `texinfo`, `textile`, `typst`, `vimdoc`, `xml`, `xwiki`, `zimwiki`.

These are all 52 input and 77 output names of the pinned Pandoc 3.14 inventory. Query the installed binary's live lists rather than assuming every input format has a matching writer.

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

Conversions are offline by default. Folioforge does not invoke Pandoc or a network service, and starts no other program except for PDF output. Remote URLs remain references and are not fetched. Local resource access is constrained by canonicalized allowed roots, explicit search paths, and per-resource/total limits; symlink escapes are rejected. Default limits are 128 MiB per input document, 32 MiB per resource, 128 MiB total retained resources, 4,096 unique resources, 1,000,000 document nodes (more for inputs beyond 1,000,000 bytes), depth 512, and 30 seconds of cooperative elapsed-time checks. See [resource resolution and quotas](resources.md).

Treat input documents as untrusted. Archive and XML parsing are bounded; external PDF engines are separate programs and must be installed and trusted by the operator. The PDF route invokes them directly without a shell, in a private temporary directory, with bounded time/output and cleanup. On Unix it runs `kill` through `/bin/sh`, with only the process number as its argument, to end an engine and the processes that the engine started. This is not a sandbox. On Unix, the TeX engines, ConTeXt and Typst read checked copies of PNG and JPEG images from granted resource roots or embedded media, under generated names, and SVG and PDF images only after Folioforge has written them anew without scripts, actions and references to files or hosts. The HTML engines get PNG, JPEG and SVG images inside their source and refuse PDF images, and `groff` and `pdfroff` print the description of an image and never open it. A missing image is replaced by its description, with a warning. Remote and unsupported images (such as PostScript), and images outside the granted roots, fail conversion. Other platforms reject images. Not every engine has been run on images or on hostile documents; [the PDF guide](pdf-writer.md#evidence-and-limitations) says which. Do not point resource paths at directories whose contents should not be exposed to a conversion.

For the TeX engines and ConTeXt, document math is parsed with a closed grammar and written anew from fixed tables of commands that only typeset; anything else is refused with a message that names it. See [formulas for TeX engines](pdf-writer.md#formulas-for-tex-engines). Macros and comments in a formula are carried out before that and never reach the engine. Other TeX, including raw TeX, is not accepted, and ConTeXt takes only formulas with commands that it defines with the same meaning as LaTeX. The formula check is not an engine sandbox.

## Compatibility evidence and performance

The pinned Pandoc 3.14 inventory contains 4,004 possible input/output pairs. A full matrix run with `pdflatex` on commit `42c5f5f2` (2026-12-30) covered every pair with 16,996 cases and no unexpected difference. By pair: 3,853 match, 83 are empty in both programs, 16 lose content in both, 2 fail in both, and 50 have at least one recorded difference. These counts cover the pinned cases, not every possible document; [the conformance guide](../compat/3.14/CONFORMANCE.md) describes the runner and the recorded differences.

The benchmark contract defines eight workloads and the acceptance targets (at least 2x geometric-mean throughput and peak-RSS ratio at most 0.60). The published run of commit `42c5f5f2` (2026-12-30) met them on one Linux machine; it says nothing about other commits or machines. See [benchmark methodology, workload manifest and results](../benchmarks/README.md).

## Licensing and upgrades

Folioforge is offered under the GNU General Public License, version 3 or later. Whoever redistributes a package must follow it, which includes offering the matching source. Preserve the included `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-LGPL-2.0`, `LICENSE-LGPL-2.1` and `LICENSES.md`. `LICENSES.md` names the projects that parts of the code are based on, and records the provenance and attribution for embedded data, including the templates, the EPUB stylesheet and the other data that come from Pandoc. Do not bundle the Pandoc program with Folioforge artifacts; it is for test tooling only.

There is no in-place updater. To upgrade, download the artifact for the same OS/architecture, verify its SHA-256 file, review the accompanying CycloneDX SBOM and license notices, run `--version` and `--help`, and smoke-test representative conversions on copies of your inputs. Replace the old executable only after the new one passes those checks; keep the prior binary available for rollback. Re-read this guide and the format-specific compatibility notes for each upgrade because supported directions and limitations can change.
