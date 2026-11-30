# POD fixture provenance

`ordinary.pod` is an independently authored CC0-1.0 synthetic Perl source/documentation sample created for Folioforge; it is not copied or adapted from a third-party POD manual or test corpus. Its Perl prologue and post-`=cut` implementation verify that the reader ignores non-POD source while preserving ordinary documentation, headings, nested B/I/C formatting, web links, `=over` lists, and a raw `=begin html` region. `ordinary.expected.json` is the exact output of the checksum-pinned Pandoc 3.14 reader.

The reader is deliberately partial. It rejects unterminated formatting codes, mismatched raw-block delimiters, and unterminated lists/raw blocks rather than panicking or silently dropping content. Minimal and empty input have dedicated oracle snapshots; unsupported POD commands/formatting forms are not advertised as parity.
