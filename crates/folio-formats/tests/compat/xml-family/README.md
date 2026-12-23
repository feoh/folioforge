# Shared inputs for the XML-family writers

These documents were written for Folioforge and are not taken from Pandoc's tests. `blocks.json`, `lists.json` and `tables.json` began as Markdown that the pinned Pandoc 3.14 turned into JSON; `attributes.json` and `nested-blocks.json` were generated directly as document trees. They reference only local files. The cases in `compat/3.14/cases/` compare each writer's output for them with Pandoc's.

The `probe-*.xml` files in `../docbook/reader/` have the same provenance and cover the DocBook reader.

`line-ends-in-attributes.json` was written for Folioforge: line ends in link targets, image sources and titles, which Pandoc writes as `&#10;`.
