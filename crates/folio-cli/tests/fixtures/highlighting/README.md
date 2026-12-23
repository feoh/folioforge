# Syntax definition fixtures

`mock.xml` is a syntax definition written for this repository. It describes no real language: its contexts use every kind of rule of the KSyntaxHighlighting format that Folioforge supports, and `mock.md` has code that exercises them. `tokens.xml` and `tokens.md` name every kind of token once.

The `pandoc-3.14.*` files are what checksum-pinned Pandoc 3.14 writes for `mock.md`:

    pandoc mock.md -t FORMAT --syntax-definition=mock.xml --syntax-highlighting=tango
