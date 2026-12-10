# DocBook reader compatibility fixture

`unnamespaced-v4.xml` is a locally authored DocBook 4 book document. Its expected Pandoc JSON in `unnamespaced-v4.json` was captured with the checksum-pinned Pandoc 3.14 Linux amd64 release using `pandoc -f docbook -t json`. The compatibility runner independently invokes that pinned reference and Folioforge on this input and compares their JSON output.

`media-resources-3.14.json` is the ordinary JSON expectation for `media-resources.xml`: it pins the exact local, embedded-data, remote, and missing image target strings in Pandoc 3.14's output. Resource loading is separately tested with an allowed fixture root; compatibility output intentionally retains Pandoc's target values rather than replacing them with internal media paths.
