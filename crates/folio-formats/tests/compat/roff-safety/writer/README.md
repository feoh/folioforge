# Roff request safety

`embedded-requests.json` was written for Folioforge and is covered by the
repository license. Text holds line breaks followed by `.so`, which would make
groff include a file if a writer let it start a line. The man and ms cases
compare the escaping with the pinned Pandoc 3.14.

Small caps are left out on purpose: in ms output Pandoc does not escape a period
after a line break there, so `.PSPIC` stays a live macro that reads a file.
Folioforge escapes it; `ms_writer.rs` covers that.
