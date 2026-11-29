# Generated fixtures

`generated/` is recreated by `uv run --locked python bin/benchmark generate`. These are original synthetic documents and a deterministic generated PNG, then containerized into DOCX/JSON by the checksum-pinned Pandoc 3.14 reference. They are not copied from Pandoc's source/test tree or any third-party fixture. Large generated data is excluded from version control; `../manifest.json` pins its hashes, byte sizes and semantic-validation status.
