# PPTX reader tab-option fixture

`tab-options.pptx` is a copy of the independently authored minimal slide package with one slide text run changed to include a literal tab (`alpha<TAB>beta`). Pandoc 3.14 maps the tab to an inline space, regardless of tab width or `--preserve-tabs`; the default, preserve/width-2, and explicit-false/width-8 options are pinned by `compat/3.14/cases/pptx.reader.json`.
