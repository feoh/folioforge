# Standalone output of HTML, slide, book and XML formats

The Markdown files here are original, written for Folioforge. No text or markup comes from Pandoc's tests or manual.

- `field-notes.md`: metadata with markup and notes, slides, math, highlighted code, a table and a bibliography.
- `article.md`: the metadata that JATS turns into article front matter.
- `untitled.md`: no title, an incomplete date, includes in the metadata, and text in both directions.

Each `.json` file is the document that the pinned Pandoc 3.14 reads from the Markdown file of the same name:

```sh
pandoc -s -f markdown -t json field-notes.md -o field-notes.json
```

`fill.html` is a custom template and `head.html` a file for `--include-in-header`. The cases are in `compat/3.14/cases/templates-html.writer.json`; they run both tools with the same options and compare the whole output, so no expected output is stored here.
