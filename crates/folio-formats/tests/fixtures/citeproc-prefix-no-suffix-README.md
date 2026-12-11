# Prefix-only CSL layout citeproc oracle

The expected-output snapshots in this directory were captured with the pinned
Pandoc 3.14 binary, using the checked-in style, bibliography, and Markdown
inputs. The citation-group cases verify a layout prefix without a layout suffix
and page locators on each suppressed-author citation.

## Reproduce

From the repository root, run these commands with the same pinned binary and
inputs:

```sh
/tmp/pandoc-3.14/bin/pandoc crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix-single.md --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix.csl --bibliography=crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix.bib -t plain
/tmp/pandoc-3.14/bin/pandoc crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix-group.md --citeproc --csl=crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix.csl --bibliography=crates/folio-formats/tests/fixtures/citeproc-prefix-no-suffix.bib -t plain
```

The complete plain-text output is saved in `citeproc-prefix-no-suffix-single.oracle.txt`
and `citeproc-prefix-no-suffix-group.oracle.txt`. The first output line in each
snapshot is the citation text compared by the regression test; later lines are
the oracle bibliography output.

## Pinned artifacts

- Binary: `/tmp/pandoc-3.14/bin/pandoc`
- Binary SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`
- Archive: `/tmp/pandoc-3.14-linux-amd64.tar.gz`
- Archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`
