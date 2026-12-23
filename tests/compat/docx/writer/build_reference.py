#!/usr/bin/env python3
"""Pack the reference parts that Folioforge ships into reference.docx.

Both tools read this file in package comparisons. Run with --check to compare
the checked-in file with its parts.
"""

import io
import pathlib
import sys
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
PARTS = HERE.parents[3] / "crates/folio-formats/src/docx/reference"
MEMBERS = {
    "[Content_Types].xml": "content-types.xml",
    "_rels/.rels": "package.rels.xml",
    "docProps/app.xml": "app.xml",
    "docProps/core.xml": "core.xml",
    "docProps/custom.xml": "custom.xml",
    "word/_rels/document.xml.rels": "document.rels.xml",
    "word/_rels/footnotes.xml.rels": "footnotes.rels.xml",
    "word/comments.xml": "comments.xml",
    "word/document.xml": "document.xml",
    "word/fontTable.xml": "fontTable.xml",
    "word/footnotes.xml": "footnotes.xml",
    "word/numbering.xml": "numbering.xml",
    "word/settings.xml": "settings.xml",
    "word/styles.xml": "styles.xml",
    "word/theme/theme1.xml": "theme1.xml",
    "word/webSettings.xml": "webSettings.xml",
}


def build():
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as package:
        for member, part in MEMBERS.items():
            package.writestr(zipfile.ZipInfo(member, (1980, 1, 1, 0, 0, 0)), (PARTS / part).read_bytes())
    return output.getvalue()


if __name__ == "__main__":
    target = HERE / "reference.docx"
    if "--check" in sys.argv[1:]:
        sys.exit(target.read_bytes() != build())
    target.write_bytes(build())
