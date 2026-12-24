"""Builds the DOCX, ODT, FODT and EPUB inputs of the extension cases from the
Folioforge-authored markup below and reader-passages.json. Run with python3 -I."""

import json
import pathlib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
EAST_ASIAN = "水門は\n開いた。"


def package(name, members):
    with zipfile.ZipFile(HERE / name, "w") as archive:
        for path, text in members:
            info = zipfile.ZipInfo(path, (2026, 1, 1, 0, 0, 0))
            info.compress_type = (
                zipfile.ZIP_STORED if path == "mimetype" else zipfile.ZIP_DEFLATED
            )
            archive.writestr(info, text.encode("utf-8"))


W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def run(text, style=None):
    properties = f'<w:rPr><w:rStyle w:val="{style}"/></w:rPr>' if style else ""
    return f'<w:r>{properties}<w:t xml:space="preserve">{text}</w:t></w:r>'


def paragraph(content, style=None):
    properties = f'<w:pPr><w:pStyle w:val="{style}"/></w:pPr>' if style else ""
    return f"<w:p>{properties}{content}</w:p>"


def field(instruction, result):
    return (
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        f'<w:r><w:instrText xml:space="preserve">{instruction}</w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
        + run(result)
        + '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
    )


citation = json.dumps(
    {
        "citationID": "c1",
        "properties": {"formattedCitation": "(Doe 1999)", "noteIndex": 0},
        "citationItems": [
            {
                "id": 1,
                "locator": "3",
                "itemData": {
                    "id": 1,
                    "type": "book",
                    "title": "Weirs",
                    "author": [{"family": "Doe", "given": "Ada"}],
                    "issued": {"date-parts": [[1999]]},
                },
            }
        ],
    }
).replace('"', "&quot;")
cell = "<w:tc>" + paragraph(run("cell")) + "</w:tc>"
body = "".join(
    [
        paragraph(run("Éclair déjà vu"), "Heading1"),
        paragraph(run("2. Hello, World_x.y -- Z"), "Heading1"),
        paragraph(run("Lock keepers"), "Heading2"),
        paragraph(run("Lock keepers"), "Heading2"),
        paragraph(run("A ") + run("loud", "Loud") + run(" word."), "NoteBox"),
        paragraph(""),
        paragraph(run(EAST_ASIAN)),
        paragraph(
            run("Table ")
            + field(" SEQ Table \\* ARABIC ", "1")
            + run(": Depths"),
            "Caption",
        ),
        f"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid><w:tr>{cell}</w:tr></w:tbl>",
        paragraph(run("Seen ") + field(f" ADDIN ZOTERO_ITEM CSL_CITATION {citation} ", "(Doe 1999)")),
    ]
)


def style(kind, identifier, name, extra=""):
    return f'<w:style w:type="{kind}" w:styleId="{identifier}"><w:name w:val="{name}"/>{extra}</w:style>'


styles = "".join(
    [
        style("paragraph", "Heading1", "heading 1"),
        style("paragraph", "Heading2", "heading 2"),
        style("paragraph", "Caption", "caption"),
        style("paragraph", "NoteBox", "Note Box"),
        style("character", "Loud", "Loud"),
    ]
)
package(
    "extensions.docx",
    [
        (
            "[Content_Types].xml",
            '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
            '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>'
            "</Types>",
        ),
        (
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f'<Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>',
        ),
        (
            "word/_rels/document.xml.rels",
            '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f'<Relationship Id="rId1" Type="{R}/styles" Target="styles.xml"/></Relationships>',
        ),
        (
            "word/styles.xml",
            f'<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}">{styles}</w:styles>',
        ),
        (
            "word/document.xml",
            f'<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}</w:body></w:document>',
        ),
    ],
)

NAMESPACES = " ".join(
    f'xmlns:{prefix}="{uri}"'
    for prefix, uri in [
        ("office", "urn:oasis:names:tc:opendocument:xmlns:office:1.0"),
        ("style", "urn:oasis:names:tc:opendocument:xmlns:style:1.0"),
        ("text", "urn:oasis:names:tc:opendocument:xmlns:text:1.0"),
        ("table", "urn:oasis:names:tc:opendocument:xmlns:table:1.0"),
        ("draw", "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"),
        ("fo", "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"),
        ("xlink", "http://www.w3.org/1999/xlink"),
    ]
)
sequence = (
    '<text:sequence text:ref-name="refTable0" text:name="Table" '
    'text:formula="ooow:Table+1" style:num-format="1">1</text:sequence>'
)
ODF_BODY = "".join(
    [
        '<text:h text:outline-level="1">Éclair déjà vu</text:h>',
        '<text:h text:outline-level="1">2. Hello, World_x.y -- Z</text:h>',
        '<text:h text:outline-level="2"><text:bookmark-start text:name="keep"/>Lock keepers<text:bookmark-end text:name="keep"/></text:h>',
        '<text:h text:outline-level="2">Lock keepers</text:h>',
        '<text:p text:style-name="Note_20_Box">A <text:span text:style-name="Loud">loud</text:span> word.</text:p>',
        "<text:p/>",
        f"<text:p>{EAST_ASIAN}</text:p>",
        f'<text:p text:style-name="Table">Table {sequence}: Depths</text:p>',
        '<table:table table:name="t"><table:table-column/><table:table-row><table:table-cell><text:p>cell</text:p></table:table-cell></table:table-row></table:table>',
        '<text:p>See <text:sequence-ref text:reference-format="value" text:ref-name="refTable0">1</text:sequence-ref>, '
        '<text:bookmark-ref text:reference-format="text" text:ref-name="keep">Lock keepers</text:bookmark-ref> and '
        '<text:bookmark-ref text:reference-format="number" text:ref-name="keep">2.1</text:bookmark-ref>.</text:p>',
    ]
)
ODF_STYLES = (
    '<style:style style:name="Note_20_Box" style:display-name="Note Box" style:family="paragraph"/>'
    '<style:style style:name="Loud" style:family="text"/>'
)
ODT_TYPE = "application/vnd.oasis.opendocument.text"
(HERE / "extensions.fodt").write_text(
    f'<?xml version="1.0" encoding="UTF-8"?>\n<office:document {NAMESPACES} office:version="1.3" office:mimetype="{ODT_TYPE}">'
    f"<office:styles>{ODF_STYLES}</office:styles><office:body><office:text>{ODF_BODY}</office:text></office:body></office:document>\n",
    encoding="utf-8",
)
package(
    "extensions.odt",
    [
        ("mimetype", ODT_TYPE),
        (
            "META-INF/manifest.xml",
            '<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0">'
            f'<manifest:file-entry manifest:full-path="/" manifest:media-type="{ODT_TYPE}"/>'
            '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
            '<manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/></manifest:manifest>',
        ),
        (
            "content.xml",
            f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {NAMESPACES} office:version="1.3"><office:body><office:text>{ODF_BODY}</office:text></office:body></office:document-content>',
        ),
        (
            "styles.xml",
            f'<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NAMESPACES} office:version="1.3"><office:styles>{ODF_STYLES}</office:styles></office:document-styles>',
        ),
    ],
)

# Every HTML passage, one section each, as one EPUB chapter.
passages = json.loads((HERE / "reader-passages.json").read_text(encoding="utf-8"))
chapter = "".join(
    text.split("<body>\n", 1)[1].rsplit("\n</body>", 1)[0].replace("&nbsp;", "&#160;")
    for text in passages["html"].values()
)
package(
    "extensions.epub",
    [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
        ),
        (
            "content.opf",
            '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">extensions</dc:identifier>'
            "<dc:title>Extensions</dc:title><dc:language>en</dc:language></metadata>"
            '<manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>'
            '<spine><itemref idref="c"/></spine></package>',
        ),
        (
            "c.xhtml",
            '<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
            f"<head><title>T</title></head><body>{chapter}</body></html>",
        ),
    ],
)
