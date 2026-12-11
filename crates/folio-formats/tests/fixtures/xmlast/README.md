# Pandoc XML AST reader fixtures

`all-constructors.xml` was captured with the pinned Pandoc 3.14 binary (`binary_sha256` `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`) from the repository's `pandoc-1.23.1.2-all-constructors.json` fixture using `pandoc -f json -t xml --standalone`. The companion test decodes the source fixture with Folioforge's JSON codec and checks exact `Document` equality after XML reading. This is a schema/oracle fixture, not an independently sourced real-world document.
