# Beamer writer

Folioforge registers `beamer` as a bounded writer for slide-oriented LaTeX output. It uses the shared, non-mutating slide-outline pass and the selected `--slide-level` (or its inferred level), emits frames from content slides, carries top-level `notes` Div contents into Beamer `\note{...}`, and renders slide bodies with the native LaTeX writer. `--standalone` emits a minimal `beamer` document wrapper.

The first pinned case is deliberately narrow: one identified level-one heading, one paragraph, and one plain-text speaker note. Other LaTeX features retain the underlying LaTeX writer's supported-subset constraints. Beamer templates, themes, metadata-driven title pages, and broader Pandoc Beamer parity are not implemented in this slice.
