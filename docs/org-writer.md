# Org writer

Folioforge's `org` adapter is output-only. It emits an Org fragment from the shared document model; it does not implement the Pandoc Org reader, standalone documents, or Org-specific option/extension semantics.

This is intentionally partial support. Raw blocks are emitted using Org export blocks, metadata is not emitted, and table output is a simple pipe-delimited representation that does not preserve table captions, alignment, cell spans, or nested block structure. Several inline constructs are represented approximately (for example, citations are reduced to their rendered inline content). Unsupported or unrepresentable structure may therefore be lossy. The independently authored Pandoc JSON probe and compatibility runner cover a representative subset, not complete Org conformance.
