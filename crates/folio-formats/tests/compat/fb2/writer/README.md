# FB2 writer fixture provenance

`minimal.json` is a hand-authored Pandoc JSON document (not produced by the FB2 reader) containing one ordinary paragraph. It is the independent baseline smoke case for the FB2 output route. Its expected behavior was probed with the pinned `/tmp/pandoc-3.14/bin/pandoc` 3.14 executable using `--from=json --to=fb2`; the output is a FictionBook XML document with `genre=unrecognised`, a `program-used` document-info entry, an empty body title, and one body section containing the paragraph. The compatibility runner compares XML structure rather than checking a reader→writer round trip.

`raw-block.json` records a deliberately lossy unsupported-construct case: Pandoc 3.14 omits raw HTML blocks and leaves an empty FB2 section. The writer matches that omission. The baseline cases do not yet exercise note bodies, multi-body output, or embedded media hash fidelity; those remain validation gaps.
