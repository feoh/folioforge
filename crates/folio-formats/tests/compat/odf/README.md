# OpenDocument fixtures

Everything here was written for Folioforge; nothing comes from Pandoc's own
tests or data files.

`writer/`: documents in Pandoc JSON, serialized by pinned Pandoc 3.14 from
Folioforge-authored Markdown and native sources. The images are synthetic
headers with a few bytes of data. `styles.odt` packs Folioforge's bundled
`reference/odt-styles.xml`; the cases give it to both tools as
`--reference-doc`, so that every package member can be compared exactly. Only
the conversion times in `meta.xml` are masked.

`reader/`: flat OpenDocument text exercising one group of features each. The
`.expected.json` files record what pinned Pandoc 3.14 reads from them.

`reader/tracked-changes.fodt` was written for Folioforge. Pandoc ignores `--track-changes` here: insertions stay, deletions and annotations go.

`writer/template.ott` is `styles.odt` as a template with another page, a header, a picture and members that need manifest entries. `writer/image-sizes.json` was written for Folioforge.

`reader/addresses.fodt` was written for Folioforge: links and pictures whose addresses start inside the package.

`reader/extensions.odt` is a Folioforge package with a body written for it: paragraph and text styles of its own, cross-references and East Asian text. The `extensions-*.expected.json` files are the output of the pinned Pandoc 3.14 with an extension on or off.
