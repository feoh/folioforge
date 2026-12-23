# DocBook reader compatibility fixture

`unnamespaced-v4.xml` is a locally authored DocBook 4 book document. Its expected Pandoc JSON in `unnamespaced-v4.json` was captured with the checksum-pinned Pandoc 3.14 Linux amd64 release using `pandoc -f docbook -t json`. The compatibility runner independently invokes that pinned reference and Folioforge on this input and compares their JSON output.

`media-resources-3.14.json` is the ordinary JSON expectation for `media-resources.xml`: it pins the exact local, embedded-data, remote, and missing image target strings in Pandoc 3.14's output. Resource loading is separately tested with an allowed fixture root; compatibility output intentionally retains Pandoc's target values rather than replacing them with internal media paths. `tab-options.xml` pins default, width-2/8, literal-preserve and explicit-false behavior for tabs in `programlisting`, including Unicode, against the same reference. Direct-reader tests also inject BOM/CRLF and check invalid or oversized widths.

`synopses-roles-and-metadata.xml` and `book-parts-and-levels.xml` were written for Folioforge; nothing in them comes from Pandoc's tests or another project. The expected JSON was produced by the checksum-pinned Pandoc 3.14 with `-f docbook -t json`.
