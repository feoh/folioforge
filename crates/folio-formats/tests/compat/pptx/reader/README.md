# PPTX reader tab-option fixture

`tab-options.pptx` is a copy of the independently authored minimal slide package with one slide text run changed to include a literal tab (`alpha<TAB>beta`). Pandoc 3.14 maps the tab to an inline space, regardless of tab width or `--preserve-tabs`; the default, preserve/width-2, and explicit-false/width-8 options are pinned by `compat/3.14/cases/pptx.reader.json`.

`runs-and-links.pptx`, `lists-and-levels.pptx`, `inherited-bullets.pptx`, `merged-table-cells.pptx`, `notes-pictures-and-groups.pptx` and `charts-and-diagrams.pptx` were written for Folioforge with a short Python script that assembles the OPC members directly. No presentation application or Pandoc material is in them; the one picture is the original drawing from `tests/compat/matrix/limpet.png`. Their expected JSON is the output of the pinned Pandoc 3.14 binary.

`chart-series-without-values.pptx` is `charts-and-diagrams.pptx` with another chart written for Folioforge: its first series has categories but no values, and Pandoc keeps its empty column.
