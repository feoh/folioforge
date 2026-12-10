# FictionBook reader oracle

Fixtures in this directory are independent synthetic FictionBook 2 documents (not copied from Pandoc sources). The expected files under `oracle/` were captured before selecting/using the implementation XML and base64 parsing dependencies from the pinned executable:

- Executable: `/tmp/folioforge-pandoc-3.14/bin/pandoc`
- Version: `pandoc 3.14` (features `+server +lua`, Lua 5.4)
- Command: `/tmp/folioforge-pandoc-3.14/bin/pandoc -f fb2 -t json tests/fixtures/fb2/<fixture>.fb2 -o tests/fixtures/fb2/oracle/<fixture>.json`
- Comprehensive fixture reports an expected warning, `Unexpected XML element text in epigraph`; Pandoc continues and its JSON is the recorded oracle.
- Truncated XML is rejected by Pandoc with exit status 44 and `Invalid XML: Missing close tag for p`; consequently no JSON oracle file exists for it.

The comprehensive fixture intentionally exercises two bodies, metadata author ordering, section headings, epigraph, an xlink note reference, a cover and inline reference to the same base64 binary. The minimal and empty fixtures establish boundary behavior. Regenerate only with the pinned executable and the command above.
